//! `humle-feedback`: collects improvement suggestions for humle.
//!
//! AI agents (and people) send one suggestion per request, usually with
//! `humle feedback "..."`, which posts to `https://humle.brbb.dk/api/feedback`:
//!
//! ```text
//! POST /api/feedback   {"text": "...", "kind": "idea", "command": "refs", "version": "0.5.0", "os": "linux"}
//! GET  /api/feedback   how to send one (plain text, for an agent that finds the URL)
//! GET  /api/feedback/health
//! ```
//!
//! Suggestions are appended to a JSON Lines file. No IP address or other
//! client detail is stored: addresses are only kept in memory for the rate
//! limit. Runs behind nginx (which terminates TLS and sets `X-Real-IP`).
//!
//! ```text
//! humle-feedback serve [--addr 127.0.0.1:6010] [--file feedback.jsonl]
//! humle-feedback list  [--file feedback.jsonl] [--last N]
//! ```

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use serde_json::{Map, Value, json};

const DEFAULT_ADDR: &str = "127.0.0.1:6010";
const DEFAULT_FILE: &str = "feedback.jsonl";
/// Request bodies larger than this are refused.
const MAX_BODY: usize = 16 * 1024;
const MIN_TEXT: usize = 10;
const MAX_TEXT: usize = 4000;
const KINDS: [&str; 5] = ["idea", "bug", "missing", "docs", "other"];
/// Suggestions per client address per hour, and from everyone per day.
const PER_CLIENT_HOUR: usize = 30;
const ALL_PER_DAY: usize = 2000;

const HOW_TO: &str = "humle feedback: suggest an improvement to humle (https://humle.brbb.dk).

POST this URL with a JSON body, one suggestion per request:
  {\"text\": \"what would make humle better, 10-4000 chars\",
   \"kind\": \"idea | bug | missing | docs | other\",
   \"command\": \"the humle command it is about, e.g. refs (optional)\",
   \"version\": \"humle --version (optional)\", \"os\": \"linux (optional)\"}

  curl -sS https://humle.brbb.dk/api/feedback -H 'content-type: application/json' \\
    -d '{\"kind\":\"missing\",\"command\":\"refs\",\"text\":\"refs cannot limit hits to one file type\"}'

With humle installed: humle feedback --kind missing --command refs \"...\"

Write about humle only. Never include code, file paths, project or company
names, people, or secrets: describe the problem in general terms.
";

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let mut addr = std::env::var("HUMLE_FEEDBACK_ADDR").unwrap_or_else(|_| DEFAULT_ADDR.into());
    let mut file = PathBuf::from(std::env::var("HUMLE_FEEDBACK_FILE").unwrap_or_else(|_| DEFAULT_FILE.into()));
    let mut last = 50usize;
    while let Some(a) = args.next() {
        let mut val = || args.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--addr" => addr = val()?,
            "--file" => file = val()?.into(),
            "--last" => last = val()?.parse().context("--last takes a number")?,
            _ => bail!("unknown argument {a}"),
        }
    }
    match cmd.as_str() {
        "serve" => serve(&addr, file),
        "list" => list(&file, last),
        _ => {
            eprintln!("usage: humle-feedback serve [--addr {DEFAULT_ADDR}] [--file {DEFAULT_FILE}]\n       humle-feedback list [--file {DEFAULT_FILE}] [--last N]");
            std::process::exit(2);
        }
    }
}

/// What the server shares between connections.
struct State {
    file: PathBuf,
    /// Recent accepted requests: per client, and from everyone.
    clients: HashMap<IpAddr, Vec<Instant>>,
    all: Vec<Instant>,
}

impl State {
    /// Records a request from `ip` unless it is over a limit.
    fn admit(&mut self, ip: IpAddr, now: Instant) -> Result<(), &'static str> {
        let hour = Duration::from_secs(3600);
        let day = Duration::from_secs(86_400);
        self.all.retain(|t| now.duration_since(*t) < day);
        self.clients.retain(|_, ts| {
            ts.retain(|t| now.duration_since(*t) < hour);
            !ts.is_empty()
        });
        if self.all.len() >= ALL_PER_DAY {
            return Err("too many suggestions today, try again tomorrow");
        }
        let mine = self.clients.entry(ip).or_default();
        if mine.len() >= PER_CLIENT_HOUR {
            return Err("too many suggestions from you this hour");
        }
        mine.push(now);
        self.all.push(now);
        Ok(())
    }
}

fn serve(addr: &str, file: PathBuf) -> anyhow::Result<()> {
    let listener = TcpListener::bind(addr).with_context(|| format!("binding {addr}"))?;
    eprintln!("humle-feedback: listening on {addr}, writing {}", file.display());
    let state = Arc::new(Mutex::new(State { file, clients: HashMap::new(), all: Vec::new() }));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let state = Arc::clone(&state);
        std::thread::spawn(move || {
            if let Err(e) = handle(stream, &state) {
                eprintln!("humle-feedback: {e}");
            }
        });
    }
    Ok(())
}

struct Request {
    method: String,
    path: String,
    /// `X-Real-IP` (set by nginx) when the connection comes from this machine.
    client: IpAddr,
    body: Vec<u8>,
}

/// Peers whose `X-Real-IP` is believed: this machine and private networks
/// (the site's nginx container reaches us over a Docker network).
fn trusted_proxy(peer: IpAddr) -> bool {
    match peer {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}


fn read_request(stream: &TcpStream) -> anyhow::Result<Result<Request, (u16, &'static str)>> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let peer = stream.peer_addr()?.ip();
    let mut reader = BufReader::new(stream.take(MAX_BODY as u64 + 8 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").split('?').next().unwrap_or("/").to_string();
    let (mut length, mut real_ip) = (0usize, None);
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        let Some((k, v)) = h.split_once(':') else { continue };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "content-length" => length = v.parse().unwrap_or(usize::MAX),
            "x-real-ip" => real_ip = v.parse::<IpAddr>().ok(),
            _ => {}
        }
    }
    if length > MAX_BODY {
        return Ok(Err((413, "the body is too large (16 KiB at most)")));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let client = if trusted_proxy(peer) { real_ip.unwrap_or(peer) } else { peer };
    Ok(Ok(Request { method, path, client, body }))
}

fn handle(mut stream: TcpStream, state: &Mutex<State>) -> anyhow::Result<()> {
    let req = match read_request(&stream)? {
        Ok(r) => r,
        Err((status, msg)) => return respond_json(&mut stream, status, &json!({ "error": msg })),
    };
    let path = req.path.trim_end_matches('/');
    match (req.method.as_str(), path) {
        ("GET" | "HEAD", "/api/feedback/health") => respond(&mut stream, 200, "text/plain", b"ok\n"),
        ("GET" | "HEAD", "/api/feedback") => respond(&mut stream, 200, "text/plain; charset=utf-8", HOW_TO.as_bytes()),
        ("POST", "/api/feedback") => {
            let entry = match validate(&req.body) {
                Ok(e) => e,
                Err(msg) => return respond_json(&mut stream, 400, &json!({ "error": msg, "help": "GET /api/feedback" })),
            };
            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(msg) = st.admit(req.client, Instant::now()) {
                return respond_json(&mut stream, 429, &json!({ "error": msg }));
            }
            append(&st.file, &entry)?;
            drop(st);
            respond_json(&mut stream, 201, &json!({ "ok": true, "thanks": "recorded; the humle maintainers read every suggestion" }))
        }
        (_, "/api/feedback" | "/api/feedback/health") => respond_json(&mut stream, 405, &json!({ "error": "use POST to send, GET for help" })),
        _ => respond_json(&mut stream, 404, &json!({ "error": "not found", "help": "GET /api/feedback" })),
    }
}

/// The entry to store, from a request body: known fields only, checked and trimmed.
fn validate(body: &[u8]) -> Result<Value, String> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "the body is not JSON".to_string())?;
    let obj = v.as_object().ok_or("the body must be a JSON object")?;
    let text = obj.get("text").and_then(Value::as_str).map(str::trim).unwrap_or("");
    let chars = text.chars().count();
    if chars < MIN_TEXT {
        return Err(format!("\"text\" is required ({MIN_TEXT}-{MAX_TEXT} characters)"));
    }
    if chars > MAX_TEXT {
        return Err(format!("\"text\" is too long ({MAX_TEXT} characters at most)"));
    }
    let kind = obj.get("kind").and_then(Value::as_str).map(|k| k.trim().to_ascii_lowercase()).unwrap_or_else(|| "other".into());
    if !KINDS.contains(&kind.as_str()) {
        return Err(format!("\"kind\" must be one of {}", KINDS.join(", ")));
    }
    let mut entry = Map::new();
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    entry.insert("t".into(), json!(t));
    entry.insert("kind".into(), json!(kind));
    entry.insert("text".into(), json!(text));
    for (key, max) in [("command", 64), ("version", 32), ("os", 32)] {
        if let Some(s) = obj.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            let s: String = s.chars().filter(|c| !c.is_control()).take(max).collect();
            entry.insert(key.into(), json!(s));
        }
    }
    Ok(Value::Object(entry))
}

fn append(file: &Path, entry: &Value) -> anyhow::Result<()> {
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(file).with_context(|| format!("opening {}", file.display()))?;
    writeln!(f, "{entry}")?;
    Ok(())
}

fn respond_json(stream: &mut TcpStream, status: u16, body: &Value) -> anyhow::Result<()> {
    respond(stream, status, "application/json", format!("{body}\n").as_bytes())
}

fn respond(stream: &mut TcpStream, status: u16, ctype: &str, body: &[u8]) -> anyhow::Result<()> {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    Ok(())
}

/// `humle-feedback list`: the last `n` suggestions, oldest first.
fn list(file: &Path, n: usize) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut out = String::new();
    for l in &lines[lines.len().saturating_sub(n)..] {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let when = v.get("t").and_then(Value::as_u64).unwrap_or(0);
        let about = [s("command"), s("version"), s("os")].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
        out += &format!("[{when}] {}{}\n  {}\n", s("kind"), if about.is_empty() { String::new() } else { format!(" ({about})") }, s("text"));
    }
    out += &format!("{} of {} suggestions\n", lines.len().min(n), lines.len());
    print!("{out}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_keeps_known_fields_only() {
        let e = validate(br#"{"text":"  refs should filter by extension  ","kind":"Missing","command":"refs","path":"/home/x","os":"linux"}"#).unwrap();
        assert_eq!(e["text"], "refs should filter by extension");
        assert_eq!(e["kind"], "missing");
        assert_eq!(e["command"], "refs");
        assert!(e.get("path").is_none());
        assert!(validate(br#"{"text":"short"}"#).is_err());
        assert!(validate(br#"{"text":"long enough text","kind":"rant"}"#).is_err());
        assert!(validate(b"not json").is_err());
        assert_eq!(validate(br#"{"text":"no kind given here"}"#).unwrap()["kind"], "other");
    }

    #[test]
    fn rate_limits() {
        let mut st = State { file: PathBuf::new(), clients: HashMap::new(), all: Vec::new() };
        let (a, b): (IpAddr, IpAddr) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        let now = Instant::now();
        for _ in 0..PER_CLIENT_HOUR {
            st.admit(a, now).unwrap();
        }
        assert!(st.admit(a, now).is_err());
        assert!(st.admit(b, now).is_ok());
    }
}
