//! Client for the dl.brbb.dk publishing API (contract: docs/DISTRIBUTION.md).
//!
//! A copy of `brbb-registry/src/client.rs` plus the few helpers it uses from
//! that crate's `auth` module, kept dependency-light on purpose: this
//! workspace must build without the brbb-registry checkout next to it (the
//! release container only mounts this repo). Keep the two in sync.
//!
//! The private key is never read here. `ssh-keygen` is given the *public*
//! key (`<key>.pub`) and uses the ssh-agent when the key is loaded there,
//! otherwise it loads the private key itself (and may prompt).

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const NAMESPACE: &str = "brbb-registry";
const MESSAGE_VERSION: &str = "brbb-registry-v1";
const AUTH_SCHEME: &str = "Brbb-SshSig";
const CONTENT_SHA256_HEADER: &str = "x-brbb-content-sha256";

/// The exact bytes that are signed for a request.
pub fn signed_message(method: &str, path: &str, timestamp: u64, body_sha256_hex: &str) -> String {
    format!("{MESSAGE_VERSION}\n{method}\n{path}\n{timestamp}\n{body_sha256_hex}")
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub const DEFAULT_DL_URL: &str = "https://dl.brbb.dk";

/// `BRBB_DL_URL` or the default.
pub fn default_dl_url() -> String {
    std::env::var("BRBB_DL_URL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT_DL_URL.into())
}

/// `BRBB_SSH_KEY` or `~/.ssh/id_ed25519`.
pub fn default_key_path() -> PathBuf {
    if let Some(k) = std::env::var_os("BRBB_SSH_KEY").filter(|s| !s.is_empty()) {
        return PathBuf::from(k);
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    Path::new(&home).join(".ssh/id_ed25519")
}

/// The file handed to `ssh-keygen -f`: `<key>.pub` when it exists (so the
/// agent is used), else the path as given.
fn signing_key_arg(key: &Path) -> PathBuf {
    if key.extension().is_some_and(|e| e == "pub") {
        return key.to_path_buf();
    }
    let mut pubkey = key.as_os_str().to_owned();
    pubkey.push(".pub");
    let pubkey = PathBuf::from(pubkey);
    if pubkey.exists() { pubkey } else { key.to_path_buf() }
}

/// Signs `msg` with namespace `brbb-registry`; returns the armored signature.
pub fn sign(key: &Path, msg: &[u8]) -> Result<String> {
    sign_ns(key, msg, NAMESPACE)
}

fn sign_ns(key: &Path, msg: &[u8], namespace: &str) -> Result<String> {
    let keyarg = signing_key_arg(key);
    let mut child = Command::new("ssh-keygen")
        .args(["-q", "-Y", "sign", "-n", namespace, "-f"])
        .arg(&keyarg)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running ssh-keygen (is OpenSSH installed?)")?;
    child.stdin.take().expect("piped stdin").write_all(msg)?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!(
            "ssh-keygen -Y sign -f {} failed: {}\n(load the key into ssh-agent with `ssh-add`, or set BRBB_SSH_KEY)",
            keyarg.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    String::from_utf8(out.stdout).context("ssh-keygen printed a non-UTF-8 signature")
}

/// Headers for a signed request: (timestamp, authorization).
pub fn auth_headers(key: &Path, method: &str, path: &str, body_sha256_hex: &str) -> Result<(String, String)> {
    let ts = unix_now();
    let msg = signed_message(method, path, ts, body_sha256_hex);
    let armored = sign(key, msg.as_bytes())?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(armored.as_bytes());
    Ok((ts.to_string(), format!("{AUTH_SCHEME} {b64}")))
}

/// Streams a file through sha256.
pub fn sha256_file(path: &Path) -> Result<(String, u64)> {
    let mut f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut n = 0u64;
    loop {
        let r = f.read(&mut buf)?;
        if r == 0 {
            break;
        }
        h.update(&buf[..r]);
        n += r as u64;
    }
    Ok((hex(&h.finalize()), n))
}

pub struct Publisher {
    pub base_url: String,
    pub key: PathBuf,
    agent: ureq::Agent,
}

fn http_error(e: ureq::Error, what: &str) -> anyhow::Error {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            anyhow!("{what}: HTTP {code}: {}", body.trim())
        }
        other => anyhow!("{what}: {other}"),
    }
}

impl Publisher {
    pub fn new(base_url: &str, key: &Path) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(300))
            .timeout_write(Duration::from_secs(300))
            .build();
        Publisher { base_url: base_url.trim_end_matches('/').to_string(), key: key.to_path_buf(), agent }
    }

    /// `GET /api/v1/products/<product>`; `None` on 404.
    pub fn product(&self, product: &str) -> Result<Option<serde_json::Value>> {
        let url = format!("{}/api/v1/products/{product}", self.base_url);
        match self.agent.get(&url).call() {
            Ok(r) => Ok(Some(serde_json::from_str(&r.into_string()?).with_context(|| format!("parsing {url}"))?)),
            Err(ureq::Error::Status(404, _)) => Ok(None),
            Err(e) => Err(http_error(e, &format!("GET {url}"))),
        }
    }

    /// The published versions of `product` (empty if the product is unknown).
    pub fn published_versions(&self, product: &str) -> Result<Vec<String>> {
        Ok(self
            .product(product)?
            .and_then(|p| p.get("versions").and_then(|v| v.as_array()).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.get("version").and_then(|s| s.as_str()).map(String::from))
            .collect())
    }

    /// Signed `PUT` of one file into an unpublished version.
    pub fn upload(&self, product: &str, version: &str, file: &Path) -> Result<()> {
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| anyhow!("bad file name {}", file.display()))?;
        let (sha, size) = sha256_file(file)?;
        let path = format!("/api/v1/products/{product}/versions/{version}/files/{name}");
        let (ts, authz) = auth_headers(&self.key, "PUT", &path, &sha)?;
        let body = std::fs::File::open(file)?;
        self.agent
            .put(&format!("{}{path}", self.base_url))
            .set("X-Brbb-Timestamp", &ts)
            .set("Authorization", &authz)
            .set(CONTENT_SHA256_HEADER, &sha)
            .set("Content-Type", "application/octet-stream")
            .set("Content-Length", &size.to_string())
            .send(body)
            .map_err(|e| http_error(e, &format!("uploading {name}")))?;
        Ok(())
    }

    /// Signed `POST .../publish`. Returns the published version JSON.
    pub fn publish(
        &self,
        product: &str,
        version: &str,
        commit: &str,
        description: Option<&str>,
    ) -> Result<serde_json::Value> {
        let mut body = serde_json::json!({ "commit": commit });
        if let Some(d) = description {
            body["description"] = d.into();
        }
        let body = serde_json::to_vec(&body)?;
        let sha = hex(&Sha256::digest(&body));
        let path = format!("/api/v1/products/{product}/versions/{version}/publish");
        let (ts, authz) = auth_headers(&self.key, "POST", &path, &sha)?;
        let resp = self
            .agent
            .post(&format!("{}{path}", self.base_url))
            .set("X-Brbb-Timestamp", &ts)
            .set("Authorization", &authz)
            .set(CONTENT_SHA256_HEADER, &sha)
            .set("Content-Type", "application/json")
            .send_bytes(&body)
            .map_err(|e| http_error(e, &format!("publishing {product} {version}")))?;
        Ok(serde_json::from_str(&resp.into_string()?)?)
    }

    /// Uploads every file, then publishes.
    pub fn push(
        &self,
        product: &str,
        version: &str,
        files: &[PathBuf],
        commit: &str,
        description: Option<&str>,
    ) -> Result<serde_json::Value> {
        if files.is_empty() {
            bail!("nothing to upload");
        }
        for f in files {
            eprintln!("==> uploading {}", f.display());
            self.upload(product, version, f)?;
        }
        eprintln!("==> publishing {product} {version}");
        self.publish(product, version, commit, description)
    }
}
