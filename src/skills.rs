//! `humle skills [list|sync|hash]`: per-language best-practice skills for
//! Claude Code, from a registry compiled into humle (src/skills.json) plus the
//! project's own `.humle/skills.json` (same format; its entries win by name).
//!
//! Every entry pins a repository, a full commit sha, a directory in it and the
//! sha256 of that directory's files (see [`tree_hash`]). `sync` fetches the
//! pinned commit with git, checks the hash BEFORE copying anything into
//! `.claude/skills/<name>/`, and leaves a `.humle-skill.json` marker so humle
//! only ever updates or removes skills it installed itself.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use serde_json::{Value, json};

use crate::lang::Lang;

const BUILTIN: &str = include_str!("skills.json");
/// The marker humle writes into every skill directory it installs.
pub const MARKER: &str = ".humle-skill.json";
const USER_REGISTRY: &str = ".humle/skills.json";

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub languages: Vec<String>,
    pub description: String,
    pub repo: String,
    pub commit: String,
    pub path: String,
    pub sha256: String,
    pub license: String,
    /// "built-in" or the user registry's path.
    pub origin: String,
}

/// Parses a registry: `{"skills": [{name, languages, repo, commit, path, sha256, license}, ...]}`.
/// Entries that could install something unexpected are refused.
pub fn parse(text: &str, origin: &str) -> anyhow::Result<Vec<Entry>> {
    let v: Value = serde_json::from_str(text).with_context(|| format!("{origin}: not JSON"))?;
    let list = v["skills"].as_array().with_context(|| format!("{origin}: no \"skills\" array"))?;
    let mut out = Vec::new();
    for (i, s) in list.iter().enumerate() {
        let field = |k: &str| -> anyhow::Result<String> {
            s[k].as_str().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).with_context(|| format!("{origin}: skill #{} has no \"{k}\"", i + 1))
        };
        let e = Entry {
            name: field("name")?,
            languages: s["languages"]
                .as_array()
                .with_context(|| format!("{origin}: skill #{} has no \"languages\"", i + 1))?
                .iter()
                .filter_map(|l| l.as_str().map(|l| l.trim().to_ascii_lowercase()))
                .collect(),
            description: s["description"].as_str().unwrap_or_default().to_string(),
            repo: field("repo")?,
            commit: field("commit")?.to_ascii_lowercase(),
            path: field("path")?.trim_matches('/').to_string(),
            sha256: field("sha256")?.to_ascii_lowercase(),
            license: field("license")?,
            origin: origin.to_string(),
        };
        validate(&e).with_context(|| format!("{origin}: skill \"{}\"", e.name))?;
        out.push(e);
    }
    Ok(out)
}

fn validate(e: &Entry) -> anyhow::Result<()> {
    if !e.name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') || e.name.starts_with('-') {
        bail!("name must be lowercase letters, digits and dashes");
    }
    if !e.repo.starts_with("https://") || e.repo.chars().any(char::is_whitespace) {
        bail!("repo must be an https URL");
    }
    let hex = |s: &str, n: usize| s.len() == n && s.chars().all(|c| c.is_ascii_hexdigit());
    if !hex(&e.commit, 40) {
        bail!("commit must be a full 40-character sha");
    }
    if !hex(&e.sha256, 64) {
        bail!("sha256 must be 64 hex characters (`humle skills hash <dir>`)");
    }
    if e.path.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.starts_with('-')) {
        bail!("path must be a plain relative directory");
    }
    if e.languages.is_empty() {
        bail!("languages is empty");
    }
    Ok(())
}

/// The built-in registry merged with `<root>/.humle/skills.json` (by name: the
/// project's entry replaces the built-in one).
pub fn registry(root: &Path) -> anyhow::Result<Vec<Entry>> {
    let mut by_name: BTreeMap<String, Entry> = parse(BUILTIN, "built-in")?.into_iter().map(|e| (e.name.clone(), e)).collect();
    let user = root.join(USER_REGISTRY);
    if let Ok(text) = std::fs::read_to_string(&user) {
        for e in parse(&text, USER_REGISTRY)? {
            by_name.insert(e.name.clone(), e);
        }
    }
    Ok(by_name.into_values().collect())
}

/// Language ids of the project: rust, typescript, javascript, python, c, cpp,
/// csharp, java, go, php, ruby, zig, and react when a package.json at the root
/// (or one level down) depends on react.
pub fn languages(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    // test fixtures and vendored code say nothing about the project's languages
    const NOT_THE_PROJECT: [&str; 8] = ["tests", "test", "testdata", "fixtures", "examples", "vendor", "third_party", "node_modules"];
    for f in crate::walk::source_files(root) {
        let rel = f.strip_prefix(root).unwrap_or(&f);
        if rel.components().any(|c| c.as_os_str().to_str().is_some_and(|c| NOT_THE_PROJECT.contains(&c))) {
            continue;
        }
        let id = match Lang::from_path(&f) {
            Some(Lang::Rust) => "rust",
            Some(Lang::Ts) => "typescript",
            Some(Lang::Tsx) if f.extension().is_some_and(|e| e == "tsx") => "typescript",
            Some(Lang::Tsx) => "javascript",
            Some(Lang::Python) => "python",
            Some(Lang::C) => "c",
            Some(Lang::Cpp) => "cpp",
            Some(Lang::CSharp) => "csharp",
            Some(Lang::Java) => "java",
            Some(Lang::Go) => "go",
            Some(Lang::Php) => "php",
            Some(Lang::Ruby) => "ruby",
            Some(Lang::Zig) => "zig",
            None => continue,
        };
        out.insert(id.to_string());
    }
    let mut manifests = vec![root.join("package.json")];
    if let Ok(rd) = std::fs::read_dir(root) {
        manifests.extend(rd.flatten().map(|d| d.path().join("package.json")).filter(|p| !p.starts_with(root.join("node_modules"))));
    }
    if manifests.iter().any(|m| uses_react(m)) {
        out.insert("react".to_string());
    }
    out
}

fn uses_react(package_json: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(package_json) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return false };
    ["dependencies", "devDependencies", "peerDependencies"].iter().any(|k| v[k].get("react").is_some() || v[k].get("next").is_some())
}

/// Registry entries for these languages.
pub fn matching<'a>(entries: &'a [Entry], langs: &BTreeSet<String>) -> Vec<&'a Entry> {
    entries.iter().filter(|e| e.languages.iter().any(|l| langs.contains(l))).collect()
}

/* ------------------------------ hashing ------------------------------ */

/// SHA-256 (FIPS 180-4), small and dependency-free.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
        0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
        0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
        0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
        0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
        0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The files of a skill directory, relative with `/`, sorted bytewise. A
/// symlink or anything but plain files and directories is refused (it could
/// point outside the skill). `skip` leaves out humle's marker.
fn files(dir: &Path) -> anyhow::Result<Vec<String>> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) -> anyhow::Result<()> {
        for e in std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
            let e = e?;
            let t = e.file_type()?;
            let p = e.path();
            if t.is_dir() {
                walk(base, &p, out)?;
            } else if t.is_file() {
                let rel = p.strip_prefix(base)?.to_str().context("non-UTF-8 file name")?.replace('\\', "/");
                if rel != MARKER {
                    out.push(rel);
                }
            } else {
                bail!("{} is not a plain file (symlinks are refused)", p.display());
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

/// The hash a registry entry pins: sha256 over the lines
/// `<sha256 of file>  <relative path>\n` of every file, sorted by path; the
/// same as `find . -type f | sed 's|^\./||' | LC_ALL=C sort | xargs sha256sum | sha256sum`
/// run inside the directory.
pub fn tree_hash(dir: &Path) -> anyhow::Result<String> {
    let mut manifest = String::new();
    for rel in files(dir)? {
        let data = std::fs::read(dir.join(&rel)).with_context(|| format!("cannot read {rel}"))?;
        let _ = writeln!(manifest, "{}  {rel}", hex(&sha256(&data)));
    }
    Ok(hex(&sha256(manifest.as_bytes())))
}

/* ------------------------------ fetching ------------------------------ */

/// Gets the pinned commit of an entry's repository into `work` and returns the
/// skill's directory in it. Tests use a fake.
pub trait Fetch {
    fn fetch(&self, e: &Entry, work: &Path) -> anyhow::Result<PathBuf>;
}

/// `git fetch --depth 1` of exactly the pinned sha, sparse (only the skill's
/// directory), no hooks, no submodules, no line-ending conversion.
pub struct GitFetch;

impl Fetch for GitFetch {
    fn fetch(&self, e: &Entry, work: &Path) -> anyhow::Result<PathBuf> {
        std::fs::create_dir_all(work)?;
        let git = |args: &[&str]| -> anyhow::Result<()> {
            let out = Command::new("git")
                .arg("-C")
                .arg(work)
                .args(["-c", "core.autocrlf=false", "-c", "core.hooksPath=/dev/null", "-c", "advice.detachedHead=false"])
                .args(args)
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .context("cannot run git")?;
            if !out.status.success() {
                bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
            }
            Ok(())
        };
        git(&["init", "-q"])?;
        git(&["remote", "add", "origin", &e.repo])?;
        git(&["sparse-checkout", "set", "--no-cone", &format!("/{}/", e.path)])?;
        git(&["fetch", "-q", "--depth", "1", "--filter=blob:none", "origin", &e.commit])?;
        git(&["checkout", "-q", "FETCH_HEAD"])?;
        let dir = work.join(&e.path);
        if !dir.is_dir() {
            bail!("{} has no directory {} at {}", e.repo, e.path, &e.commit[..12]);
        }
        Ok(dir)
    }
}

/* ------------------------------ install ------------------------------ */

#[derive(Debug, PartialEq)]
pub enum Status {
    Missing,
    /// Installed by humle at this commit and hash.
    Current,
    /// Installed by humle, from another commit or hash.
    Outdated(String),
    /// A skill of that name that humle did not install: never touched.
    Foreign,
}

fn marker(dir: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join(MARKER)).ok()?).ok()
}

pub fn status(skills_dir: &Path, e: &Entry) -> Status {
    let dir = skills_dir.join(&e.name);
    if !dir.exists() {
        return Status::Missing;
    }
    match marker(&dir) {
        None => Status::Foreign,
        Some(m) if m["commit"].as_str() == Some(&e.commit) && m["sha256"].as_str() == Some(&e.sha256) && m["source"].as_str() == Some(&e.repo) => {
            Status::Current
        }
        Some(m) => Status::Outdated(m["commit"].as_str().unwrap_or("?").chars().take(12).collect()),
    }
}

/// Skills humle installed (they carry the marker) that no wanted entry names.
fn orphans(skills_dir: &Path, wanted: &[&Entry]) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(skills_dir) else { return Vec::new() };
    let mut out: Vec<String> = rd
        .flatten()
        .filter(|d| d.path().join(MARKER).is_file())
        .filter_map(|d| d.file_name().into_string().ok())
        .filter(|n| !wanted.iter().any(|e| &e.name == n))
        .collect();
    out.sort();
    out
}

/// Fetches, verifies and installs one entry. Nothing is written into
/// `skills_dir` unless the fetched files match the pinned hash.
pub fn install(e: &Entry, skills_dir: &Path, fetch: &dyn Fetch) -> anyhow::Result<()> {
    let work = std::env::temp_dir().join(format!("humle-skill-{}-{}", e.name, std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let result = (|| {
        let src = fetch.fetch(e, &work)?;
        let got = tree_hash(&src)?;
        if got != e.sha256 {
            bail!("sha256 mismatch for {}: the registry pins {}, {}@{} has {}; not installed", e.name, e.sha256, e.repo, &e.commit[..12], got);
        }
        let dest = skills_dir.join(&e.name);
        if dest.exists() && marker(&dest).is_none() {
            bail!("{} exists and humle did not install it: left alone", dest.display());
        }
        let staging = skills_dir.join(format!(".{}.humle-tmp", e.name));
        let _ = std::fs::remove_dir_all(&staging);
        for rel in files(&src)? {
            let to = staging.join(&rel);
            std::fs::create_dir_all(to.parent().unwrap_or(&staging))?;
            std::fs::copy(src.join(&rel), &to).with_context(|| format!("cannot copy {rel}"))?;
        }
        let m = json!({ "installed_by": "humle", "name": e.name, "source": e.repo, "path": e.path, "commit": e.commit, "sha256": e.sha256, "license": e.license });
        std::fs::write(staging.join(MARKER), serde_json::to_string_pretty(&m)? + "\n")?;
        if dest.exists() {
            std::fs::remove_dir_all(&dest).with_context(|| format!("cannot replace {}", dest.display()))?;
        }
        std::fs::rename(&staging, &dest).with_context(|| format!("cannot write {}", dest.display()))?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Removes a skill only when humle installed it.
fn remove(skills_dir: &Path, name: &str) -> anyhow::Result<()> {
    let dir = skills_dir.join(name);
    if marker(&dir).is_none() {
        bail!("{} was not installed by humle: left alone", dir.display());
    }
    std::fs::remove_dir_all(&dir).with_context(|| format!("cannot remove {}", dir.display()))
}

/* ------------------------------ commands ------------------------------ */

pub enum Cmd {
    List,
    Sync { yes: bool },
    Hash { dir: PathBuf },
}

fn root() -> anyhow::Result<PathBuf> {
    Ok(match crate::live::project_root() {
        Some(r) => r,
        None => std::env::current_dir()?,
    })
}

pub fn run(cmd: Cmd) -> anyhow::Result<String> {
    match cmd {
        Cmd::Hash { dir } => Ok(format!("{}  {}\n", tree_hash(&dir)?, dir.display())),
        Cmd::List => {
            let root = root()?;
            list(&root, &registry(&root)?, &languages(&root))
        }
        Cmd::Sync { yes } => {
            let root = root()?;
            let confirm = |plan: &str| -> anyhow::Result<bool> {
                if yes {
                    return Ok(true);
                }
                if !std::io::stdin().is_terminal() {
                    bail!("{plan}not a terminal: run `humle skills sync --yes` to go ahead");
                }
                eprint!("{plan}Download and install? [y/N] ");
                let _ = std::io::stderr().flush();
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
            };
            sync(&root, &registry(&root)?, &languages(&root), &GitFetch, confirm)
        }
    }
}

fn langs_line(langs: &BTreeSet<String>) -> String {
    if langs.is_empty() { "none detected".into() } else { langs.iter().cloned().collect::<Vec<_>>().join(", ") }
}

pub fn list(root: &Path, entries: &[Entry], langs: &BTreeSet<String>) -> anyhow::Result<String> {
    let skills_dir = root.join(".claude/skills");
    let mut out = format!("languages: {}\n", langs_line(langs));
    let wanted = matching(entries, langs);
    if wanted.is_empty() {
        out += "no registry skills for these languages\n";
    }
    for e in &wanted {
        let st = match status(&skills_dir, e) {
            Status::Missing => "not installed".to_string(),
            Status::Current => "installed".to_string(),
            Status::Outdated(c) => format!("installed from {c}: sync updates it"),
            Status::Foreign => "a skill of this name exists that humle did not install: left alone".to_string(),
        };
        let _ = writeln!(out, "{} [{}] {} — {}, {}@{}: {st}", e.name, e.languages.join(","), e.description, e.license, e.repo, &e.commit[..12]);
    }
    for o in orphans(&skills_dir, &wanted) {
        let _ = writeln!(out, "{o}: installed by humle, no longer in the registry for this project: sync removes it");
    }
    let others: Vec<&str> = entries.iter().filter(|e| !wanted.iter().any(|w| w.name == e.name)).map(|e| e.name.as_str()).collect();
    if !others.is_empty() {
        let _ = writeln!(out, "(other registry skills: {})", others.join(", "));
    }
    if wanted.iter().any(|e| status(&skills_dir, e) != Status::Current && status(&skills_dir, e) != Status::Foreign) {
        out += "`humle skills sync` installs them (asks first)\n";
    }
    Ok(out)
}

pub fn sync(
    root: &Path,
    entries: &[Entry],
    langs: &BTreeSet<String>,
    fetch: &dyn Fetch,
    confirm: impl FnOnce(&str) -> anyhow::Result<bool>,
) -> anyhow::Result<String> {
    let skills_dir = root.join(".claude/skills");
    let wanted = matching(entries, langs);
    let mut todo: Vec<&Entry> = Vec::new();
    let mut plan = String::new();
    let mut out = String::new();
    for e in &wanted {
        match status(&skills_dir, e) {
            Status::Missing => {
                let _ = writeln!(plan, "install {} from {}@{} ({}, path {})", e.name, e.repo, &e.commit[..12], e.license, e.path);
                todo.push(e);
            }
            Status::Outdated(c) => {
                let _ = writeln!(plan, "update {} from {c} to {}@{} ({})", e.name, e.repo, &e.commit[..12], e.license);
                todo.push(e);
            }
            Status::Current => {
                let _ = writeln!(out, "{}: up to date", e.name);
            }
            Status::Foreign => {
                let _ = writeln!(out, "{}: .claude/skills/{} was not installed by humle: left alone", e.name, e.name);
            }
        }
    }
    let gone = orphans(&skills_dir, &wanted);
    for g in &gone {
        let _ = writeln!(plan, "remove {g} (installed by humle, no longer in the registry for this project)");
    }
    if todo.is_empty() && gone.is_empty() {
        let _ = writeln!(out, "nothing to do (languages: {})", langs_line(langs));
        return Ok(out);
    }
    // what stays as it is comes first, so a refusal still shows it
    if !confirm(&format!("{out}{plan}"))? {
        return Ok(format!("{out}nothing changed\n"));
    }
    std::fs::create_dir_all(&skills_dir).with_context(|| format!("cannot create {}", skills_dir.display()))?;
    let mut failed = Vec::new();
    for e in todo {
        match install(e, &skills_dir, fetch) {
            Ok(()) => {
                let _ = writeln!(out, "{}: installed {}@{} into .claude/skills/{}", e.name, e.repo, &e.commit[..12], e.name);
            }
            Err(err) => failed.push(format!("{}: {err:#}", e.name)),
        }
    }
    for g in gone {
        match remove(&skills_dir, &g) {
            Ok(()) => {
                let _ = writeln!(out, "{g}: removed");
            }
            Err(err) => failed.push(format!("{g}: {err:#}")),
        }
    }
    if !failed.is_empty() {
        bail!("{out}{}", failed.join("\n"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("humle-skills-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Writes fixed files instead of fetching.
    struct Fake(Vec<(&'static str, &'static str)>);

    impl Fetch for Fake {
        fn fetch(&self, e: &Entry, work: &Path) -> anyhow::Result<PathBuf> {
            let dir = work.join(&e.path);
            for (rel, text) in &self.0 {
                let p = dir.join(rel);
                std::fs::create_dir_all(p.parent().unwrap())?;
                std::fs::write(p, text)?;
            }
            Ok(dir)
        }
    }

    const FILES: [(&str, &str); 2] = [("SKILL.md", "---\nname: demo\n---\nUse iterators.\n"), ("rules/a.md", "Rule A\n")];

    fn entry(sha: &str) -> Entry {
        let text = format!(
            r#"{{"skills": [{{"name": "demo", "languages": ["Rust"], "repo": "https://example.com/r", "commit": "{}", "path": "skills/demo", "sha256": "{sha}", "license": "MIT"}}]}}"#,
            "a".repeat(40)
        );
        parse(&text, "test").unwrap().remove(0)
    }

    fn fixture_hash() -> String {
        let d = tmp("fixture");
        let src = Fake(FILES.to_vec()).fetch(&entry(&"0".repeat(64)), &d).unwrap();
        let h = tree_hash(&src).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
        h
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            hex(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn builtin_registry_parses() {
        let entries = parse(BUILTIN, "built-in").unwrap();
        assert!(!entries.is_empty());
        assert!(entries.iter().all(|e| e.repo.starts_with("https://github.com/")));
    }

    #[test]
    fn bad_entries_are_refused() {
        let bad = |field: &str, value: &str| {
            let mut v: Value = serde_json::from_str(
                r#"{"skills": [{"name": "ok", "languages": ["go"], "repo": "https://x.y/z", "commit": "", "path": "a/b", "sha256": "", "license": "MIT"}]}"#,
            )
            .unwrap();
            v["skills"][0]["commit"] = json!("b".repeat(40));
            v["skills"][0]["sha256"] = json!("c".repeat(64));
            v["skills"][0][field] = json!(value);
            parse(&v.to_string(), "t")
        };
        assert!(bad("license", "MIT").is_ok());
        assert!(bad("name", "../evil").is_err());
        assert!(bad("path", "a/../../etc").is_err());
        assert!(bad("repo", "http://insecure/x").is_err());
        assert!(bad("commit", "main").is_err());
        assert!(bad("sha256", "abc").is_err());
    }

    #[test]
    fn languages_select_entries() {
        let entries = vec![entry(&"0".repeat(64))];
        assert_eq!(entries[0].languages, vec!["rust"]);
        let rust: BTreeSet<String> = ["rust".to_string()].into();
        let go: BTreeSet<String> = ["go".to_string()].into();
        assert_eq!(matching(&entries, &rust).len(), 1);
        assert!(matching(&entries, &go).is_empty());
    }

    #[test]
    fn user_registry_overrides_builtin() {
        let d = tmp("user");
        std::fs::create_dir_all(d.join(".humle")).unwrap();
        let e = entry(&"d".repeat(64));
        let text = json!({"skills": [{"name": "rust", "languages": ["rust"], "repo": e.repo, "commit": e.commit, "path": "x", "sha256": e.sha256, "license": "Apache-2.0"}]});
        std::fs::write(d.join(USER_REGISTRY), text.to_string()).unwrap();
        let reg = registry(&d).unwrap();
        let rust = reg.iter().find(|e| e.name == "rust").unwrap();
        assert_eq!(rust.license, "Apache-2.0");
        assert_eq!(rust.origin, USER_REGISTRY);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sha_mismatch_refuses_to_install() {
        let d = tmp("mismatch");
        let langs: BTreeSet<String> = ["rust".to_string()].into();
        let wrong = entry(&"0".repeat(64));
        let err = sync(&d, &[wrong], &langs, &Fake(FILES.to_vec()), |_| Ok(true)).unwrap_err().to_string();
        assert!(err.contains("sha256 mismatch"), "{err}");
        assert!(!d.join(".claude/skills/demo").exists(), "nothing copied");
        assert_eq!(std::fs::read_dir(d.join(".claude/skills")).unwrap().count(), 0, "no staging left");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sync_installs_updates_and_leaves_foreign_skills_alone() {
        let d = tmp("sync");
        let langs: BTreeSet<String> = ["rust".to_string()].into();
        let good = entry(&fixture_hash());
        let fake = Fake(FILES.to_vec());
        // declined: nothing happens
        assert!(sync(&d, std::slice::from_ref(&good), &langs, &fake, |_| Ok(false)).unwrap().contains("nothing changed"));
        let out = sync(&d, std::slice::from_ref(&good), &langs, &fake, |plan| {
            assert!(plan.contains("install demo from https://example.com/r@aaaaaaaaaaaa (MIT"));
            Ok(true)
        })
        .unwrap();
        assert!(out.contains("demo: installed"), "{out}");
        let dir = d.join(".claude/skills/demo");
        assert_eq!(std::fs::read_to_string(dir.join("rules/a.md")).unwrap(), "Rule A\n");
        assert_eq!(marker(&dir).unwrap()["commit"], json!("a".repeat(40)));
        assert_eq!(tree_hash(&dir).unwrap(), good.sha256, "the marker is not part of the hash");
        assert!(sync(&d, std::slice::from_ref(&good), &langs, &fake, |_| panic!("no question")).unwrap().contains("up to date"));
        // a skill humle did not install is never replaced or removed
        let mine = d.join(".claude/skills/mine");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("SKILL.md"), "mine").unwrap();
        let mut other = good.clone();
        other.name = "mine".into();
        let out = sync(&d, &[other], &langs, &fake, |plan| {
            assert!(plan.contains("remove demo"), "{plan}");
            Ok(true)
        })
        .unwrap();
        assert!(out.contains("not installed by humle: left alone") && out.contains("demo: removed"), "{out}");
        assert_eq!(std::fs::read_to_string(mine.join("SKILL.md")).unwrap(), "mine");
        assert!(!dir.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
