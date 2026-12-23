use std::fmt::Write;
use std::net::IpAddr;
use std::time::Duration;

use iron_config::visible::one_line;
use iron_domain::time::{Millis, Timestamp};
use rustls::{CertificateError, Error as TlsError};
use serde_json::{json, Map, Value as Json};
use ureq::config::IpFamily;
use ureq::http::{Response, Uri};
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body};

use crate::mcp::{size, MAX_ANSWER_CHARS};
use crate::ops::Outcome;

pub const URL_VARIABLE: &str = "IRON_SITE_URL";
pub const TOKEN_VARIABLE: &str = "IRON_SITE_TOKEN";
pub const TOKEN_FILE_VARIABLE: &str = "IRON_SITE_TOKEN_FILE";
pub const CERT_VARIABLE: &str = "IRON_SITE_CERT";
pub const DEFAULT_URL: &str = "http://127.0.0.1:4000";
pub const WHAT: [&str; 4] = ["values", "alarms", "history", "commands"];
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
const DEFAULT_PAGE: usize = 50;
const MAX_PAGE: usize = 200;
const PAGE_AND_BRACKETS_CHARS: usize = 200;
const COMMANDS_COVERED: &str = "the 50 latest commands of the site; its journal on the server's host has all";
const RAW_UP_TO: Millis = Millis::from_mins(10);
const MINUTES_UP_TO: Millis = Millis::from_hours(6);
const HOURS_UP_TO: Millis = Millis::from_days(30);
const COMMAND_FIELDS: [&str; 10] =
    ["id", "command", "value", "previous", "identity", "role", "state", "reason", "verified", "outcome_unknown"];

pub struct Site {
    base: String,
    token: Option<String>,
    agent: Agent,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ask {
    pub what: String,
    pub tag: Option<String>,
    pub area: Option<String>,
    pub last: Option<String>,
    pub width: Option<String>,
    pub limit: Option<String>,
    pub offset: Option<String>,
}

fn is_this_machine(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost") || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn base_of(url: &str) -> Result<String, String> {
    let shape = || format!("{URL_VARIABLE} must be https://HOST[:PORT], or http:// for a server on this machine");
    let uri: Uri = url.parse().map_err(|_| shape())?;
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else { return Err(shape()) };
    if authority.as_str().contains('@') || !matches!(uri.path(), "" | "/") || uri.query().is_some() {
        return Err(shape());
    }
    match scheme {
        "https" => {}
        "http" if is_this_machine(authority.host()) => {}
        "http" => {
            return Err(format!("{URL_VARIABLE} is plain http to another machine, where anyone on the way reads the token; use https"))
        }
        _ => return Err(shape()),
    }
    Ok(format!("{scheme}://{authority}"))
}

fn from_file(variable: &str) -> Result<Option<String>, String> {
    let Some(path) = std::env::var_os(variable) else { return Ok(None) };
    std::fs::read_to_string(&path).map(Some).map_err(|e| format!("{variable}: cannot read its file: {}", e.kind()))
}

fn names_in_certificate(e: &ureq::Error) -> Option<Vec<String>> {
    let tls = match e {
        ureq::Error::Rustls(tls) => tls,
        ureq::Error::Io(io) => io.get_ref()?.downcast_ref::<TlsError>()?,
        _ => return None,
    };
    let TlsError::InvalidCertificate(CertificateError::NotValidForNameContext { presented, .. }) = tls else { return None };
    let bare =
        |name: &String| name.split_once('(').map_or(name.as_str(), |(_, inner)| inner.trim_end_matches(')')).trim_matches('"').to_string();
    Some(presented.iter().map(bare).collect())
}

fn no_address_answered(e: &ureq::Error) -> bool {
    use std::io::ErrorKind::{AddrNotAvailable, ConnectionRefused, HostUnreachable, NetworkUnreachable};
    matches!(e, ureq::Error::Io(io) if matches!(io.kind(), AddrNotAvailable | ConnectionRefused | HostUnreachable | NetworkUnreachable))
}

impl Site {
    pub fn from_env() -> Result<Site, String> {
        let url = std::env::var(URL_VARIABLE).unwrap_or_else(|_| DEFAULT_URL.into());
        let token = match std::env::var(TOKEN_VARIABLE) {
            Ok(token) => Some(token),
            Err(_) => from_file(TOKEN_FILE_VARIABLE)?,
        };
        Site::new(&url, token, from_file(CERT_VARIABLE)?.as_deref())
    }

    pub fn new(url: &str, token: Option<String>, cert: Option<&str>) -> Result<Site, String> {
        let base = base_of(url)?;
        let roots = match cert {
            None => RootCerts::WebPki,
            Some(pem) => Certificate::from_pem(pem.as_bytes())
                .map(|cert| RootCerts::from([cert]))
                .map_err(|_| format!("{CERT_VARIABLE}: the file holds no PEM certificate"))?,
        };
        let tls = TlsConfig::builder().provider(TlsProvider::Rustls).root_certs(roots).build();
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .timeout_global(Some(TIMEOUT))
            .tls_config(tls)
            .build()
            .new_agent();
        let token = token.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        Ok(Site { base, token, agent })
    }

    fn unreachable(&self, e: &ureq::Error) -> String {
        let base = &self.base;
        let refused_by_tls = |io: &std::io::Error| base.starts_with("https") && io.kind() == std::io::ErrorKind::InvalidData;
        if let Some(names) = names_in_certificate(e) {
            let host = base.parse::<Uri>().ok().and_then(|uri| uri.host().map(str::to_string)).unwrap_or_default();
            let names = if names.is_empty() { "no address at all".to_string() } else { one_line(&names.join(", ")) };
            return format!(
                "{base}: its certificate is for {names}, not for {host}; set {URL_VARIABLE} to a name or address the certificate has, or \
                 start the server with --tls-cert and --tls-key naming a certificate for {host}"
            );
        }
        match e {
            e if matches!(e, ureq::Error::Tls(_) | ureq::Error::Rustls(_)) || matches!(e, ureq::Error::Io(io) if refused_by_tls(io)) => {
                format!(
                    "{base}: its certificate is not trusted; for a self-signed one, copy tls/cert.pem from the server's data directory \
                 and name the copy in {CERT_VARIABLE}"
                )
            }
            ureq::Error::Timeout(_) => format!("{base} did not answer within {} s", TIMEOUT.as_secs()),
            ureq::Error::Http(_) => format!("{TOKEN_VARIABLE} holds characters a token never has"),
            _ => {
                format!("no IRON server answers at {base}; start one with `iron server --sim`, or set {URL_VARIABLE} to the site's address")
            }
        }
    }

    fn ask(&self, path: &str, query: &[(&str, &str)], family: IpFamily) -> Result<Response<Body>, ureq::Error> {
        let mut request = self.agent.get(format!("{}{path}", self.base)).query_pairs(query.iter().copied());
        if let Some(token) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        request.config().ip_family(family).build().call()
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Json, String> {
        let answer = match self.ask(path, query, IpFamily::Any) {
            Err(e) if no_address_answered(&e) => self.ask(path, query, IpFamily::Ipv4Only),
            answer => answer,
        };
        let mut response = answer.map_err(|e| self.unreachable(&e))?;
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MAX_RESPONSE_BYTES).read_to_string().map_err(|e| self.unreachable(&e))?;
        let doc: Json = serde_json::from_str(&body).unwrap_or(Json::Null);
        if status == 200 && doc.is_object() {
            return Ok(doc);
        }
        let error = &doc["error"];
        let said = error["message"].as_str().map_or_else(|| format!("HTTP {status}, not an IRON answer"), str::to_string);
        let said = self.token.as_ref().map_or(said.clone(), |token| said.replace(token.as_str(), "<token>"));
        Err(match error["code"].as_str() {
            Some("unauthenticated") => format!(
                "{} needs a read token: a person runs `iron token add NAME` on the server's host, saves what it prints to a file, and \
                 starts this program with {TOKEN_FILE_VARIABLE} naming that file",
                self.base
            ),
            Some("unknown_tag") => format!("{said}; `site` with what=values lists the tags the running site has"),
            _ => format!("{}: {said}", self.base),
        })
    }
}

fn ago(ts: &Json, now: Timestamp) -> Json {
    ts.as_i64().map_or(Json::Null, |ts| json!(now.saturating_since(Timestamp::from_epoch_ms(ts)).as_ms() / 1_000))
}

fn aged(mut entry: Json, now: Timestamp, times: &[(&str, &str)]) -> Json {
    if let Some(fields) = entry.as_object_mut() {
        for (time, age) in times {
            if let Some(ts) = fields.remove(*time) {
                fields.insert((*age).into(), ago(&ts, now));
            }
        }
        fields.retain(|name, v| !(v.is_null() || (name == "clock_suspect" && *v == json!(false))));
    }
    entry
}

fn number(given: Option<&String>, name: &str, default: usize) -> Result<usize, String> {
    given.map_or(Ok(default), |text| text.parse().map_err(|_| format!("site: {name} is a whole number, not '{text}'")))
}

fn width_for(span: Millis) -> &'static str {
    match span {
        s if s <= RAW_UP_TO => "raw",
        s if s <= MINUTES_UP_TO => "1m",
        s if s <= HOURS_UP_TO => "1h",
        _ => "1d",
    }
}

fn entries(doc: &Json, key: &str) -> Vec<Json> {
    doc[key].as_array().cloned().unwrap_or_default()
}

fn text_of(entry: &Json) -> String {
    let fields = entry.as_object().into_iter().flatten();
    fields.map(|(k, v)| format!("{k}={}", v.as_str().map_or_else(|| v.to_string(), one_line))).collect::<Vec<_>>().join("  ")
}

fn page_that_fits(entries: impl Iterator<Item = Json>, room: usize) -> Vec<Json> {
    let mut used = 0;
    entries
        .enumerate()
        .take_while(|(i, entry)| {
            used += size(entry) + 1;
            *i == 0 || used <= room
        })
        .map(|(_, entry)| entry)
        .collect()
}

fn unused(ask: &Ask) -> Result<(), String> {
    let history = ask.what == "history";
    if ask.what == "commands" && ask.tag.is_some() {
        return Err("site: --tag does not apply to commands, which have no tag; narrow them with area".into());
    }
    match [("--last", &ask.last), ("--width", &ask.width)].into_iter().find(|(_, given)| !history && given.is_some()) {
        Some((flag, _)) => Err(format!("site: {flag} applies to history only")),
        None => Ok(()),
    }
}

pub fn read(site: &Site, ask: &Ask) -> Result<Outcome, String> {
    unused(ask)?;
    let limit = number(ask.limit.as_ref(), "limit", DEFAULT_PAGE)?.clamp(1, MAX_PAGE);
    let offset = number(ask.offset.as_ref(), "offset", 0)?;
    let current = site.get("/api/v1/current", &ask.tag.iter().map(|t| ("tag", t.as_str())).collect::<Vec<_>>())?;
    let now = Timestamp::from_epoch_ms(current["now"].as_i64().ok_or("the site did not say its time")?);
    let of_ask = |name: &Json| {
        let name = name.as_str().unwrap_or_default();
        ask.tag.as_ref().is_none_or(|t| t == name) && ask.area.as_ref().is_none_or(|a| name.split('.').next() == Some(a.as_str()))
    };
    let mut answer = Map::from_iter([("status".to_string(), json!("ok")), ("what".to_string(), json!(ask.what))]);
    let all: Vec<Json> = match ask.what.as_str() {
        "values" => {
            let tags = site.get("/api/v1/tags", &[])?;
            let unit = |name: &str| entries(&tags, "tags").iter().find(|t| t["path"] == name).map_or(Json::Null, |t| t["unit"].clone());
            let states = current["tags"].as_object().into_iter().flatten();
            let value = |(name, state): (&String, &Json)| {
                let mut entry = if state.is_null() { json!({ "quality": "NO VALUE" }) } else { state.clone() };
                let value = entry["value"].take();
                let mut entry = aged(entry, now, &[("ts", "age_s")]);
                entry["tag"] = json!(name);
                entry["value"] = value;
                entry["unit"] = unit(name);
                entry
            };
            states.map(value).filter(|entry| of_ask(&entry["tag"])).collect()
        }
        "alarms" => {
            let doc = site.get("/api/v1/alarms", &[])?;
            answer.insert("flood".into(), doc["flood"].clone());
            let standing = |a: &Json| a["active"] == true || a["unacknowledged"] == true;
            let shown = |a: Json| aged(a, now, &[("since", "since_s")]);
            entries(&doc, "alarms").into_iter().filter(|a| standing(a) && of_ask(&a["tag"])).map(shown).collect()
        }
        "history" => {
            let tag = ask.tag.as_deref().ok_or("site: history needs `tag`, one tag's path")?;
            let last = ask.last.as_deref().unwrap_or("1h");
            let span = Millis::parse(last)
                .filter(|s| s.is_positive())
                .ok_or_else(|| format!("site: '{last}' is no span; write 30m, 6h, or 7d"))?;
            let width = ask.width.as_deref().unwrap_or(width_for(span));
            let (from, to) = (now.saturating_sub(span).epoch_ms().to_string(), now.epoch_ms().to_string());
            let doc = site.get("/api/v1/history", &[("tag", tag), ("from", &from), ("to", &to), ("width", width)])?;
            answer.extend([("tag".to_string(), json!(tag)), ("last".to_string(), json!(last)), ("width".to_string(), json!(width))]);
            let times = [("ts", "ago_s"), ("start", "start_ago_s"), ("from", "from_ago_s"), ("to", "to_ago_s")];
            let shown = |mut entry: Json| {
                let covered = entry["covered"].take();
                let mut entry = aged(entry, now, &times);
                if !covered.is_null() {
                    entry["covered_ms"] = covered;
                }
                entry
            };
            entries(&doc, if width == "raw" { "items" } else { "buckets" }).into_iter().rev().map(shown).collect()
        }
        _ => {
            let doc = site.get("/api/v1/commands", &[])?;
            answer.insert("covers".into(), json!(COMMANDS_COVERED));
            answer.insert("commands_enabled".into(), doc["enabled"].clone());
            answer.insert("manual".into(), doc["manual"].clone());
            let shown = |entry: Json| {
                let kept = COMMAND_FIELDS.iter().map(|f| ((*f).to_string(), entry[*f].clone()));
                let mut kept: Map<String, Json> = kept.collect();
                kept.insert("issued_at".into(), entry["issued_at"].clone());
                aged(Json::Object(kept), now, &[("issued_at", "issued_ago_s")])
            };
            let of_area = |c: &Json| ask.area.as_ref().is_none_or(|a| c["command"].as_str().and_then(|c| c.split('.').next()) == Some(a));
            entries(&doc, "commands").into_iter().filter(of_area).map(shown).collect()
        }
    };
    let of = all.len();
    let room = MAX_ANSWER_CHARS.saturating_sub(answer.values().map(size).sum::<usize>() + PAGE_AND_BRACKETS_CHARS);
    let shown = page_that_fits(all.into_iter().skip(offset).take(limit), room);
    let next = offset + shown.len();
    let mut page = json!({ "offset": offset, "shown": shown.len(), "of": of });
    let mut text: String = shown.iter().map(|entry| format!("{}\n", text_of(entry))).collect();
    if next < of && !shown.is_empty() {
        page["next_offset"] = json!(next);
        let _ = writeln!(text, "{} of {of} shown; --offset {next} for more", shown.len());
    }
    if ask.what == "commands" {
        let _ = writeln!(text, "from {COMMANDS_COVERED}");
    }
    if of == 0 {
        text.push_str("nothing to show\n");
    }
    answer.insert(ask.what.clone(), Json::Array(shown));
    answer.insert("page".into(), page);
    Ok(Outcome { json: Json::Object(answer), text, ok: true })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};

    use ureq::config::Config;
    use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
    use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

    use super::*;

    const ADDRESSES_UREQ_KEEPS: usize = 16;

    #[derive(Debug)]
    struct ManyAddresses(Vec<SocketAddr>);

    impl Resolver for ManyAddresses {
        fn resolve(&self, _: &Uri, config: &Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
            let mut kept = self.empty();
            config.ip_family().keep_wanted(self.0.iter().copied()).take(ADDRESSES_UREQ_KEEPS).for_each(|address| kept.push(address));
            Ok(kept)
        }
    }

    #[test]
    fn req_agt_020_a_host_with_more_ipv6_addresses_than_are_tried_is_reached_over_ipv4() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let answers = listener.local_addr().unwrap();
        let refuses = SocketAddr::new("::1".parse().unwrap(), answers.port());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]).unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
        });
        let addresses = ManyAddresses([vec![refuses; ADDRESSES_UREQ_KEEPS + 1], vec![answers]].concat());
        let agent = Agent::with_parts(Agent::config_builder().proxy(None).build(), DefaultConnector::new(), addresses);
        let site = Site { base: format!("http://localhost:{}", answers.port()), token: None, agent };
        assert_eq!(site.get("/api/v1/current", &[]), Ok(json!({})));
    }
}
