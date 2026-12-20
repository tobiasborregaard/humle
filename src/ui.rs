//! `humle ui`: serves the live view (assets/live.html, built into the binary:
//! WebGPU graph, no framework) and the live feed on localhost. `humle ui --ensure` starts it in the
//! background only when nothing is listening on the port yet.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use anyhow::Context;

use crate::live;

/// 6000 would be nicer, but browsers refuse it (ERR_UNSAFE_PORT, X11).
pub const DEFAULT_PORT: u16 = 6001;

pub fn port() -> u16 {
    std::env::var("HUMLE_UI_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT)
}

pub fn listening(port: u16) -> bool {
    TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(150)).is_ok()
}

/// Starts `humle ui` in the background unless something already listens on
/// the port. Returns the URL either way.
pub fn ensure(port: u16) -> anyhow::Result<String> {
    let url = format!("http://localhost:{port}/");
    if listening(port) {
        return Ok(url);
    }
    let exe = std::env::current_exe().context("cannot find the humle binary")?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["ui", "--port", &port.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        // Own process group: outlives the hook or shell that started it.
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().context("cannot start the UI server")?;
    for _ in 0..20 {
        if listening(port) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(url)
}

pub fn serve(port: u16) -> anyhow::Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", port)).with_context(|| format!("port {port} is busy"))?;
    eprintln!("humle: live view at http://localhost:{port}/");
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || {
            let _ = handle(stream);
        });
    }
    Ok(String::new())
}

const LIVE_HTML: &str = include_str!("../assets/live.html");
const FAVICON: &str = include_str!("../assets/favicon.svg");

fn handle(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = String::new();
    let mut reader = BufReader::new(stream.try_clone()?);
    reader.read_line(&mut line)?;
    let mut origin_ok = true;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? <= 2 {
            break;
        }
        // Only the page itself may clear history, not other sites.
        let lower = h.to_ascii_lowercase();
        if let Some(o) = lower.strip_prefix("origin:") {
            let o = o.trim();
            origin_ok = o.starts_with("http://localhost:") || o.starts_with("http://127.0.0.1:");
        }
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    let head = method == "HEAD";
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = path.split('#').next().unwrap_or("/");
    // `?root=<project root>`: one project's feed instead of the most recent one.
    let root = query.split('&').find_map(|kv| kv.strip_prefix("root=")).map(percent_decode);
    match (method, path) {
        ("POST", "/humle-clear") if origin_ok => match root.as_deref().map_or_else(live::clear_current, live::clear_root) {
            Some(()) => respond(&mut stream, "200 OK", "text/plain", b"cleared", false),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"no feed", false),
        },
        ("POST", "/humle-prune") if origin_ok => match root.as_deref().map_or_else(live::prune_current, live::prune_root) {
            Some(names) => respond(&mut stream, "200 OK", "text/plain", names.join(",").as_bytes(), false),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"no feed", false),
        },
        // The plan panel's edits: `?root=&op=add|edit|todo|done|skip|rm&id=&text=&section=`.
        ("POST", "/humle-plan") if origin_ok => {
            let arg = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(k)?.strip_prefix('=')).map(percent_decode);
            let id = arg("id").and_then(|s| s.parse().ok());
            match crate::plan::web(root.as_deref(), &arg("op").unwrap_or_default(), id, &arg("text").unwrap_or_default(), arg("section").as_deref()) {
                Ok(()) => respond(&mut stream, "200 OK", "text/plain", b"ok", false),
                Err(e) => respond(&mut stream, "400 Bad Request", "text/plain", e.to_string().as_bytes(), false),
            }
        }
        // The board's message box: `?root=&text=&to=&re=&kind=`, written as "you".
        ("POST", "/humle-board") if origin_ok => {
            let arg = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(k)?.strip_prefix('=')).map(percent_decode);
            let re = arg("re").and_then(|s| s.parse().ok());
            match crate::board::web(root.as_deref(), &arg("text").unwrap_or_default(), arg("to").as_deref(), re, arg("kind").as_deref()) {
                Ok(()) => respond(&mut stream, "200 OK", "text/plain", b"ok", false),
                Err(e) => respond(&mut stream, "400 Bad Request", "text/plain", e.to_string().as_bytes(), false),
            }
        }
        ("GET" | "HEAD", "/humle-board.json") => match crate::board::json_for(root.as_deref()) {
            Some(body) => respond(&mut stream, "200 OK", "application/json", &body, head),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"no board", head),
        },
        ("GET" | "HEAD", "/humle-projects.json") => match live::projects_json() {
            Some(body) => respond(&mut stream, "200 OK", "application/json", &body, head),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"no projects", head),
        },
        ("GET" | "HEAD", "/humle-live.json") => match root.as_deref().map_or_else(live::live_path, live::feed_for).and_then(|p| std::fs::read(p).ok()) {
            Some(body) => respond(&mut stream, "200 OK", "application/json", &body, head),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"no live feed yet", head),
        },
        ("GET" | "HEAD", "/humle-plan.json") => match crate::plan::json_for(root.as_deref()) {
            Some(body) => respond(&mut stream, "200 OK", "application/json", &body, head),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"no plan", head),
        },
        ("GET" | "HEAD", "/favicon.svg") => respond(&mut stream, "200 OK", "image/svg+xml", FAVICON.as_bytes(), head),
        ("GET" | "HEAD", _) => respond(&mut stream, "200 OK", "text/html; charset=utf-8", LIVE_HTML.as_bytes(), head),
        _ => respond(&mut stream, "405 Method Not Allowed", "text/plain", b"no", false),
    }
}

fn respond(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8], head: bool) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    if !head {
        stream.write_all(body)?;
    }
    stream.flush()
}

/// `%2F` and `+` in a query value.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) {
                    Ok(v) => { out.push(v); i += 3; continue; }
                    Err(_) => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
