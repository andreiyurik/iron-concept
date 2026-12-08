use crate::ops::{self, OPERATIONS};
use serde_json::{json, Map, Value as Json};
use std::io::{self, BufRead, Write};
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
                            imports an IO list; without map it only proposes the column mapping. No tool sends commands, touches a \
                            running site, or deploys.";

pub struct Server {
    root: PathBuf,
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

impl Server {
    #[must_use]
    pub fn new(root: &Path) -> Server {
        Server { root: root.to_path_buf(), handshake: None }
    }

    pub fn serve(&mut self, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            if let Some(reply) = self.handle(&line) {
                writeln!(output, "{reply}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn handle(&mut self, line: &str) -> Option<String> {
        let reply = |id: Json, outcome: Result<Json, Failure>| {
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
            Some(body.to_string())
        };
        let message: Json = match serde_json::from_str(line) {
            Ok(m) => m,
            Err(e) => return reply(Json::Null, Err(failure(PARSE_ERROR, format!("not JSON: {e}")))),
        };
        let Json::Object(message) = message else {
            return reply(Json::Null, Err(failure(INVALID_REQUEST, "expected one JSON-RPC message object; batches are not supported")));
        };
        let id = message.get("id").cloned();
        let valid_id = matches!(id, None | Some(Json::String(_) | Json::Number(_)));
        let method = message.get("method").and_then(Json::as_str);
        let (Some(method), true, Some("2.0")) = (method, valid_id, message.get("jsonrpc").and_then(Json::as_str)) else {
            return reply(id.filter(|_| valid_id).unwrap_or(Json::Null), Err(failure(INVALID_REQUEST, "not a JSON-RPC 2.0 request")));
        };
        let empty = Map::new();
        let params = match message.get("params") {
            None => &empty,
            Some(Json::Object(p)) => p,
            Some(_) => return reply(id?, Err(failure(INVALID_PARAMS, "params must be an object"))),
        };
        let id = id?;
        let outcome = self.dispatch(method, params)?;
        reply(id, outcome)
    }

    fn dispatch(&mut self, method: &str, params: &Map<String, Json>) -> Option<Result<Json, Failure>> {
        if method.starts_with("notifications/") {
            return None;
        }
        Some(match method {
            "initialize" => Ok(self.initialize(params)),
            "ping" if self.handshake.is_some() => Ok(json!({})),
            "server/discover" | "tools/list" | "tools/call" => self.modern(params).and_then(|()| {
                let mut result = match method {
                    "server/discover" => discover(),
                    "tools/list" => tools(),
                    _ => self.call(params)?,
                };
                if self.handshake.is_none() {
                    result["resultType"] = json!("complete");
                }
                Ok(result)
            }),
            other => Err(failure(METHOD_NOT_FOUND, format!("method '{other}' is not implemented"))),
        })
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

    fn modern(&self, params: &Map<String, Json>) -> Result<(), Failure> {
        if self.handshake.is_some() {
            return Ok(());
        }
        let meta = params.get("_meta").and_then(Json::as_object);
        let version = meta.and_then(|m| m.get(META_VERSION)).and_then(Json::as_str);
        let capabilities = meta.and_then(|m| m.get(META_CAPABILITIES)).filter(|c| c.is_object());
        match (version, capabilities) {
            (Some(VERSION), Some(_)) => Ok(()),
            (Some(other), Some(_)) => Err(Failure {
                code: UNSUPPORTED_VERSION,
                message: "Unsupported protocol version".into(),
                data: Some(json!({ "supported": [VERSION], "requested": other })),
            }),
            _ => Err(failure(
                INVALID_PARAMS,
                format!("missing _meta[\"{META_VERSION}\"] or _meta[\"{META_CAPABILITIES}\"]; send them, or open with initialize"),
            )),
        }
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
        Ok(match args.and_then(|a| ops::run(op, &self.root, a)) {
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
    let mut meta = Map::new();
    meta.insert(META_SERVER.into(), server_info());
    json!({
        "supportedVersions": [VERSION],
        "capabilities": { "tools": {} },
        "instructions": INSTRUCTIONS,
        "_meta": meta,
    })
}

fn tools() -> Json {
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
                    "readOnlyHint": !op.writes,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": false,
                },
            })
        })
        .collect();
    json!({ "tools": tools })
}
