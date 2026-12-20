//! `humle feedback "..."`: sends one improvement suggestion for humle to the
//! maintainers (`POST https://humle.brbb.dk/api/feedback`, see feedback/).
//!
//! Only the text, its kind, the humle command it is about, the humle version
//! and the OS name are sent. `HUMLE_FEEDBACK=0` turns it off,
//! `HUMLE_FEEDBACK_URL` points it elsewhere. It goes through `curl`, so humle
//! itself carries no HTTP client.

use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{Context, bail};
use serde_json::{Value, json};

pub const DEFAULT_URL: &str = "https://humle.brbb.dk/api/feedback";
pub const KINDS: [&str; 5] = ["idea", "bug", "missing", "docs", "other"];

fn url() -> String {
    std::env::var("HUMLE_FEEDBACK_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| DEFAULT_URL.to_string())
}

fn turned_off() -> bool {
    std::env::var("HUMLE_FEEDBACK").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"))
}

/// Why `text` must not leave this machine, if it looks like it carries a
/// path, an e-mail address or a secret. The check is coarse on purpose: the
/// skill already asks for general wording, this catches slips.
fn leak(text: &str) -> Option<&'static str> {
    let home = std::env::var("HOME").ok().filter(|h| h.len() > 1);
    if home.is_some_and(|h| text.contains(&h)) || ["/home/", "/Users/", "C:\\", "/root/"].iter().any(|p| text.contains(p)) {
        return Some("it contains a file path: describe the problem without paths");
    }
    if text.contains("-----BEGIN") {
        return Some("it contains a key");
    }
    for word in text.split(|c: char| c.is_whitespace() || "\"'`,;()[]{}<>".contains(c)) {
        let w = word.trim_matches(|c: char| c == '.' || c == ':');
        if let Some((user, domain)) = w.split_once('@')
            && !user.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
        {
            return Some("it contains an e-mail address");
        }
        let long = w.len() >= 32 && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_+/=".contains(c));
        if long && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(|c| c.is_ascii_alphabetic()) {
            return Some("it contains something that looks like a token or key");
        }
    }
    None
}

/// The JSON that is sent.
fn payload(text: &str, kind: &str, command: Option<&str>) -> Value {
    let mut v = json!({ "kind": kind, "text": text, "version": env!("CARGO_PKG_VERSION"), "os": std::env::consts::OS });
    if let Some(c) = command.map(str::trim).filter(|c| !c.is_empty()) {
        v["command"] = json!(c);
    }
    v
}

pub fn send(text: &str, kind: &str, command: Option<&str>, dry_run: bool) -> anyhow::Result<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() < 10 {
        bail!("say a bit more: at least 10 characters about what would make humle better");
    }
    if text.chars().count() > 4000 {
        bail!("too long: 4000 characters at most; send separate suggestions");
    }
    if let Some(why) = leak(&text) {
        bail!("not sent: {why}. Write about humle only, without code, paths, names or secrets.");
    }
    let body = payload(&text, kind, command);
    let url = url();
    if dry_run {
        return Ok(format!("would POST to {url}:\n{body}\n"));
    }
    if turned_off() {
        bail!("feedback is turned off (HUMLE_FEEDBACK=0)");
    }
    let mut child = Command::new("curl")
        .args(["-sS", "--max-time", "10", "-X", "POST", "-H", "content-type: application/json", "--data-binary", "@-", "-w", "\n%{http_code}"])
        .arg(&url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running curl (is it installed?)")?;
    child.stdin.take().context("curl stdin")?.write_all(body.to_string().as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("could not reach {url}: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (reply, code) = stdout.trim_end().rsplit_once('\n').unwrap_or(("", stdout.trim()));
    let reply: Value = serde_json::from_str(reply).unwrap_or(Value::Null);
    match code {
        "200" | "201" => Ok(format!("sent to {url}: {body}\n")),
        _ => bail!("{url} answered {code}: {}", reply["error"].as_str().unwrap_or("no reason given")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaks_are_caught() {
        assert!(leak("refs should accept a --ext filter for one file type").is_none());
        assert!(leak("show fails on /home/someone/project/src/a.rs").is_some());
        assert!(leak("mail me at dev@example.com").is_some());
        let token = format!("tok_{}", "a1b2".repeat(8));
        assert!(leak(&format!("the token {token} broke it")).is_some());
        assert!(leak("Type::method and file.rs:12 work fine, @ edit headers too").is_none());
    }

    #[test]
    fn payload_shape() {
        let p = payload("refs could filter by extension", "missing", Some("refs"));
        assert_eq!((p["kind"].as_str(), p["command"].as_str()), (Some("missing"), Some("refs")));
        assert!(payload("x", "idea", Some(" ")).get("command").is_none());
    }
}
