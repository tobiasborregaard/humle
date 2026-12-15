//! `humle check`: runs the project's own type checkers and linters (tsc,
//! eslint, cargo clippy/check, ruff, mypy) and reports every finding as one
//! line, `file:line:col code message`, with the offending source line, errors
//! first. Tools print pages of context, colour and repeats; this keeps what is
//! needed to fix the problem.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::live;
use crate::walk::display;

mod cc;
mod go;
mod php;
mod ruby;
mod zig;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Diag {
    error: bool,
    file: PathBuf,
    line: usize,
    col: usize,
    code: String,
    msg: String,
    tool: &'static str,
}

struct Tool {
    name: &'static str,
    program: PathBuf,
    args: Vec<String>,
    parse: fn(&str, &Path) -> Vec<Diag>,
}

struct Report {
    name: &'static str,
    diags: Vec<Diag>,
    /// The tool failed without findings we could read (crash, config error).
    failure: Option<String>,
}

pub fn check(paths: &[PathBuf], only: &[String], changed: bool, limit: usize, warnings: bool) -> anyhow::Result<String> {
    let root = project_root();
    // path filters, made relative to the root like the findings
    let cwd = std::env::current_dir().unwrap_or_default();
    let filters: Vec<PathBuf> = paths
        .iter()
        .map(|p| {
            let abs = cwd.join(p);
            abs.canonicalize().unwrap_or(abs).strip_prefix(root.canonicalize().unwrap_or(root.clone())).map(Path::to_path_buf).unwrap_or_else(|_| p.clone())
        })
        .collect();
    let mut tools = detect(&root);
    if !only.is_empty() {
        tools.retain(|t| only.iter().any(|o| o == t.name || t.name.split(' ').next() == Some(o.as_str())));
    }
    if tools.is_empty() {
        return Ok("no checkers found (looked for tsc, eslint, cargo, ruff, mypy, clang-tidy, clang, gcc)\n".into());
    }
    let changed_files = if changed { Some(changed_files(&root)) } else { None };

    // Run the tools in parallel: they are independent and mostly waiting.
    let reports: Vec<Report> = std::thread::scope(|s| {
        let handles: Vec<_> = tools.iter().map(|t| s.spawn(|| run(t, &root))).collect();
        handles.into_iter().map(|h| h.join().expect("checker thread")).collect()
    });

    let mut all: Vec<Diag> = Vec::new();
    let mut out = String::new();
    let mut summary = Vec::new();
    for r in reports {
        let mut diags = r.diags;
        diags.sort();
        diags.dedup();
        let Narrowed { diags, kept_outside, hidden_errors } = narrow(diags, changed_files.as_deref(), &filters);
        let errors = diags.iter().filter(|d| d.error).count();
        let warns = diags.len() - errors;
        let mut line = match (&r.failure, errors, warns) {
            (Some(_), 0, 0) => format!("{}: FAILED", r.name),
            (_, 0, 0) if hidden_errors > 0 => format!("{}: no findings under the given paths", r.name),
            (_, 0, 0) => format!("{}: ok", r.name),
            (_, e, 0) => format!("{}: {e} error{}", r.name, s(e)),
            (_, 0, w) => format!("{}: {w} warning{}", r.name, s(w)),
            (_, e, w) => format!("{}: {e} error{}, {w} warning{}", r.name, s(e), s(w)),
        };
        if kept_outside > 0 {
            let _ = write!(line, " ({kept_outside} in unchanged files, shown: the change likely caused {})", if kept_outside == 1 { "it" } else { "them" });
        }
        if hidden_errors > 0 {
            let _ = write!(line, " ({hidden_errors} error{} elsewhere hidden by the path filter: the build is broken)", s(hidden_errors));
        }
        summary.push(line);
        if let (Some(f), true) = (&r.failure, diags.is_empty()) {
            let _ = writeln!(out, "{} failed:\n{f}", r.name);
        }
        all.extend(diags);
    }
    if !warnings {
        let hidden = all.iter().filter(|d| !d.error).count();
        if hidden > 0 && all.iter().any(|d| d.error) {
            all.retain(|d| d.error);
            summary.push(format!("({hidden} warnings hidden while there are errors; --warnings shows them)"));
        }
    }
    // errors first, then by file and position
    all.sort_by(|a, b| b.error.cmp(&a.error).then(a.file.cmp(&b.file)).then(a.line.cmp(&b.line)));

    let mut head = summary.join(" · ");
    if let Some(f) = &changed_files {
        let _ = write!(head, "  [changed files only: {}]", f.len());
    }
    let mut text = format!("{head}\n{out}");
    let mut sources: BTreeMap<PathBuf, Option<String>> = BTreeMap::new();
    for d in all.iter().take(limit) {
        let path = root.join(&d.file);
        live::touch(&path, None);
        let src = sources.entry(path.clone()).or_insert_with(|| std::fs::read_to_string(&path).ok());
        let level = if d.error { "" } else { "warning " };
        let code = if d.code.is_empty() { String::new() } else { format!("{} ", d.code) };
        let _ = writeln!(text, "{}:{}:{} {level}{code}{}", display(&path), d.line, d.col, d.msg);
        if let Some(line) = src.as_deref().and_then(|s| s.lines().nth(d.line.saturating_sub(1))) {
            let line = line.trim();
            if !line.is_empty() {
                let cut: String = line.chars().take(110).collect();
                let _ = writeln!(text, "    | {cut}{}", if cut.len() < line.len() { "…" } else { "" });
            }
        }
    }
    if all.len() > limit {
        // the rest, counted by code, so the shape of the problem is visible
        let mut by_code: BTreeMap<&str, usize> = BTreeMap::new();
        for d in &all[limit..] {
            *by_code.entry(if d.code.is_empty() { "other" } else { &d.code }).or_default() += 1;
        }
        let mut counts: Vec<_> = by_code.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1));
        let list: Vec<String> = counts.iter().take(8).map(|(c, n)| format!("{c} ×{n}")).collect();
        let _ = writeln!(text, "… {} more: {} (raise --limit, or --tool / --changed to narrow)", all.len() - limit, list.join(", "));
    }
    Ok(text)
}

struct Narrowed {
    diags: Vec<Diag>,
    /// Errors in files `--changed` would have dropped, kept because the change likely caused them.
    kept_outside: usize,
    /// Errors dropped by explicit path filters.
    hidden_errors: usize,
}

/// Apply `--changed` and the path filters. `--changed` narrows warnings, never errors: an
/// error in an untouched file is usually caused by the change (a new struct field, a changed
/// signature) and breaks the build. Explicit paths narrow errors too, but count what they hid.
fn narrow(mut diags: Vec<Diag>, changed: Option<&[PathBuf]>, filters: &[PathBuf]) -> Narrowed {
    let mut kept_outside = 0;
    if let Some(files) = changed {
        diags.retain(|d| {
            let inside = files.iter().any(|f| d.file.ends_with(f) || f.ends_with(&d.file));
            kept_outside += usize::from(!inside && d.error);
            inside || d.error
        });
    }
    let before = diags.iter().filter(|d| d.error).count();
    if !filters.is_empty() {
        diags.retain(|d| filters.iter().any(|f| f.as_os_str().is_empty() || d.file.starts_with(f)));
    }
    let hidden_errors = before - diags.iter().filter(|d| d.error).count();
    Narrowed { diags, kept_outside, hidden_errors }
}

fn s(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn project_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let markers = ["package.json", "Cargo.toml", "pyproject.toml", "setup.cfg", "requirements.txt", "go.mod", "composer.json", "Gemfile", "build.zig"];
    let mut dir = cwd.as_path();
    loop {
        if markers.iter().any(|m| dir.join(m).is_file()) || crate::csharp::build_target(dir).is_some() {
            return dir.to_path_buf();
        }
        match dir.parent() {
            Some(p) if !dir.join(".git").exists() => dir = p,
            _ => return cwd,
        }
    }
}

/// Files changed against HEAD, plus untracked ones, relative to the root.
fn changed_files(root: &Path) -> Vec<PathBuf> {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    let mut files: Vec<PathBuf> = git(&["diff", "--name-only", "--relative", "HEAD"])
        .lines()
        .chain(git(&["ls-files", "--others", "--exclude-standard"]).lines())
        .map(PathBuf::from)
        .collect();
    files.sort();
    files.dedup();
    files
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")?.to_str()?.split(':').map(|d| Path::new(d).join(name)).find(|p| p.is_file())
}

fn detect(root: &Path) -> Vec<Tool> {
    let mut tools = Vec::new();
    let bin = |name: &str| {
        let local = root.join("node_modules/.bin").join(name);
        local.is_file().then_some(local)
    };
    let tsconfig = root.join("tsconfig.json");
    if let (Some(tsc), true) = (bin("tsc"), tsconfig.is_file()) {
        let text = std::fs::read_to_string(&tsconfig).unwrap_or_default();
        // Solution-style configs (references, no files of their own) need build mode.
        let args = if text.contains("\"references\"") {
            vec!["-b", "--pretty", "false"]
        } else {
            vec!["--noEmit", "--pretty", "false"]
        };
        tools.push(Tool { name: "tsc", program: tsc, args: args.into_iter().map(String::from).collect(), parse: parse_tsc });
    }
    let eslint_config = std::fs::read_dir(root).into_iter().flatten().flatten().any(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        n.starts_with("eslint.config.") || n.starts_with(".eslintrc")
    });
    if let (Some(eslint), true) = (bin("eslint"), eslint_config) {
        tools.push(Tool { name: "eslint", program: eslint, args: vec!["-f".into(), "json".into(), ".".into()], parse: parse_eslint });
    }
    if root.join("Cargo.toml").is_file()
        && let Some(cargo) = which("cargo") {
            let clippy = Command::new(&cargo).args(["clippy", "--version"]).output().is_ok_and(|o| o.status.success());
            let sub = if clippy { "clippy" } else { "check" };
            tools.push(Tool {
                name: if clippy { "cargo clippy" } else { "cargo check" },
                program: cargo,
                // --workspace: in a workspace with a root package, cargo otherwise checks only the root
                args: vec![sub.into(), "--workspace".into(), "--all-targets".into(), "--message-format=short".into(), "--quiet".into()],
                parse: parse_colon,
            });
        }
    if let Some(target) = crate::csharp::build_target(root)
        && let Some(dotnet) = which("dotnet") {
            let target = target.strip_prefix(root).unwrap_or(&target).display().to_string();
            let args = ["build", &target, "--nologo", "-v", "q", "-clp:NoSummary", "-p:GenerateFullPaths=true"];
            tools.push(Tool { name: "dotnet build", program: dotnet, args: args.map(String::from).to_vec(), parse: parse_dotnet });
        }
    let py = root.join("pyproject.toml").is_file() || root.join("setup.cfg").is_file() || root.join("requirements.txt").is_file();
    if py {
        let venv = |n: &str| [".venv/bin", "venv/bin"].iter().map(|d| root.join(d).join(n)).find(|p| p.is_file()).or_else(|| which(n));
        if let Some(ruff) = venv("ruff") {
            tools.push(Tool { name: "ruff", program: ruff, args: vec!["check".into(), "--output-format".into(), "json".into(), ".".into()], parse: parse_ruff });
        }
        let pyproject = std::fs::read_to_string(root.join("pyproject.toml")).unwrap_or_default();
        let mypy_config = [".mypy.ini", "mypy.ini"].iter().any(|f| root.join(f).is_file())
            || pyproject.contains("[tool.mypy]")
            || std::fs::read_to_string(root.join("setup.cfg")).is_ok_and(|t| t.contains("[mypy]"));
        if mypy_config && let Some(mypy) = venv("mypy") {
            tools.push(Tool {
                name: "mypy",
                program: mypy,
                args: vec![".".into(), "--no-color-output".into(), "--no-error-summary".into(), "--show-column-numbers".into()],
                parse: parse_colon,
            });
        }
        let pyright_config = root.join("pyrightconfig.json").is_file() || pyproject.contains("[tool.pyright]");
        if pyright_config && let Some(pyright) = venv("pyright").or_else(|| bin("pyright")) {
            tools.push(Tool { name: "pyright", program: pyright, args: vec!["--outputjson".into()], parse: parse_pyright });
        }
    }
    if let Some(t) = java_tool(root) {
        tools.push(t);
    }
    tools.extend(php::tools(root));
    tools.extend(ruby::tools(root));
    tools.extend(cc::tools(root));
    tools.extend(go::tools(root));
    tools.extend(zig::tools(root));
    tools
}

/// Gradle (`gradlew` or `gradle`), Maven (`mvnw` or `mvn`), else `javac`
/// on the changed `.java` files (all of them when none changed), with the
/// source roots on `-sourcepath` and the classes written to a temp dir.
fn java_tool(root: &Path) -> Option<Tool> {
    // A wrapper may sit in a parent directory (multi-module builds).
    let wrapper = |n: &str| root.ancestors().take(4).map(|d| d.join(n)).find(|p| p.is_file());
    let gradle = ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"].iter().any(|f| root.join(f).is_file());
    if gradle || root.join("gradlew").is_file() {
        let program = wrapper("gradlew").or_else(|| which("gradle"))?;
        let args = ["compileJava", "-q", "--console=plain"].map(String::from).to_vec();
        return Some(Tool { name: "gradle", program, args, parse: parse_javac });
    }
    if root.join("pom.xml").is_file() {
        let program = wrapper("mvnw").or_else(|| which("mvn"))?;
        let args = ["-q", "-B", "compile"].map(String::from).to_vec();
        return Some(Tool { name: "maven", program, args, parse: parse_javac });
    }
    let javac = which("javac")?;
    let java = |p: &Path| p.extension().is_some_and(|e| e == "java");
    let mut files: Vec<PathBuf> = changed_files(root).into_iter().filter(|f| java(f) && root.join(f).is_file()).collect();
    if files.is_empty() {
        files = crate::walk::source_files(root)
            .into_iter()
            .filter(|f| java(f))
            .map(|f| f.strip_prefix(root).map(Path::to_path_buf).unwrap_or(f))
            .collect();
    }
    if files.is_empty() {
        return None;
    }
    let sourcepath: Vec<String> = ["src/main/java", "src/test/java", "src"]
        .iter()
        .filter(|d| root.join(d).is_dir())
        .map(|d| d.to_string())
        .chain(std::iter::once(".".to_string()))
        .collect();
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(root, &mut hasher);
    let out = std::env::temp_dir().join(format!("humle-javac-{:x}", std::hash::Hasher::finish(&hasher)));
    let mut args = vec!["-d".into(), out.display().to_string(), "-sourcepath".into(), sourcepath.join(":"), "-Xmaxerrs".into(), "500".into()];
    args.extend(files.iter().map(|f| f.display().to_string()));
    Some(Tool { name: "javac", program: javac, args, parse: parse_javac })
}

fn run(tool: &Tool, root: &Path) -> Report {
    let out = Command::new(&tool.program).args(&tool.args).current_dir(root).env("NO_COLOR", "1").env("FORCE_COLOR", "0").output();
    let out = match out {
        Ok(o) => o,
        Err(e) => return Report { name: tool.name, diags: vec![], failure: Some(format!("  cannot run {}: {e}", tool.program.display())) },
    };
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let mut diags = (tool.parse)(&text, root);
    for d in &mut diags {
        d.tool = tool.name;
        if let Ok(rel) = d.file.strip_prefix(root) {
            d.file = rel.to_path_buf();
        }
    }
    let failure = (!out.status.success() && diags.is_empty()).then(|| {
        let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        tail[tail.len().saturating_sub(6)..].iter().map(|l| format!("  {}", l.chars().take(200).collect::<String>())).collect::<Vec<_>>().join("\n")
    });
    Report { name: tool.name, diags, failure }
}

/// `src/a.ts(12,5): error TS2345: Argument of type ...`
fn parse_tsc(text: &str, _root: &Path) -> Vec<Diag> {
    let mut out: Vec<Diag> = Vec::new();
    for line in text.lines() {
        if line.starts_with(' ') {
            // continuation of the previous message: keep the first one
            if let Some(d) = out.last_mut()
                && !d.msg.contains(" — ") {
                    d.msg = format!("{} — {}", d.msg, line.trim());
                }
            continue;
        }
        let Some((loc, rest)) = line.split_once("): ") else { continue };
        let Some((file, pos)) = loc.rsplit_once('(') else { continue };
        let mut nums = pos.split(',').map(|n| n.parse::<usize>().unwrap_or(0));
        let (l, c) = (nums.next().unwrap_or(0), nums.next().unwrap_or(0));
        let (level, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let (code, msg) = rest.split_once(": ").unwrap_or(("", rest));
        out.push(Diag { error: level == "error", file: file.into(), line: l, col: c, code: code.into(), msg: msg.into(), tool: "" });
    }
    out
}


/// `/abs/File.cs(12,5): error CS1002: ; expected [/abs/App.csproj]`; MSBuild
/// prints each finding once per project that builds the file.
fn parse_dotnet(text: &str, root: &Path) -> Vec<Diag> {
    let mut out: Vec<Diag> = Vec::new();
    for mut d in parse_tsc(text, root) {
        if d.code.is_empty() || d.file.extension().is_none_or(|e| e != "cs") {
            continue;
        }
        if d.msg.ends_with(']')
            && let Some(i) = d.msg.rfind(" [") {
                d.msg.truncate(i);
            }
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// `file:line:col: error[E0425]: message` (cargo short) and
/// `file:line:col: error: message  [code]` / `file:line: error: ...` (mypy).
fn parse_colon(text: &str, _root: &Path) -> Vec<Diag> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(4, ':');
        let (Some(file), Some(l), Some(third)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Ok(l) = l.trim().parse::<usize>() else { continue };
        let (col, rest) = match third.trim().parse::<usize>() {
            Ok(c) => (c, parts.next().unwrap_or("").trim().to_string()),
            Err(_) => (0, format!("{third}:{}", parts.next().unwrap_or("")).trim().to_string()),
        };
        let (level, msg) = rest.split_once(": ").unwrap_or(("error", &rest));
        if level.starts_with("note") || level.starts_with("help") {
            continue;
        }
        let (level, mut code) = match level.split_once('[') {
            Some((lv, c)) => (lv, c.trim_end_matches(']').to_string()),
            None => (level, String::new()),
        };
        let mut msg = msg.trim().to_string();
        if code.is_empty() && msg.ends_with(']')
            && let Some(i) = msg.rfind("  [") {
                code = msg[i + 3..msg.len() - 1].to_string();
                msg.truncate(i);
            }
        out.push(Diag { error: level.trim() == "error", file: file.trim().into(), line: l, col, code, msg, tool: "" });
    }
    out
}

fn json_start(text: &str) -> &str {
    text.find('[').map_or("", |i| &text[i..])
}

fn parse_eslint(text: &str, _root: &Path) -> Vec<Diag> {
    let mut stream = serde_json::Deserializer::from_str(json_start(text)).into_iter::<Value>();
    let Some(Ok(Value::Array(files))) = stream.next() else { return vec![] };
    let mut out = Vec::new();
    for f in files {
        let file = PathBuf::from(f["filePath"].as_str().unwrap_or(""));
        for m in f["messages"].as_array().into_iter().flatten() {
            out.push(Diag {
                error: m["severity"].as_u64() == Some(2),
                file: file.clone(),
                line: m["line"].as_u64().unwrap_or(0) as usize,
                col: m["column"].as_u64().unwrap_or(0) as usize,
                code: m["ruleId"].as_str().unwrap_or("").into(),
                msg: m["message"].as_str().unwrap_or("").lines().next().unwrap_or("").into(),
                tool: "",
            });
        }
    }
    out
}

fn parse_ruff(text: &str, _root: &Path) -> Vec<Diag> {
    let mut stream = serde_json::Deserializer::from_str(json_start(text)).into_iter::<Value>();
    let Some(Ok(Value::Array(items))) = stream.next() else { return vec![] };
    items
        .iter()
        .map(|m| Diag {
            error: true,
            file: m["filename"].as_str().unwrap_or("").into(),
            line: m["location"]["row"].as_u64().unwrap_or(0) as usize,
            col: m["location"]["column"].as_u64().unwrap_or(0) as usize,
            code: m["code"].as_str().unwrap_or("").into(),
            msg: m["message"].as_str().unwrap_or("").into(),
            tool: "",
        })
        .collect()
}


/// `pyright --outputjson`: `generalDiagnostics` with 0-based ranges.
fn parse_pyright(text: &str, _root: &Path) -> Vec<Diag> {
    let start = text.find('{').map_or("", |i| &text[i..]);
    let Some(Ok(v)) = serde_json::Deserializer::from_str(start).into_iter::<Value>().next() else { return vec![] };
    let Some(items) = v["generalDiagnostics"].as_array() else { return vec![] };
    items
        .iter()
        .filter(|m| matches!(m["severity"].as_str(), Some("error" | "warning")))
        .map(|m| Diag {
            error: m["severity"] == "error",
            file: m["file"].as_str().unwrap_or("").into(),
            line: m["range"]["start"]["line"].as_u64().unwrap_or(0) as usize + 1,
            col: m["range"]["start"]["character"].as_u64().unwrap_or(0) as usize + 1,
            code: m["rule"].as_str().unwrap_or("").into(),
            msg: m["message"].as_str().unwrap_or("").lines().next().unwrap_or("").into(),
            tool: "",
        })
        .collect()
}

/// javac / Gradle: `File.java:12: error: msg`, then the source line, a
/// caret line (the column) and `symbol:` / `location:` details.
/// Maven: `[ERROR] /p/File.java:[12,5] msg`, details on `[ERROR]   symbol: ...` lines.
fn parse_javac(text: &str, _root: &Path) -> Vec<Diag> {
    let mut out: Vec<Diag> = Vec::new();
    // Index in `out` of the diagnostic whose details follow, if any.
    let mut open: Option<usize> = None;
    for raw in text.lines() {
        let (maven, line) = match raw.strip_prefix("[ERROR] ").or_else(|| raw.strip_prefix("[WARNING] ")) {
            Some(rest) => (Some(raw.starts_with("[ERROR]")), rest),
            None => (None, raw),
        };
        let trimmed = line.trim();
        if let Some(i) = open {
            if trimmed.starts_with("symbol:") {
                let detail = trimmed.trim_start_matches("symbol:").split_whitespace().collect::<Vec<_>>().join(" ");
                let _ = write!(out[i].msg, " ({detail})");
                continue;
            }
            if trimmed.starts_with("location:") {
                continue;
            }
            if maven.is_none() && !trimmed.is_empty() && trimmed.chars().all(|c| c == '^') && out[i].col == 0 {
                out[i].col = line.find('^').map_or(0, |c| c + 1);
                continue;
            }
        }
        let Some(j) = line.find(".java:") else {
            // javac prints the source line under the message: keep the
            // details open. A Maven line without a file closes them.
            if maven.is_some() {
                open = None;
            }
            continue;
        };
        let file = line[..j + 5].trim();
        let rest = &line[j + 6..];
        let (l, col, rest) = if let Some(r) = rest.strip_prefix('[') {
            // Maven: `[12,5] msg`
            let Some((pos, msg)) = r.split_once(']') else { continue };
            let (l, c) = pos.split_once(',').unwrap_or((pos, "0"));
            let (Ok(l), Ok(c)) = (l.trim().parse::<usize>(), c.trim().parse::<usize>()) else { continue };
            let level = if maven == Some(true) { "error" } else { "warning" };
            (l, c, format!("{level}: {}", msg.trim()))
        } else {
            let Some((l, msg)) = rest.split_once(':') else { continue };
            let Ok(l) = l.trim().parse::<usize>() else { continue };
            (l, 0, msg.trim().to_string())
        };
        let Some((level, msg)) = rest.split_once(": ") else { continue };
        let level = level.trim();
        if !matches!(level, "error" | "warning") {
            continue;
        }
        let (code, msg) = match msg.strip_prefix('[').and_then(|m| m.split_once("] ")) {
            Some((c, m)) => (c.to_string(), m.to_string()),
            None => (String::new(), msg.to_string()),
        };
        let d = Diag { error: level == "error", file: file.into(), line: l, col, code, msg, tool: "" };
        // Maven repeats every error in its failure summary.
        if out.iter().any(|o| o.file == d.file && o.line == d.line && o.col == d.col && o.msg.starts_with(&d.msg)) {
            open = None;
            continue;
        }
        out.push(d);
        open = Some(out.len() - 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsers() {
        let r = Path::new("/r");
        let t = parse_tsc("src/a.ts(3,7): error TS2322: Type 'string' is not assignable to type 'number'.\n  Details here.\n", r);
        assert_eq!((t[0].line, t[0].col, t[0].code.as_str()), (3, 7, "TS2322"));
        assert!(t[0].msg.ends_with("— Details here."));
        let c = parse_colon("src/main.rs:10:5: error[E0425]: cannot find value `x` in this scope\nsrc/main.rs:2:1: warning: unused import\nsrc/x.rs:1:1: note: here\n", r);
        assert_eq!(c.len(), 2);
        assert!(c[0].error && c[0].code == "E0425" && !c[1].error);
        let m = parse_colon("pkg/a.py:4:2: error: Incompatible types  [assignment]\n", r);
        assert_eq!((m[0].code.as_str(), m[0].msg.as_str()), ("assignment", "Incompatible types"));
        let e = parse_eslint(r#"[{"filePath":"/r/a.ts","messages":[{"ruleId":"no-unused-vars","severity":2,"message":"'x' is unused","line":1,"column":7}]}]"#, r);
        assert_eq!((e[0].code.as_str(), e[0].error), ("no-unused-vars", true));
        let f = parse_ruff(r#"[{"code":"F401","message":"`os` imported but unused","filename":"/r/a.py","location":{"row":1,"column":8}}]"#, r);
        assert_eq!((f[0].line, f[0].code.as_str()), (1, "F401"));
        let d = parse_dotnet("/r/src/A.cs(3,9): error CS1002: ; expected [/r/App.csproj]\n/r/src/A.cs(3,9): error CS1002: ; expected [/r/App.csproj]\n/r/App.csproj : error MSB1009: Project file does not exist.\n/r/src/B.cs(1,1): warning CS0219: unused [/r/App.csproj]\n", r);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].line, d[0].col, d[0].code.as_str(), d[0].msg.as_str(), d[0].error), (3, 9, "CS1002", "; expected", true));
        assert!(!d[1].error);
    }


    #[test]
    fn java_and_pyright_parsers() {
        let r = Path::new("/r");
        let javac = "src/A.java:12: error: cannot find symbol\n        Foo x = null;\n        ^\n  symbol:   class Foo\n  location: class A\nsrc/B.java:3: warning: [deprecation] old() in C has been deprecated\n    old();\n    ^\nNote: Some input files use unchecked operations.\n1 error\n";
        let j = parse_javac(javac, r);
        assert_eq!(j.len(), 2);
        assert_eq!((j[0].line, j[0].col, j[0].error, j[0].msg.as_str()), (12, 9, true, "cannot find symbol (class Foo)"));
        assert_eq!((j[1].code.as_str(), j[1].error), ("deprecation", false));
        let maven = "[ERROR] COMPILATION ERROR :\n[ERROR] /r/src/A.java:[12,9] cannot find symbol\n[ERROR]   symbol:   class Foo\n[ERROR]   location: class A\n[INFO] 1 error\n[ERROR] Failed to execute goal ...: Compilation failure\n[ERROR] /r/src/A.java:[12,9] cannot find symbol\n[ERROR]   symbol:   class Foo\n";
        let m = parse_javac(maven, r);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].line, m[0].col, m[0].msg.as_str()), (12, 9, "cannot find symbol (class Foo)"));
        let p = parse_pyright(r#"{"version":"1","generalDiagnostics":[{"file":"/r/a.py","severity":"error","message":"x is not defined","range":{"start":{"line":2,"character":4},"end":{"line":2,"character":5}},"rule":"reportUndefinedVariable"},{"file":"/r/a.py","severity":"information","message":"i"}]}"#, r);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].line, p[0].col, p[0].code.as_str()), (3, 5, "reportUndefinedVariable"));
    }

    #[test]
    fn narrow_keeps_errors_the_change_caused() {
        let d = |file: &str, error: bool| Diag { error, file: file.into(), line: 1, col: 1, code: String::new(), msg: String::new(), tool: "" };
        let all = || vec![d("src/a.rs", false), d("src/a.rs", true), d("src/b.rs", false), d("src/b.rs", true)];
        // --changed: warnings in b.rs go, its error stays (and is counted)
        let n = narrow(all(), Some(&[PathBuf::from("src/a.rs")]), &[]);
        let kept: Vec<_> = n.diags.iter().map(|x| (x.file.to_str().unwrap(), x.error)).collect();
        assert_eq!(kept, [("src/a.rs", false), ("src/a.rs", true), ("src/b.rs", true)]);
        assert_eq!((n.kept_outside, n.hidden_errors), (1, 0));
        // explicit paths drop the error in b.rs but say so
        let n = narrow(all(), None, &[PathBuf::from("src/a.rs")]);
        assert_eq!((n.diags.len(), n.kept_outside, n.hidden_errors), (2, 0, 1));
        // no filters: everything
        assert_eq!(narrow(all(), None, &[]).diags.len(), 4);
    }
}
