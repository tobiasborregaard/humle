//! Release tasks.
//!
//! ```text
//! cargo xtask dist    [--os linux,darwin] [--arch x86_64,aarch64] [--allow-dirty]
//! cargo xtask publish [--os ...] [--arch ...] [--dry-run] [--allow-dirty] [--dl-url URL]
//! cargo xtask notices
//! ```
//!
//! `dist` builds the binary for every os x arch and packs
//! `target/dist/<version>/<product>_<version>_<os>_<arch>.tar.gz` + `.sha256`:
//!
//! - linux x86_64: static musl, `cargo build` in `rust:1-alpine` (docker or podman).
//! - linux aarch64: static musl, cross-compiled with `cargo zigbuild` (no qemu needed).
//! - darwin x86_64/aarch64: `cargo zigbuild` with the macOS SDK of the
//!   `ghcr.io/rust-cross/cargo-zigbuild` image (zig compiles tree-sitter's C code).
//!
//! Windows has no native build: the static linux binary runs in WSL.
//!
//! `publish` does the same, then uploads and publishes them on dl.brbb.dk with
//! requests signed by your SSH key (contract: lily/docs/DISTRIBUTION.md).
//!
//! Environment: `BRBB_DL_URL` (default https://dl.brbb.dk), `BRBB_SSH_KEY`
//! (default ~/.ssh/id_ed25519), `XTASK_RUST_IMAGE` (default rust:1-alpine),
//! `XTASK_ZIG_IMAGE` (default ghcr.io/rust-cross/cargo-zigbuild),
//! `XTASK_CONTAINER_RUNTIME` (docker|podman).

mod brbb;

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The product name: the dl.brbb.dk product, the tarball prefix and the
/// binary's name inside the tarball (and so the installed command).
const PRODUCT: &str = "humle";
/// The cargo package and the binary it builds (`target/.../release/<CRATE>`).
/// Set it to PRODUCT once src/ and Cargo.toml are renamed.
const CRATE: &str = "humle";
const OSES: &[&str] = &["linux", "darwin"];
const ARCHES: &[&str] = &["x86_64", "aarch64"];
/// Shipped next to the binary in every tarball (when present).
const EXTRAS: &[&str] = &["README.md", "LICENSE", "skill/SKILL.md"];
const NOTICES: &str = "THIRD-PARTY-LICENSES.txt";

const USAGE: &str = "\
usage: cargo xtask <command> [options]

commands:
  dist      build, check and pack the release tarballs into target/dist/<version>/
  publish   dist + upload and publish them on dl.brbb.dk (signed with your SSH key)
  notices   print THIRD-PARTY-LICENSES.txt (the licenses of every crate in the binary)

options:
  --os LIST        comma-separated: linux,darwin (default: both)
  --arch LIST      comma-separated: x86_64,aarch64 (default: both)
  --allow-dirty    allow a git tree with uncommitted changes (publish refuses otherwise)
  --dry-run        publish: do everything except the upload, never refuse
  --dl-url URL     registry URL (default: $BRBB_DL_URL or https://dl.brbb.dk)

env: BRBB_SSH_KEY (default ~/.ssh/id_ed25519), XTASK_RUST_IMAGE (default rust:1-alpine),
     XTASK_ZIG_IMAGE (default ghcr.io/rust-cross/cargo-zigbuild),
     XTASK_CONTAINER_RUNTIME (docker|podman)";

struct Opts {
    oses: Vec<String>,
    arches: Vec<String>,
    allow_dirty: bool,
    dry_run: bool,
    dl_url: String,
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn list(v: &str, allowed: &[&str], what: &str) -> Result<Vec<String>> {
    let items: Vec<String> = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    for i in &items {
        if !allowed.contains(&i.as_str()) {
            bail!("unsupported {what} {i:?} (supported: {})", allowed.join(", "));
        }
    }
    if items.is_empty() {
        bail!("--{what} needs at least one value");
    }
    Ok(items)
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let mut o = Opts {
        oses: OSES.iter().map(|s| s.to_string()).collect(),
        arches: ARCHES.iter().map(|s| s.to_string()).collect(),
        allow_dirty: false,
        dry_run: false,
        dl_url: brbb::default_dl_url(),
    };
    while let Some(a) = args.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (a.clone(), None),
        };
        let mut value = |name: &str| -> Result<String> {
            inline.clone().or_else(|| args.next()).with_context(|| format!("{name} needs a value"))
        };
        match flag.as_str() {
            "--os" => o.oses = list(&value("--os")?, OSES, "os")?,
            "--arch" => o.arches = list(&value("--arch")?, ARCHES, "arch")?,
            "--allow-dirty" => o.allow_dirty = true,
            "--dry-run" => o.dry_run = true,
            "--dl-url" => o.dl_url = value("--dl-url")?,
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => bail!("unknown option {other:?}\n\n{USAGE}"),
        }
    }
    match cmd.as_str() {
        "dist" => dist(&o).map(|_| ()),
        "publish" => publish(&o),
        "notices" => {
            print!("{}", third_party_notices(&root(), &Target { os: "linux".into(), arch: "x86_64".into() })?);
            Ok(())
        }
        "" | "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => bail!("unknown command {other:?}\n\n{USAGE}"),
    }
}

#[derive(Clone)]
struct Target {
    os: String,
    arch: String,
}

impl Target {
    fn triple(&self) -> String {
        match self.os.as_str() {
            "darwin" => format!("{}-apple-darwin", self.arch),
            _ => format!("{}-unknown-linux-musl", self.arch),
        }
    }
    fn name(&self) -> String {
        format!("{}_{}", self.os, self.arch)
    }
    /// Built natively in rust:1-alpine (and runnable here for the version check).
    fn native(&self) -> bool {
        self.os == "linux" && self.arch == std::env::consts::ARCH && std::env::consts::OS == "linux"
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// `version` from the `[package]` table of the root Cargo.toml.
fn package_version(root: &Path) -> Result<String> {
    let text = std::fs::read_to_string(root.join("Cargo.toml"))?;
    let mut in_package = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_package = t == "[package]";
        } else if in_package
            && let Some(rest) = t.strip_prefix("version")
            && let Some(v) = rest.trim_start().strip_prefix('=')
        {
            return Ok(v.trim().trim_matches('"').to_string());
        }
    }
    bail!("no version in [package] of Cargo.toml")
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").current_dir(root).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Short commit, `-dirty` if `git status` shows anything.
struct GitInfo {
    commit: String,
    dirty: bool,
}

fn git_info(root: &Path) -> GitInfo {
    let commit = git(root, &["rev-parse", "--short=7", "HEAD"]).filter(|s| !s.is_empty());
    let dirty = git(root, &["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
    match commit {
        Some(c) => GitInfo { commit: if dirty { format!("{c}-dirty") } else { c }, dirty },
        None => GitInfo { commit: "unknown".into(), dirty },
    }
}

fn container_runtime() -> Result<String> {
    if let Ok(r) = std::env::var("XTASK_CONTAINER_RUNTIME")
        && !r.is_empty()
    {
        return Ok(r);
    }
    for r in ["docker", "podman"] {
        if Command::new(r).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) {
            return Ok(r.into());
        }
    }
    bail!("neither docker nor podman found (set XTASK_CONTAINER_RUNTIME)")
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| default.into())
}

fn uid_gid() -> (u32, u32) {
    let id = |flag: &str| {
        Command::new("id").arg(flag).output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
    };
    (id("-u").unwrap_or(1000), id("-g").unwrap_or(1000))
}

/// Builds the binary for `t` in a container; returns its path.
fn build(root: &Path, rt: &str, t: &Target) -> Result<PathBuf> {
    let (uid, gid) = uid_gid();
    let triple = t.triple();
    let (image, tdir, script, out) = if t.native() {
        let tdir = format!("target/musl-{}", t.arch);
        let script = format!(
            "set -u; apk add --no-cache musl-dev >/dev/null || exit 1; \
             cargo build --release --locked --package {CRATE}; st=$?; \
             chown -R {uid}:{gid} /src/{tdir}; exit $st"
        );
        let out = root.join(&tdir).join("release").join(CRATE);
        (env_or("XTASK_RUST_IMAGE", "rust:1-alpine"), tdir, script, out)
    } else {
        let tdir = "target/zig".to_string();
        let script = format!(
            "set -u; cargo zigbuild --release --locked --package {CRATE} --target {triple}; st=$?; \
             chown -R {uid}:{gid} /src/{tdir}; exit $st"
        );
        let out = root.join(&tdir).join(&triple).join("release").join(CRATE);
        (env_or("XTASK_ZIG_IMAGE", "ghcr.io/rust-cross/cargo-zigbuild"), tdir, script, out)
    };
    eprintln!("==> building {PRODUCT} for {} ({triple}, {image})", t.name());
    let status = Command::new(rt)
        .args(["run", "--rm", "--security-opt", "label=disable"])
        .arg("-v")
        .arg(format!("{}:/src", root.display()))
        .args(["-w", "/src", "-v"])
        .arg(format!("{PRODUCT}-cargo-registry:/usr/local/cargo/registry"))
        .args(["-e", &format!("CARGO_TARGET_DIR=/src/{tdir}")])
        .args(["-e", "CARGO_PROFILE_RELEASE_STRIP=symbols"])
        .arg(&image)
        .args(["sh", "-c", &script])
        .status()
        .with_context(|| format!("running {rt}"))?;
    if !status.success() {
        bail!("container build for {} failed ({status})", t.name());
    }
    Ok(out)
}

/// Checks the binary format: a static ELF for linux (no program interpreter;
/// Rust's musl target produces static-pie, which has none either), a 64-bit
/// Mach-O for darwin; and the right CPU in both.
fn check_binary(bin: &Path, t: &Target) -> Result<()> {
    let data = std::fs::read(bin).with_context(|| format!("reading {}", bin.display()))?;
    let u16_at = |o: usize| u16::from_le_bytes([data[o], data[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    if t.os == "darwin" {
        if data.len() < 32 || u32_at(0) != 0xfeed_facf {
            bail!("{} is not a 64-bit Mach-O file", bin.display());
        }
        let want = if t.arch == "aarch64" { 0x0100_000c } else { 0x0100_0007 };
        if u32_at(4) != want {
            bail!("{} has Mach-O cputype {:#x}, expected {want:#x} for {}", bin.display(), u32_at(4), t.arch);
        }
        return Ok(());
    }
    if data.len() < 64 || &data[..4] != b"\x7fELF" || data[4] != 2 || data[5] != 1 {
        bail!("{} is not a 64-bit little-endian ELF file", bin.display());
    }
    let machine = u16_at(0x12);
    let want = if t.arch == "aarch64" { 183 } else { 62 };
    if machine != want {
        bail!("{} has ELF machine {machine}, expected {want} for {}", bin.display(), t.arch);
    }
    let phoff = u64::from_le_bytes(data[0x20..0x28].try_into().unwrap()) as usize;
    let (phentsize, phnum) = (u16_at(0x36) as usize, u16_at(0x38) as usize);
    for i in 0..phnum {
        let o = phoff + i * phentsize;
        if o + 4 > data.len() {
            bail!("truncated ELF");
        }
        if u32_at(o) == 3 {
            bail!("{} is dynamically linked (has an ELF interpreter)", bin.display());
        }
    }
    Ok(())
}

/// Runs `<product> --version` where it can: natively, or for linux aarch64 in
/// the container when qemu is registered with binfmt_misc. Darwin binaries
/// can't run here; their format check has to do.
fn check_version(rt: &str, bin: &Path, t: &Target, expected: &str) -> Result<()> {
    let out = if t.native() {
        Command::new(bin).arg("--version").output()?
    } else if t.os == "linux" && Path::new("/proc/sys/fs/binfmt_misc/qemu-aarch64").exists() {
        let dir = bin.parent().unwrap();
        Command::new(rt)
            .args(["run", "--rm", "--platform", "linux/arm64", "--security-opt", "label=disable", "-v"])
            .arg(format!("{}:/x:ro", dir.display()))
            .args(["alpine:3", &format!("/x/{CRATE}"), "--version"])
            .output()?
    } else {
        eprintln!("    (can't run {} binaries here; format checked only)", t.name());
        return Ok(());
    };
    let got = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || !got.ends_with(expected) {
        bail!(
            "{} binary: `{PRODUCT} --version` printed {got:?}, expected \"<name>{expected}\"{}",
            t.name(),
            if out.status.success() { String::new() } else { format!("\n{}", String::from_utf8_lossy(&out.stderr).trim()) }
        );
    }
    eprintln!("    {got}");
    Ok(())
}

/// Packs the tarball and its `.sha256`; returns the tarball path.
fn pack(root: &Path, bin: &Path, out_dir: &Path, version: &str, t: &Target) -> Result<PathBuf> {
    let name = format!("{PRODUCT}_{version}_{}.tar.gz", t.name());
    let stage = out_dir.join(format!(".stage-{}", t.name()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage)?;
    std::fs::copy(bin, stage.join(PRODUCT))?;
    let mut members = vec![PRODUCT.to_string()];
    for extra in EXTRAS {
        if root.join(extra).is_file() {
            let dest = stage.join(extra);
            std::fs::create_dir_all(dest.parent().unwrap())?;
            std::fs::copy(root.join(extra), dest)?;
            members.push(extra.to_string());
        }
    }
    std::fs::write(stage.join(NOTICES), third_party_notices(root, t)?)?;
    members.push(NOTICES.into());
    let tarball = out_dir.join(&name);
    let status = Command::new("tar")
        .args(["--owner=0", "--group=0", "--numeric-owner", "-czf"])
        .arg(&tarball)
        .arg("-C")
        .arg(&stage)
        .args(&members)
        .status()
        .context("running tar")?;
    std::fs::remove_dir_all(&stage)?;
    if !status.success() {
        bail!("tar failed for {name}");
    }
    let (sha, size) = brbb::sha256_file(&tarball)?;
    std::fs::write(out_dir.join(format!("{name}.sha256")), format!("{sha}  {name}\n"))?;
    eprintln!("    {} ({size} bytes, sha256 {sha})", tarball.display());
    Ok(tarball)
}

/// The license texts of every crate compiled into the binary for `t`, as
/// their MIT/BSD/Apache licenses require when shipping a binary. Normal
/// dependencies only: build scripts and dev deps are not part of the binary,
/// but proc macros are kept to stay on the safe side.
fn third_party_notices(root: &Path, t: &Target) -> Result<String> {
    let out = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--locked", "--filter-platform"])
        .arg(t.triple())
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()
        .context("running cargo metadata")?;
    if !out.status.success() {
        bail!("cargo metadata failed");
    }
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let packages = meta["packages"].as_array().context("metadata: packages")?;
    let nodes = meta["resolve"]["nodes"].as_array().context("metadata: resolve")?;
    let root_id = packages
        .iter()
        .find(|p| p["name"] == CRATE && p["source"].is_null())
        .and_then(|p| p["id"].as_str())
        .with_context(|| format!("metadata: {CRATE} package"))?;
    let deps_of = |id: &str| -> Vec<String> {
        nodes
            .iter()
            .find(|n| n["id"] == id)
            .and_then(|n| n["deps"].as_array())
            .map(|ds| {
                ds.iter()
                    .filter(|d| d["dep_kinds"].as_array().is_some_and(|ks| ks.iter().any(|k| k["kind"].is_null())))
                    .filter_map(|d| d["pkg"].as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut stack = vec![root_id.to_string()];
    while let Some(id) = stack.pop() {
        if seen.insert(id.clone()) {
            stack.extend(deps_of(&id));
        }
    }
    let mut crates: Vec<&serde_json::Value> =
        packages.iter().filter(|p| p["id"].as_str().is_some_and(|i| i != root_id && seen.contains(i))).collect();
    crates.sort_by_key(|p| (p["name"].as_str().unwrap_or("").to_string(), p["version"].as_str().unwrap_or("").to_string()));

    let title = format!("Third-party software in {PRODUCT}");
    let mut s = format!(
        "{title}\n{}\n\n\
         {PRODUCT} (see LICENSE) is built with the {} open-source crates below,\n\
         which are licensed to you under their own licenses. Their license texts\n\
         follow, as shipped by each crate.\n",
        "=".repeat(title.len()),
        crates.len()
    );
    for p in crates {
        let name = p["name"].as_str().unwrap_or("?");
        let version = p["version"].as_str().unwrap_or("?");
        let license = p["license"].as_str().unwrap_or("see license file");
        s.push_str(&format!("\n\n{}\n{name} {version}  ({license})\n", "=".repeat(78)));
        if let Some(repo) = p["repository"].as_str() {
            s.push_str(&format!("{repo}\n"));
        }
        let dir = Path::new(p["manifest_path"].as_str().unwrap_or("")).parent().map(Path::to_path_buf).unwrap_or_default();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|f| {
                        let n = f.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_uppercase();
                        f.is_file() && ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"].iter().any(|k| n.starts_with(k))
                    })
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        if files.is_empty() {
            s.push_str(&format!("\n(The crate ships no license file; it is licensed under {license}.)\n"));
        }
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap_or_else(|_| "(unreadable)".into());
            s.push_str(&format!("\n--- {} ---\n{}\n", f.file_name().unwrap().to_string_lossy(), text.trim_end()));
        }
    }
    Ok(s)
}

struct Dist {
    version: String,
    commit: String,
    tarballs: Vec<PathBuf>,
}

fn dist(o: &Opts) -> Result<Dist> {
    let root = root();
    let version = package_version(&root)?;
    let gi = git_info(&root);
    let rt = container_runtime()?;
    let out_dir = root.join("target/dist").join(&version);
    std::fs::create_dir_all(&out_dir)?;
    eprintln!("==> {PRODUCT} {version} ({}) -> {}", gi.commit, out_dir.display());
    // `<name> <version>`: the name is CRATE's until src/ is renamed.
    let expected = format!(" {version}");
    let mut tarballs = Vec::new();
    for os in &o.oses {
        for arch in &o.arches {
            let t = Target { os: os.clone(), arch: arch.clone() };
            let bin = build(&root, &rt, &t)?;
            check_binary(&bin, &t)?;
            check_version(&rt, &bin, &t, &expected)?;
            tarballs.push(pack(&root, &bin, &out_dir, &version, &t)?);
        }
    }
    let mut sums = String::new();
    for t in &tarballs {
        sums.push_str(&std::fs::read_to_string(t.with_extension("gz.sha256"))?);
    }
    std::fs::write(out_dir.join("SHA256SUMS"), sums)?;
    Ok(Dist { version, commit: gi.commit, tarballs })
}

fn publish(o: &Opts) -> Result<()> {
    let root = root();
    let version = package_version(&root)?;
    let key = brbb::default_key_path();
    let publisher = brbb::Publisher::new(&o.dl_url, &key);

    // Refuse early, before spending minutes on builds.
    match publisher.published_versions(PRODUCT) {
        Ok(vs) if vs.contains(&version) => {
            let msg = format!("{PRODUCT} {version} is already published on {}; bump `version` in Cargo.toml first", o.dl_url);
            if !o.dry_run {
                bail!(msg);
            }
            eprintln!("warning: {msg}");
        }
        Ok(_) => {}
        Err(e) if o.dry_run => eprintln!("warning: could not check {}: {e:#}", o.dl_url),
        Err(e) => return Err(e.context(format!("checking published versions on {}", o.dl_url))),
    }
    let gi = git_info(&root);
    if gi.dirty {
        let msg = "the git tree has uncommitted changes (the release would be marked -dirty)";
        if !o.allow_dirty && !o.dry_run {
            bail!("{msg}; commit them or pass --allow-dirty");
        }
        eprintln!("warning: {msg}");
    }

    let d = dist(o)?;
    if o.dry_run {
        eprintln!("==> dry run: would upload to {} with key {}:", o.dl_url, key.display());
        for t in &d.tarballs {
            eprintln!("    PUT /api/v1/products/{PRODUCT}/versions/{}/files/{}", d.version, t.file_name().unwrap().to_string_lossy());
        }
        eprintln!("    POST /api/v1/products/{PRODUCT}/versions/{}/publish {{\"commit\":\"{}\"}}", d.version, d.commit);
        return Ok(());
    }

    eprintln!("==> publishing to {} (signing with {})", o.dl_url, key.display());
    publisher.push(PRODUCT, &d.version, &d.tarballs, &d.commit, None)?;

    // Read back what the world will see.
    let base = o.dl_url.trim_end_matches('/');
    let agent = ureq::agent();
    for t in &d.tarballs {
        let name = t.file_name().unwrap().to_string_lossy().to_string();
        let local = std::fs::read_to_string(t.with_extension("gz.sha256"))?;
        let remote = agent
            .get(&format!("{base}/{PRODUCT}/{}/{name}.sha256", d.version))
            .call()
            .context("fetching published .sha256")?
            .into_string()?;
        if remote != local {
            bail!("published checksum for {name} differs: {remote:?} vs {local:?}");
        }
    }
    let latest = agent.get(&format!("{base}/{PRODUCT}/latest")).call()?.into_string()?;
    eprintln!("==> published {PRODUCT} {}; {base}/{PRODUCT}/latest is now {}", d.version, latest.trim());
    Ok(())
}
