use crate::ops::{self, OPERATIONS};
use crate::probe::Device;
use serde_json::{json, Map, Value as Json};
use std::io::{self, BufRead, Read, Write};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};

pub const VERSION: &str = "2026-07-28";
pub const HANDSHAKE_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const UNSUPPORTED_VERSION: i64 = -32022;
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";

const INSTRUCTIONS: &str = "Tools over the IRON project this server was started for. Run validate after every change and treat each \
                            diagnostic as the next instruction. explain answers from the manifest derived from the spec files. generate \
                            adds one tag, alarm, command, or connection with its fields, or imports an IO list (from-io-list; \
                            without map it only proposes the column mapping). probe reads a live Modbus device with \
                            read function codes only; use it only where reading that device is allowed. No tool sends commands, \
                            writes to a device, touches a running site, or deploys.";

pub const MAX_LINE: usize = 16 * 1024 * 1024;
const CACHE_TTL_MS: u64 = 3_600_000;

pub struct Server {
    root: PathBuf,
    device: Option<Device>,
    handshake: Option<String>,
}

struct Failure {
    code: i64,
    message: String,
    data: Option<Json>,
}

fn failure(code: i64, message: impl Into<String>) -> Failure {
    Failure { code, message: message.into(), data: None }
}

enum Era {
    Modern,
    Handshake,
}

fn reply(id: Json, outcome: Result<Json, Failure>) -> String {
    let body = match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(f) => {
            let mut error = json!({ "code": f.code, "message": f.message });
            if let Some(data) = f.data {
                error["data"] = data;
            }
            json!({ "jsonrpc": "2.0", "id": id, "error": error })
        }
    };
    body.to_string()
}

impl Server {
    #[must_use]
    pub fn new(root: &Path, device: Option<Device>) -> Server {
        Server { root: root.to_path_buf(), device, handshake: None }
    }

    pub fn serve(&mut self, mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            let read = input.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buffer)?;
            if read == 0 {
                return Ok(());
            }
            let answer = if buffer.len() > MAX_LINE && !buffer.ends_with(b"\n") {
                let mut rest = Vec::new();
                while !rest.ends_with(b"\n") && input.by_ref().take(MAX_LINE as u64).read_until(b'\n', &mut rest)? > 0 {
                    if !rest.ends_with(b"\n") {
                        rest.clear();
                    }
                }
                Some(reply(Json::Null, Err(failure(INVALID_REQUEST, format!("a message longer than {MAX_LINE} bytes was discarded")))))
            } else {
                match std::str::from_utf8(&buffer) {
                    Ok(line) if line.trim().is_empty() => None,
                    Ok(line) => self.handle(line),
                    Err(_) => Some(reply(Json::Null, Err(failure(PARSE_ERROR, "not UTF-8")))),
                }
            };
            if let Some(answer) = answer {
                writeln!(output, "{answer}")?;
                output.flush()?;
            }
        }
    }

    #[must_use]
    pub fn handle(&mut self, line: &str) -> Option<String> {
        let message: Json = match serde_json::from_str(line) {
            Ok(m) => m,
            Err(e) => return Some(reply(Json::Null, Err(failure(PARSE_ERROR, format!("not JSON: {e}"))))),
        };
        let Json::Object(message) = message else {
            return Some(reply(
                Json::Null,
                Err(failure(INVALID_REQUEST, "expected one JSON-RPC message object; batches are not supported")),
            ));
        };
        let id = message.get("id").cloned();
        let valid_id = match &id {
            None | Some(Json::String(_)) => true,
            Some(Json::Number(n)) => n.is_i64() || n.is_u64(),
            Some(_) => false,
        };
        let method = message.get("method").and_then(Json::as_str);
        if method.is_none() && (message.contains_key("result") || message.contains_key("error")) {
            return None;
        }
        let (Some(method), true, Some("2.0")) = (method, valid_id, message.get("jsonrpc").and_then(Json::as_str)) else {
            let id = id.filter(|_| valid_id).unwrap_or(Json::Null);
            return Some(reply(
                id,
                Err(failure(INVALID_REQUEST, "not a JSON-RPC 2.0 request: jsonrpc \"2.0\", a method, and a string or integer id")),
            ));
        };
        let id = id?;
        let empty = Map::new();
        let params = match message.get("params") {
            None => &empty,
            Some(Json::Object(p)) => p,
            Some(_) => return Some(reply(id, Err(failure(INVALID_PARAMS, "params must be an object")))),
        };
        Some(reply(id, self.dispatch(method, params)))
    }

    fn dispatch(&mut self, method: &str, params: &Map<String, Json>) -> Result<Json, Failure> {
        let era = self.era(method, params)?;
        let mut result = match (method, &era) {
            ("initialize", _) => self.initialize(params),
            ("ping", Era::Handshake) => json!({}),
            ("server/discover", _) => discover(),
            ("tools/list", _) => tools(&era),
            ("tools/call", _) => self.call(params)?,
            (other, _) => return Err(failure(METHOD_NOT_FOUND, format!("method '{other}' is not implemented"))),
        };
        if let Era::Modern = era {
            result["resultType"] = json!("complete");
            let meta = result.as_object_mut().and_then(|r| r.entry("_meta").or_insert_with(|| json!({})).as_object_mut());
            if let Some(meta) = meta {
                meta.insert(META_SERVER.into(), server_info());
            }
        }
        Ok(result)
    }

    fn era(&self, method: &str, params: &Map<String, Json>) -> Result<Era, Failure> {
        let meta = params.get("_meta").and_then(Json::as_object);
        let version = meta.and_then(|m| m.get(META_VERSION)).and_then(Json::as_str);
        let capabilities = meta.and_then(|m| m.get(META_CAPABILITIES)).filter(|c| c.is_object());
        match (version, capabilities) {
            (Some(VERSION), Some(_)) => Ok(Era::Modern),
            (Some(VERSION), None) => Err(failure(INVALID_PARAMS, format!("missing _meta[\"{META_CAPABILITIES}\"]"))),
            (Some(other), _) => Err(Failure {
                code: UNSUPPORTED_VERSION,
                message: "Unsupported protocol version".into(),
                data: Some(json!({ "supported": [VERSION], "requested": other })),
            }),
            (None, _) if self.handshake.is_some() || matches!(method, "initialize" | "ping") => Ok(Era::Handshake),
            (None, _) => Err(failure(
                INVALID_PARAMS,
                format!("missing _meta[\"{META_VERSION}\"] and _meta[\"{META_CAPABILITIES}\"]; send them, or open with initialize"),
            )),
        }
    }

    fn initialize(&mut self, params: &Map<String, Json>) -> Json {
        let asked = params.get("protocolVersion").and_then(Json::as_str).unwrap_or_default();
        let version = HANDSHAKE_VERSIONS.iter().find(|v| **v == asked).copied().unwrap_or(HANDSHAKE_VERSIONS[0]);
        self.handshake = Some(version.to_string());
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": server_info(),
            "instructions": INSTRUCTIONS,
        })
    }

    fn call(&self, params: &Map<String, Json>) -> Result<Json, Failure> {
        let name = params.get("name").and_then(Json::as_str).unwrap_or_default();
        let op = ops::find(name).ok_or_else(|| failure(INVALID_PARAMS, format!("Unknown tool: {name}")))?;
        let empty = Map::new();
        let args = match params.get("arguments") {
            None | Some(Json::Null) => Ok(&empty),
            Some(Json::Object(a)) => Ok(a),
            Some(_) => Err("arguments must be an object".to_string()),
        };
        let context = ops::Context::new(ops::Scope::Project(&self.root), self.device);
        let run = args.and_then(|a| {
            std::panic::catch_unwind(AssertUnwindSafe(|| ops::run(op, &context, a)))
                .unwrap_or_else(|_| Err(format!("{name} failed unexpectedly")))
        });
        Ok(match run {
            Ok(outcome) => json!({
                "content": [{ "type": "text", "text": outcome.json.to_string() }],
                "structuredContent": outcome.json,
                "isError": false,
            }),
            Err(reason) => json!({ "content": [{ "type": "text", "text": reason }], "isError": true }),
        })
    }
}

fn server_info() -> Json {
    json!({ "name": "iron", "title": "IRON", "version": env!("CARGO_PKG_VERSION") })
}

fn discover() -> Json {
    json!({
        "supportedVersions": [VERSION],
        "capabilities": { "tools": {} },
        "instructions": INSTRUCTIONS,
        "ttlMs": CACHE_TTL_MS,
        "cacheScope": "public",
    })
}

fn tools(era: &Era) -> Json {
    let tools: Vec<Json> = OPERATIONS
        .iter()
        .map(|op| {
            json!({
                "name": op.name,
                "title": op.title,
                "description": op.description,
                "inputSchema": op.input_schema(),
                "annotations": {
                    "title": op.title,
                    "readOnlyHint": !op.effects.writes,
                    "destructiveHint": op.effects.destructive,
                    "idempotentHint": op.effects.idempotent,
                    "openWorldHint": op.effects.reads_device,
                },
            })
        })
        .collect();
    match era {
        Era::Modern => json!({ "tools": tools, "ttlMs": CACHE_TTL_MS, "cacheScope": "public" }),
        Era::Handshake => json!({ "tools": tools }),
    }
}
