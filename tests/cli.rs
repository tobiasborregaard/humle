use std::path::Path;
use std::process::Command;

fn humle(args: &[&str]) -> String {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let out = Command::new(env!("CARGO_BIN_EXE_humle"))
        .args(args)
        .current_dir(fixtures)
        .env("HUMLE_LIVE", "0")
        .output()
        .unwrap();
    assert!(out.status.success(), "humle {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

fn has(out: &str, line: &str) {
    assert!(out.lines().any(|l| l.trim_end() == line), "missing line {line:?} in:\n{out}");
}

#[test]
fn map_rust_lists_signatures_without_bodies() {
    let out = humle(&["map", "rs"]);
    has(&out, "rs/src/lib.rs (22L)");
    has(&out, "  9 pub fn start(cfg: Cfg) -> Client");
    has(&out, "  11 impl Client");
    has(&out, "    13 pub fn new(cfg: Config) -> Self");
    has(&out, "  26 impl Send for Client");
    // test module collapsed, `mod x;` declarations left to `deps`
    has(&out, "  19 mod tests");
    assert!(!out.contains("it_starts"));
    assert!(!out.contains("mod net"));
    assert!(!out.contains("Client { cfg }"));
}

#[test]
fn map_pub_hides_private_but_keeps_trait_impls() {
    let out = humle(&["map", "rs", "--pub"]);
    assert!(!out.contains("fn secret"));
    assert!(!out.contains("mod tests"));
    has(&out, "    27 fn send(&self, _body: &[u8]) -> bool");
}

#[test]
fn map_degrades_to_names_when_over_limit() {
    let out = humle(&["map", "rs", "--limit", "6"]);
    assert!(out.starts_with("(large: names only"), "{out}");
    has(&out, "  Config, Client{new, secret, send}, Send{send}");
    has(&out, "  start, tests");
}

#[test]
fn map_typescript_and_python() {
    let ts = humle(&["map", "ts"]);
    has(&ts, "  10 const run = async (n: number): Promise<void> =>");
    has(&ts, "  15 type Big = { alpha, beta, gamma, delta, epsilon, zeta }");
    has(&ts, "    8 render(v: number): string");
    let py = humle(&["map", "py"]);
    has(&py, "  7 @decorator def handle(user: U) -> str");
    has(&py, "    4 def __init__(self, name)");
}

#[test]
fn outline_has_ranges_docs_and_fields() {
    let out = humle(&["outline", "rs/src/net/client.rs"]);
    has(&out, "    13-15 pub fn new(cfg: Config) -> Self");
    has(&out, "      // Makes a client.");
    let ts = humle(&["outline", "ts/src/util/format.ts"]);
    has(&ts, "    6 private count = 0");
    has(&ts, "      // Renders a value.");
    let py = humle(&["outline", "py/app.py"]);
    has(&py, "    // Handle a user.");
}

#[test]
fn show_qualified_symbol_with_docs_and_decorators() {
    let out = humle(&["show", "Client::new", "--in", "rs"]);
    assert!(out.starts_with("== rs/src/net/client.rs:12-15 Client::new (method)\n    /// Makes a client.\n"), "{out}");
    let ts = humle(&["show", "Formatter.render", "--in", "ts"]);
    assert!(ts.contains("/** Renders a value. */"));
    let py = humle(&["show", "handle", "--in", "py"]);
    assert!(py.contains("@decorator\ndef handle"));
}

#[test]
fn show_file_line_gives_innermost_symbol() {
    let out = humle(&["show", "rs/src/net/client.rs:18"]);
    assert!(out.starts_with("== rs/src/net/client.rs:17-19 Client::secret (method)"), "{out}");
}

#[test]
fn refs_skip_comments_and_strings() {
    let out = humle(&["refs", "start", "--in", "rs"]);
    assert!(out.starts_with("1 refs in 1 file\n"), "{out}");
    has(&out, "  9 def: pub fn start(cfg: Cfg) -> Client {");
    let helper = humle(&["refs", "helper", "--in", "rs"]);
    assert!(helper.starts_with("3 refs in 3 files"), "{helper}");
}

#[test]
fn deps_rust_modules_and_use_paths() {
    let out = humle(&["deps", "--root", "rs"]);
    has(&out, "  src/lib.rs -> src/net/client.rs, src/net/mod.rs, src/util.rs");
    has(&out, "  src/net/client.rs -> src/util.rs");
    let util = humle(&["deps", "--root", "rs", "rs/src/util.rs"]);
    has(&util, "imported by (2):");
    has(&util, "  src/lib.rs {mod}");
    let client = humle(&["deps", "--root", "rs", "rs/src/net/client.rs"]);
    has(&client, "  src/lib.rs {Client, Config}");
}

#[test]
fn deps_typescript_index_reexport_and_dynamic_import() {
    let out = humle(&["deps", "--root", "ts"]);
    has(&out, "  src/index.ts -> src/util/format.ts, src/util/index.ts");
    has(&out, "  src/lazy.tsx -> src/util/format.ts");
    let fmt = humle(&["deps", "--root", "ts", "ts/src/util/format.ts"]);
    has(&fmt, "  src/index.ts {format, Formatter, *}");
}

#[test]
fn deps_python_packages_relative_and_submodules() {
    let out = humle(&["deps", "--root", "py"]);
    has(&out, "  app.py -> pkg/models.py, pkg/service.py");
    has(&out, "  pkg/service.py -> pkg/models.py");
}

#[test]
fn map_shows_generated_code_compactly() {
    let out = humle(&["map", "ts"]);
    assert!(!out.contains("type Api ="), "{out}");
    has(&out, "generated code (do-not-edit headers; names only, --generated for signatures):");
    has(&out, "ts/src/gen/ (1 file, 2L)");
    has(&out, "  Api");
    assert!(humle(&["map", "ts", "--generated"]).contains("type Api = { id: string }"));
    // Mapping only generated files shows them in full.
    assert!(humle(&["map", "ts/src/gen"]).contains("type Api = { id: string }"));
}

#[test]
fn map_falls_back_to_one_line_per_directory() {
    let out = humle(&["map", "ts", "--limit", "5"]);
    assert!(out.starts_with("(very large: one line per directory"), "{out}");
    has(&out, "ts/src/util/ (2 files, 17L)");
    has(&out, "  format{format, Formatter{render, #hidden}}, index{Options}");
}

#[test]
fn piping_into_a_closed_reader_does_not_panic() {
    use std::process::Stdio;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut child = Command::new(env!("CARGO_BIN_EXE_humle"))
        .args(["refs", "format"])
        .current_dir(fixtures)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    assert!(!String::from_utf8_lossy(&out.stderr).contains("panicked"));
}

/* ------------------------- writes, in a scratch copy ------------------------- */

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("humle-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_in(dir: &Path, args: &[&str], stdin: &str, env: &[(&str, &str)]) -> (bool, String, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_humle"));
    cmd.args(args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.env("HUMLE_LIVE", "0");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into(), String::from_utf8_lossy(&out.stderr).into())
}

#[test]
fn replace_and_insert_by_symbol() {
    let dir = scratch("edit");
    std::fs::write(dir.join("a.rs"), "/// Adds.\nfn add(a: i32) -> i32 {\n    a + 1\n}\n\nfn other() {}\n").unwrap();

    let (ok, out, err) = run_in(&dir, &["replace", "add"], "/// Adds two.\nfn add(a: i32) -> i32 {\n    a + 2\n}\n", &[]);
    assert!(ok, "{err}");
    assert!(out.starts_with("replaced add (fn) in a.rs:1-4 with 4 lines"), "{out}");
    let (ok, _, err) = run_in(&dir, &["insert", "--after", "add"], "fn mid() {}", &[]);
    assert!(ok, "{err}");
    let (ok, _, err) = run_in(&dir, &["insert", "--before", "add"], "use std::fmt;", &[]);
    assert!(ok, "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("a.rs")).unwrap(),
        "use std::fmt;\n\n/// Adds two.\nfn add(a: i32) -> i32 {\n    a + 2\n}\n\nfn mid() {}\n\nfn other() {}\n"
    );

    // Syntax-breaking replacement is refused and nothing is written.
    let before = std::fs::read_to_string(dir.join("a.rs")).unwrap();
    let (ok, _, err) = run_in(&dir, &["replace", "other"], "fn other( {", &[]);
    assert!(!ok && err.contains("refused"), "{err}");
    assert_eq!(std::fs::read_to_string(dir.join("a.rs")).unwrap(), before);

    // Line ranges.
    let (ok, _, err) = run_in(&dir, &["replace", "a.rs:1-1"], "use std::io;", &[]);
    assert!(ok, "{err}");
    assert!(std::fs::read_to_string(dir.join("a.rs")).unwrap().starts_with("use std::io;\n\n/// Adds two."));
}

#[test]
fn edit_script_applies_all_or_nothing() {
    let dir = scratch("script");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let src = "struct S {\n    a: u32,\n}\n\nimpl S {\n    fn f(&self) -> u32 {\n        let x = 1;\n        x\n    }\n}\n";
    std::fs::write(dir.join("src/a.rs"), src).unwrap();

    let script = "@ a.rs:S end\nb: u32,\n@ S::f after \"let x\"\nlet y = 2;\n@ S::f replace \"        x\"\nx + y\n";
    // A marker that matches nothing: nothing written, the failing header named.
    let (ok, _, err) = run_in(&dir, &["edit"], &script.replace("let x", "let q"), &[]);
    assert!(!ok && err.contains("script line 3") && err.contains("nothing written"), "{err}");
    assert_eq!(std::fs::read_to_string(dir.join("src/a.rs")).unwrap(), src);

    let (ok, out, err) = run_in(&dir, &["edit", "--dry-run"], script, &[]);
    assert!(ok, "{err}");
    assert!(out.contains("+        x + y") && out.ends_with("dry run, nothing written\n"), "{out}");
    let (ok, out, err) = run_in(&dir, &["edit"], script, &[]);
    assert!(ok, "{err}");
    assert_eq!(out, "src/a.rs: 3 edits, +3 -1 (lines 3, 9-10)\nsyntax ok\n");
    assert_eq!(
        std::fs::read_to_string(dir.join("src/a.rs")).unwrap(),
        "struct S {\n    a: u32,\n    b: u32,\n}\n\nimpl S {\n    fn f(&self) -> u32 {\n        let x = 1;\n        let y = 2;\n        x + y\n    }\n}\n"
    );
}

#[test]
fn env_commands_never_print_values() {
    let dir = scratch("env");
    std::fs::write(dir.join(".env"), "# db\nDB_PASS=hunter2secret\nexport EMPTY=\nURL=\"http://x y\"\n").unwrap();
    std::fs::write(dir.join(".env.example"), "DB_PASS=hunter2secret\nNEW_ONLY=\n").unwrap();

    let (_, list, _) = run_in(&dir, &["env"], "", &[]);
    has(&list, ".env (3 keys)");
    has(&list, "  EMPTY (empty)");

    let (ok, out, err) = run_in(&dir, &["env", "set", "API_TOKEN", "--gen", "sha256"], "", &[]);
    assert!(ok, "{err}");
    has(&out, "API_TOKEN added in .env (random sha256, 64 chars; value not shown)");
    let (_, out, _) = run_in(&dir, &["env", "set", "API_TOKEN", "--gen", "uuid", "--if-missing"], "", &[]);
    assert!(out.contains("left unchanged"));
    let (ok, _, _) = run_in(&dir, &["env", "set", "EMPTY", "--stdin"], "from pipe\n", &[]);
    assert!(ok);
    let (ok, _, _) = run_in(&dir, &["env", "set", "COPIED", "--from", ".env:DB_PASS"], "", &[]);
    assert!(ok);
    let (ok, _, _) = run_in(&dir, &["env", "rename", "URL", "BASE_URL"], "", &[]);
    assert!(ok);
    let (ok, _, _) = run_in(&dir, &["env", "unset", "COPIED"], "", &[]);
    assert!(ok);

    let (_, check, _) = run_in(&dir, &["env", "check"], "", &[]);
    for out in [&list, &check] {
        assert!(!out.contains("hunter2") && !out.contains("http://") && !out.contains("from pipe"), "{out}");
    }
    has(&check, "DB_PASS    set:A  set:A");
    has(&check, "NEW_ONLY   missing  empty");

    let text = std::fs::read_to_string(dir.join(".env")).unwrap();
    assert!(text.contains("# db\nDB_PASS=hunter2secret\nexport EMPTY=\"from pipe\"\nBASE_URL=\"http://x y\"\nAPI_TOKEN="), "{text}");
    assert!(!text.contains("COPIED"));
    let token = text.lines().find_map(|l| l.strip_prefix("API_TOKEN=")).unwrap();
    assert!(token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn overview_lists_config_keys_without_values() {
    let dir = scratch("overview");
    std::fs::create_dir_all(dir.join(".github/workflows")).unwrap();
    std::fs::write(dir.join(".env"), "SECRET_KEY=topsecretvalue\nPORT=\n").unwrap();
    std::fs::write(dir.join(".github/workflows/ci.yml"), "name: CI\non:\n  push:\njobs:\n  build:\n    runs-on: ubuntu-latest\n  test:\n    steps: []\n").unwrap();
    std::fs::write(dir.join("tsconfig.json"), "{ // c\n \"compilerOptions\": {\"strict\": true, \"paths\": {\"@/*\": [\"src/*\"]}},\n}").unwrap();
    std::fs::write(dir.join("package.json"), r#"{"name":"demo","version":"1.0.0","scripts":{"dev":"vite"},"dependencies":{"react":"^19.0.0"}}"#).unwrap();
    std::fs::write(dir.join("app.ts"), "export const API_KEY = \"sk-live-123\";\nexport const MAX_TOKENS = 100;\n").unwrap();

    let (ok, out, err) = run_in(&dir, &["overview"], "", &[]);
    assert!(ok, "{err}");
    has(&out, "  .env: SECRET_KEY, PORT(empty)");
    has(&out, "  .github/workflows/ci.yml: name, on{push}, jobs{build, test}");
    has(&out, "  tsconfig.json: compilerOptions{strict, paths}");
    has(&out, "  package.json: demo 1.0.0");
    has(&out, "      dev: vite");
    has(&out, "    dependencies (1): react@19.0.0");
    assert!(!out.contains("topsecret") && !out.contains("ubuntu") && !out.contains("true"), "{out}");

    let (_, map, _) = run_in(&dir, &["map"], "", &[]);
    has(&map, "  1 const API_KEY = …");
    has(&map, "  2 const MAX_TOKENS = 100");
}

#[test]
fn live_feed_records_graph_commands_and_edits() {
    let dir = scratch("live");
    let cache = dir.join("cache");
    let proj = dir.join("proj");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
    std::fs::write(proj.join("src/lib.rs"), "mod a;\npub fn top() {}\n").unwrap();
    std::fs::write(proj.join("src/a.rs"), "pub fn f() {}\n").unwrap();
    let env = [("HUMLE_LIVE", "1"), ("XDG_CACHE_HOME", cache.to_str().unwrap()), ("HUMLE_AGENT", "tester")];

    assert!(run_in(&proj, &["show", "f"], "", &env).0);
    assert!(run_in(&proj, &["replace", "f"], "pub fn f() { top() }", &env).0);
    std::fs::write(proj.join("src/b.rs"), "pub fn g() {}\n").unwrap();
    assert!(run_in(&proj, &["outline", "src/lib.rs"], "", &env).0);

    let live: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(cache.join("humle/live.json")).unwrap()).unwrap();
    assert!(std::fs::symlink_metadata(cache.join("humle/live.json")).unwrap().file_type().is_symlink());
    let ids: Vec<&str> = live["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["src/a.rs", "src/b.rs", "src/lib.rs"]);
    assert_eq!(live["edges"][0]["source"], "src/lib.rs");
    assert_eq!(live["edges"][0]["target"], "src/a.rs");
    let acts: Vec<(&str, &serde_json::Value)> = live["activity"].as_array().unwrap().iter().map(|a| (a["cmd"].as_str().unwrap(), a)).collect();
    let cmds: Vec<&str> = acts.iter().map(|a| a.0).collect();
    assert_eq!(cmds, ["show", "replace", "fs", "outline"], "{live:#}");
    assert_eq!(acts[0].1["files"][0], "src/a.rs");
    assert_eq!(acts[0].1["agent"], "tester");
    assert_eq!(acts[1].1["edited"][0], "src/a.rs");
    assert_eq!(acts[2].1["added"][0], "src/b.rs");
    // tokens-saved inputs: show read a 14-byte file and printed more than that
    assert_eq!(acts[0].1["alternative"], 14);
    assert!(acts[0].1["printed"].as_u64().unwrap() > 0);
    assert!(acts[1].1["alternative"].as_u64().unwrap() >= 14);
}

#[test]
fn nested_ts_functions_are_found_but_kept_out_of_the_map() {
    let dir = scratch("inner");
    std::fs::write(
        dir.join("App.tsx"),
        "export function App() {\n  const onClick = (e: Event) => {\n    go(e);\n  };\n  function helper() {}\n  return <b onClick={onClick} />;\n}\n",
    )
    .unwrap();
    let (_, map, _) = run_in(&dir, &["map"], "", &[]);
    assert!(!map.contains("onClick"), "{map}");
    let (_, outline, _) = run_in(&dir, &["outline", "App.tsx"], "", &[]);
    has(&outline, "    2-4 const onClick = (e: Event) =>");
    has(&outline, "    5 function helper()");
    let (ok, show, err) = run_in(&dir, &["show", "App::onClick"], "", &[]);
    assert!(ok, "{err}");
    assert!(show.starts_with("== App.tsx:2-4 App::onClick (inner)"), "{show}");
}

#[test]
fn parallel_agents_do_not_lose_activity() {
    let dir = scratch("agents");
    let cache = dir.join("cache");
    let proj = dir.join("proj");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
    std::fs::write(proj.join("src/lib.rs"), "pub fn top() {}\n").unwrap();
    let cache_s = cache.to_str().unwrap().to_string();
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let (proj, cache_s) = (proj.clone(), cache_s.clone());
            std::thread::spawn(move || {
                let agent = format!("agent-{i}");
                run_in(&proj, &["show", "top"], "", &[("HUMLE_LIVE", "1"), ("XDG_CACHE_HOME", &cache_s), ("HUMLE_AGENT", &agent)])
            })
        })
        .collect();
    for h in handles {
        assert!(h.join().unwrap().0);
    }
    let live: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(cache.join("humle/live.json")).unwrap()).unwrap();
    let mut agents: Vec<&str> = live["activity"].as_array().unwrap().iter().map(|a| a["agent"].as_str().unwrap()).collect();
    agents.sort();
    assert_eq!(agents, (0..8).map(|i| format!("agent-{i}")).collect::<Vec<_>>());
}

#[test]
fn hooks_guard_env_and_nudge_big_reads_once() {
    let dir = scratch("hooks");
    let cache = dir.join("cache");
    std::fs::write(dir.join(".env"), "SECRET=hunter2\n").unwrap();
    std::fs::write(dir.join(".env.example"), "SECRET=\n").unwrap();
    let big: String = (0..400).map(|i| format!("fn f{i}() {{}}\n")).collect();
    std::fs::write(dir.join("big.rs"), big).unwrap();
    std::fs::write(dir.join("small.rs"), "fn a() {}\n").unwrap();
    let env = [("XDG_CACHE_HOME", cache.to_str().unwrap()), ("CLAUDE_CODE_SESSION_ID", "s1")];
    let call = |tool: &str, file: &str, extra: &str| {
        let input = format!(
            r#"{{"tool_name":"{tool}","session_id":"s1","cwd":"{}","tool_input":{{"file_path":"{file}"{extra}}}}}"#,
            dir.display()
        );
        let (ok, out, _) = run_in(&dir, &["hook", "pre-tool"], &input, &env);
        assert!(ok);
        out
    };
    let denied = |out: &str| out.contains("\"permissionDecision\":\"deny\"");
    let env_out = call("Read", ".env", "");
    assert!(denied(&env_out) && !env_out.contains("hunter2"));
    assert!(denied(&call("Grep", ".env", "")));
    assert!(!denied(&call("Read", ".env.example", "")));
    assert!(!denied(&call("Read", "small.rs", "")));
    assert!(!denied(&call("Read", "big.rs", r#","offset":1,"limit":50"#)));
    assert!(denied(&call("Read", "big.rs", "")), "first whole read of a big file is redirected");
    assert!(!denied(&call("Read", "big.rs", "")), "second one goes through");
    // garbage input never fails the hook
    let (ok, out, _) = run_in(&dir, &["hook", "pre-tool"], "not json", &env);
    assert!(ok && out.is_empty());
}

#[test]
fn agent_names_show_in_the_feed() {
    let dir = scratch("agentname");
    let cache = dir.join("cache");
    let proj = dir.join("proj");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
    std::fs::write(proj.join("src/lib.rs"), "pub fn top() {}\n").unwrap();
    let c = cache.to_str().unwrap();
    let env = [("HUMLE_LIVE", "1"), ("XDG_CACHE_HOME", c), ("CLAUDE_CODE_SESSION_ID", "abcdef123")];
    let (ok, out, _) = run_in(&proj, &["agent", "auth-review", "--task", "check refresh"], "", &env);
    assert!(ok && out.contains("registered as auth-review"));
    assert!(run_in(&proj, &["show", "top"], "", &env).0);
    // another session without a name falls back to claude-<id>
    let other = [("HUMLE_LIVE", "1"), ("XDG_CACHE_HOME", c), ("CLAUDE_CODE_SESSION_ID", "zzz999")];
    assert!(run_in(&proj, &["show", "top"], "", &other).0);
    // a hook-reported Read shows up too
    let input = format!(r#"{{"tool_name":"Read","cwd":"{}","tool_input":{{"file_path":"{}/src/lib.rs"}}}}"#, proj.display(), proj.display());
    assert!(run_in(&proj, &["hook", "post-tool"], &input, &env).0);
    let live: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(cache.join("humle/live.json")).unwrap()).unwrap();
    let acts: Vec<(String, String)> = live["activity"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["cmd"].as_str().unwrap().into(), a["agent"].as_str().unwrap().into()))
        .collect();
    assert_eq!(
        acts,
        [("agent", "auth-review"), ("show", "auth-review"), ("show", "claude-zzz999"), ("read", "auth-review")]
            .map(|(a, b)| (a.to_string(), b.to_string()))
    );
}

#[test]
fn hook_install_is_idempotent_and_keeps_other_settings() {
    let dir = scratch("install");
    std::fs::write(
        dir.join("settings.json"),
        r#"{"model":"x","hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo done"}]}]}}"#,
    )
    .unwrap();
    let env = [("CLAUDE_CONFIG_DIR", dir.to_str().unwrap())];
    assert!(run_in(&dir, &["hook", "install"], "", &env).0);
    assert!(run_in(&dir, &["hook", "install"], "", &env).0);
    let s: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(s["model"], "x");
    assert_eq!(s["hooks"]["Stop"][0]["hooks"][0]["command"], "echo done");
    assert_eq!(s["hooks"]["SessionStart"].as_array().unwrap().len(), 1);
    assert_eq!(s["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
    assert!(run_in(&dir, &["hook", "uninstall"], "", &env).0);
    let s: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    assert!(s["hooks"].get("SessionStart").is_none());
    assert_eq!(s["hooks"]["Stop"][0]["hooks"][0]["command"], "echo done");
}

#[test]
fn migrates_from_ccp() {
    let dir = scratch("migrate");
    std::fs::create_dir_all(dir.join("skills/ccp")).unwrap();
    std::fs::write(dir.join("skills/ccp/SKILL.md"), "old").unwrap();
    std::fs::write(
        dir.join("settings.json"),
        r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"/x/.cargo/bin/ccp hook session-start"}]}]}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("cache/ccp")).unwrap();
    std::fs::write(dir.join("cache/ccp/agents.json"), "{}").unwrap();
    let (c, x) = (dir.to_str().unwrap(), dir.join("cache"));
    let env = [("CLAUDE_CONFIG_DIR", c), ("XDG_CACHE_HOME", x.to_str().unwrap()), ("HUMLE_LIVE", "1")];
    let (ok, out, err) = run_in(&dir, &["setup"], "", &env);
    assert!(ok, "{err}");
    assert!(out.contains("removed the old ccp skill"), "{out}");
    assert!(dir.join("skills/humle/SKILL.md").is_file() && !dir.join("skills/ccp").exists());
    let s: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    let starts = s["hooks"]["SessionStart"].as_array().unwrap();
    assert_eq!(starts.len(), 1);
    assert!(starts[0]["hooks"][0]["command"].as_str().unwrap().ends_with("humle hook session-start"));
    // the cache moves on the first command that uses it
    assert!(run_in(&dir, &["agent", "--done"], "", &env).0);
    assert!(dir.join("cache/humle/agents.json").exists() && !dir.join("cache/ccp").exists());
    // `ccp` still works, with a note, except for hooks
    #[cfg(unix)]
    {
        let ccp = dir.join("ccp");
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_humle"), &ccp).unwrap();
        let out = Command::new(&ccp).arg("--version").output().unwrap();
        assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).starts_with("humle "));
        assert!(String::from_utf8_lossy(&out.stderr).contains("ccp is now humle"));
        let out = Command::new(&ccp).args(["hook", "post-tool"]).env("HUMLE_LIVE", "0").output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn ui_serves_page_feed_and_clear() {
    let dir = scratch("ui");
    let cache = dir.join("cache");
    let proj = dir.join("proj");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
    std::fs::write(proj.join("src/lib.rs"), "pub fn top() {}\n").unwrap();
    let c = cache.to_str().unwrap();
    assert!(run_in(&proj, &["show", "top"], "", &[("HUMLE_LIVE", "1"), ("XDG_CACHE_HOME", c)]).0);
    let port = 46000 + (std::process::id() % 1000) as u16;
    let mut child = Command::new(env!("CARGO_BIN_EXE_humle"))
        .args(["ui", "--port", &port.to_string()])
        .env("XDG_CACHE_HOME", &cache)
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let req = |raw: String| -> Option<String> {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
        s.write_all(raw.as_bytes()).ok()?;
        let mut out = String::new();
        s.read_to_string(&mut out).ok()?;
        Some(out)
    };
    let get = |path: &str| req(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n"));
    let mut page = None;
    for _ in 0..50 {
        page = get("/");
        if page.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let page = page.expect("server up");
    assert!(page.contains("text/html") && page.contains("webgpu"));
    let activity = |r: String| -> usize {
        let body = r.split("\r\n\r\n").nth(1).unwrap().to_string();
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["activity"].as_array().unwrap().len()
    };
    assert_eq!(activity(get("/humle-live.json?t=1").unwrap()), 1);
    // another site may not clear history
    let evil = req("POST /humle-clear HTTP/1.1\r\nOrigin: https://evil.example\r\n\r\n".into()).unwrap();
    assert!(!evil.starts_with("HTTP/1.1 200"));
    assert_eq!(activity(get("/humle-live.json").unwrap()), 1);
    let ok = req(format!("POST /humle-clear HTTP/1.1\r\nOrigin: http://localhost:{port}\r\n\r\n")).unwrap();
    assert!(ok.starts_with("HTTP/1.1 200"));
    assert_eq!(activity(get("/humle-live.json").unwrap()), 0);
    // and from the command line
    assert!(run_in(&proj, &["show", "top"], "", &[("HUMLE_LIVE", "1"), ("XDG_CACHE_HOME", c)]).0);
    let (ok, out, _) = run_in(&proj, &["clear"], "", &[("XDG_CACHE_HOME", c)]);
    assert!(ok && out.contains("cleared"));
    assert_eq!(activity(get("/humle-live.json").unwrap()), 0);
    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn show_and_refs_forgive_agent_style_queries() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ts");
    // file:Name, a file path, a directory
    let (ok, out, _) = run_in(&dir, &["show", "src/gen/Api.ts:Api"], "", &[]);
    assert!(ok, "{out}");
    let (ok, out, _) = run_in(&dir, &["show", "src/gen/Api.ts"], "", &[]);
    assert!(ok && out.contains("src/gen/Api.ts ("), "{out}");
    let (ok, out, _) = run_in(&dir, &["show", "src"], "", &[]);
    assert!(ok && out.starts_with("src is a directory"), "{out}");
    // a near miss suggests the real name
    let (ok, _, err) = run_in(&dir, &["refs", "mian"], "", &[]);
    assert!(!ok && err.contains("did you mean: main"), "{err}");
    // dotted text
    let (ok, out, _) = run_in(&dir, &["refs", "console.log"], "", &[]);
    assert!(ok || out.is_empty());
}

#[test]
fn subagent_registration_keeps_the_session_name() {
    let dir = scratch("subreg");
    let c = dir.join("cache");
    let c = c.to_str().unwrap();
    let main = [("XDG_CACHE_HOME", c), ("CLAUDE_CODE_SESSION_ID", "same")];
    assert!(run_in(&dir, &["agent", "lead"], "", &main).0);
    let sub = [("XDG_CACHE_HOME", c), ("CLAUDE_CODE_SESSION_ID", "same"), ("HUMLE_AGENT", "helper")];
    let (ok, out, _) = run_in(&dir, &["agent", "helper", "--task", "x"], "", &sub);
    assert!(ok && out.contains("task for helper"));
    let (_, out, _) = run_in(&dir, &["agent"], "", &main);
    assert_eq!(out.trim(), "lead");
}

#[test]
fn agents_finish_and_idle_ones_can_be_cleared() {
    let dir = scratch("agentdone");
    let cache = dir.join("cache");
    let proj = dir.join("proj");
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
    std::fs::write(proj.join("src/lib.rs"), "pub fn top() {}\n").unwrap();
    let c = cache.to_str().unwrap();
    let a = [("HUMLE_LIVE", "1"), ("XDG_CACHE_HOME", c), ("HUMLE_AGENT", "worker")];
    let b = [("HUMLE_LIVE", "1"), ("XDG_CACHE_HOME", c), ("HUMLE_AGENT", "other")];
    assert!(run_in(&proj, &["show", "top"], "", &a).0);
    assert!(run_in(&proj, &["show", "top"], "", &b).0);
    let (ok, out, _) = run_in(&proj, &["agent", "--done"], "", &a);
    assert!(ok && out.contains("worker is done"), "{out}");
    let feed = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(cache.join("humle/live.json")).unwrap()).unwrap()
    };
    let doc = feed();
    assert!(doc["done"]["worker"].is_u64());
    assert!(doc["done"].get("other").is_none());
    assert_eq!(doc["activity"].as_array().unwrap().last().unwrap()["agent"], "worker");
    // prune everything idle for 0 minutes: "other" goes, "worker" already went
    let (ok, out, _) = run_in(&proj, &["agent", "--prune", "--idle", "0"], "", &[("XDG_CACHE_HOME", c)]);
    assert!(ok && out.contains("other") && !out.contains("worker"), "{out}");
    assert!(feed()["done"]["other"].is_u64());
}

#[test]
fn show_and_refs_take_several_targets() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rs");
    let (ok, out, err) = run_in(&dir, &["show", "Client::new", "start"], "", &[]);
    assert!(ok, "{err}");
    let new = out.find("== src/net/client.rs:12-15 Client::new (method)").expect(&out);
    let start = out.find(" start (fn)").expect(&out);
    assert!(new < start, "{out}");
    // a failing target prints its error in place; the others still print
    let (ok, out, _) = run_in(&dir, &["show", "nosuch", "Client::new"], "", &[]);
    assert!(ok && out.starts_with("humle: no definition of `nosuch`") && out.contains("== src/net/client.rs:12-15"), "{out}");
    let (ok, _, err) = run_in(&dir, &["show", "nosuch", "nothere"], "", &[]);
    assert!(!ok && err.contains("`nosuch`") && err.contains("`nothere`"), "{err}");

    let (ok, out, err) = run_in(&dir, &["refs", "start", "helper"], "", &[]);
    assert!(ok, "{err}");
    assert!(out.starts_with("`start`: 1 refs in 1 file\n"), "{out}");
    has(&out, "`helper`: 3 refs in 3 files");
    // one target: the header is unchanged
    let (_, out, _) = run_in(&dir, &["refs", "start"], "", &[]);
    assert!(out.starts_with("1 refs in 1 file\n"), "{out}");
}

#[test]
fn replace_lists_sites_a_struct_change_breaks() {
    let dir = scratch("impact");
    std::fs::write(dir.join("a.rs"), "pub struct P {\n    pub x: u8,\n}\n").unwrap();
    std::fs::write(dir.join("b.rs"), "fn f() -> P {\n    P { x: 1 }\n}\nfn g() -> P {\n    P { x: 1, ..Default::default() }\n}\n").unwrap();
    let (ok, out, err) = run_in(&dir, &["replace", "P"], "pub struct P {\n    pub x: u8,\n    pub y: u8,\n}\n", &[]);
    assert!(ok, "{err}");
    has(&out, "may need updating: 1 struct literal of P (fields +y)");
    has(&out, "  b.rs:2  P { x: 1 }");
    assert!(!out.contains("b.rs:5"), "{out}");
}

#[test]
fn outline_is_capped_with_a_footer() {
    let out = humle(&["outline", "rs", "--limit", "3"]);
    assert_eq!(out.lines().count(), 4, "{out}");
    assert!(out.lines().last().unwrap().starts_with("… ") && out.ends_with("more lines (use --limit 0)\n"), "{out}");
}

#[test]
fn c_map_outline_show_refs_and_deps() {
    let out = humle(&["map", "c"]);
    has(&out, "c/include/list.h (26L)");
    has(&out, "  7 #define LIST_LEN(l) ((l)->len)");
    has(&out, "  15 typedef struct { … } List");
    has(&out, "  5 static struct node *new_node(int value)");
    assert!(!out.contains("LIST_H"), "header guard is not a macro worth listing:\n{out}");
    assert!(!humle(&["map", "c", "--pub"]).contains("new_node"));

    let out = humle(&["outline", "c/include/list.h"]);
    has(&out, "  10-13 struct node");
    has(&out, "    // A singly linked list node.");
    has(&out, "    12 struct node *next");
    has(&out, "    // Appends a value; returns the new length.");

    // the prototype and the definition
    let out = humle(&["show", "list_push", "--in", "c"]);
    assert!(out.contains("== c/include/list.h:22-23 list_push (fn)") && out.contains("== c/src/list.c:12-17 list_push (fn)"), "{out}");
    let out = humle(&["refs", "List", "--in", "c"]);
    has(&out, "  18 def: } List;");
    let out = humle(&["deps", "c/src/main.c"]);
    has(&out, "  c/include/list.h {*}");
    has(&out, "  c/src/util.h {*}");
    assert!(!out.contains("stdio"), "{out}");
}

#[test]
fn cpp_classes_namespaces_and_out_of_class_methods() {
    let out = humle(&["outline", "cpp/src/shape.h"]);
    has(&out, "  4-33 namespace geo");
    has(&out, "    18-26 class Circle : public Shape");
    has(&out, "      21 double area() const override");
    has(&out, "      25 double r_");
    has(&out, "    28-31 template <typename T> T square(T x)");

    // `Circle::area` is declared in the header and defined in the .cpp
    let out = humle(&["show", "shape.cpp:Circle::area", "--in", "cpp"]);
    assert_eq!(out, "== cpp/src/shape.cpp:9-12 geo::Circle::area (method)\n// Pi r squared.\ndouble Circle::area() const {\n    return 3.14159 * square(r_);\n}\n");
    // the class, not its constructors
    let out = humle(&["show", "Circle", "--in", "cpp"]);
    assert!(out.starts_with("== cpp/src/shape.h:18-26 geo::Circle (class)\n"), "{out}");
    let out = humle(&["refs", "area", "--in", "cpp"]);
    has(&out, "  10 def: double Circle::area() const {");
    let out = humle(&["deps", "cpp/src/main.cpp"]);
    has(&out, "  cpp/src/shape.h {*}");
}

#[test]
fn c_edits_keep_syntax_and_list_broken_initializers() {
    let dir = scratch("cedit");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("Makefile"), "all:\n").unwrap();
    std::fs::write(dir.join("src/p.h"), "struct P {\n    int x;\n};\n\nenum E { A, B };\n").unwrap();
    std::fs::write(dir.join("src/p.c"), "#include \"p.h\"\n\nint f(void) {\n    struct P p = {1, 2};\n    return p.x;\n}\n").unwrap();
    std::fs::write(dir.join("src/p.cpp"), "int g() {\n    return 1;\n}\n").unwrap();
    let script = "@ P end\nint y;\n@ E end\nC\n@ p.c:f before \"return p.x\"\np.x++;\n@ p.cpp:g start\nint z = 0;\n";
    let (ok, out, err) = run_in(&dir, &["edit"], script, &[]);
    assert!(ok, "{err}");
    assert!(out.contains("syntax ok"), "{out}");
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
    assert_eq!(read("src/p.h"), "struct P {\n    int x;\n    int y;\n};\n\nenum E { A, B,\n    C\n};\n");
    assert!(read("src/p.c").contains("    p.x++;\n    return p.x;"));
    assert_eq!(read("src/p.cpp"), "int g() {\n    int z = 0;\n    return 1;\n}\n");

    // a field removed: the positional initializer no longer fits
    let (ok, out, err) = run_in(&dir, &["replace", "P"], "struct P {\n    int y;\n};\n", &[]);
    assert!(ok, "{err}");
    has(&out, "may need updating: 1 initializer of P (fields -x)");
    has(&out, "  src/p.c:4  struct P p = {1, 2};");

    // broken code is refused
    let (ok, _, err) = run_in(&dir, &["replace", "g"], "int g( {\n", &[]);
    assert!(!ok && err.contains("would not parse"), "{err}");
}

#[test]
fn check_runs_a_c_compiler_on_c_projects() {
    let have = |b: &str| Command::new(b).arg("--version").output().is_ok_and(|o| o.status.success());
    if !have("clang") && !have("gcc") {
        return; // no compiler on this machine
    }
    let dir = scratch("ccheck");
    std::fs::write(dir.join("Makefile"), "all:\n").unwrap();
    std::fs::write(dir.join("a.c"), "int f(void) {\n    return missing;\n}\n").unwrap();
    let (_, out, err) = run_in(&dir, &["check"], "", &[]);
    assert!(out.contains("1 error") && out.contains("a.c:2:12 ") && out.contains("    | return missing;"), "{out}{err}");
}

#[test]
fn csharp_map_outline_show_and_refs() {
    let out = humle(&["map", "cs"]);
    has(&out, "  1 namespace Acme.Models");
    has(&out, "  6 public record User(string Name, int Age = 0)");
    has(&out, "    16 T? Find(string name)");
    has(&out, "  4 namespace Acme.Services");
    has(&out, "  10 public partial class UserService : IRepo<User>");
    has(&out, "    16 public string Label { get; set; } = \"users\"");
    has(&out, "    18 public UserService(string label)");
    has(&out, "      39 public int Total { get; init; }");
    has(&out, "  43 public partial class UserService");
    assert!(!out.contains("_users = new()"), "fields stay out of the map:\n{out}");
    assert!(!humle(&["map", "--pub", "cs"]).contains("Score"));

    let out = humle(&["outline", "cs/src/Services/UserService.cs"]);
    has(&out, "    // Keeps users in memory.");
    has(&out, "    12 private readonly Dictionary<string, User> _users = new()");
    has(&out, "    24-27 public User? Find(string name)");

    let out = humle(&["show", "UserService.Find", "Stats"]);
    assert!(out.contains("== cs/src/Services/UserService.cs:23-27 UserService::Find (method)\n        /// <summary>Looks a user up by name.</summary>"), "{out}");
    assert!(out.contains("UserService::Stats (class)"), "{out}");
    let out = humle(&["show", "cs/src/Services/UserService.cs:10"]);
    assert!(out.contains("[Serializable]") && out.contains("UserService (class)"), "{out}");

    let out = humle(&["refs", "User", "--in", "cs"]);
    has(&out, "  6 def: public record User(string Name, int Age = 0);");
    has(&out, "  11: svc.Save(new User(\"ada\", 36));");
}

#[test]
fn csharp_deps_through_namespaces() {
    let out = humle(&["deps", "--root", "cs"]);
    has(&out, "  src/Program.cs -> src/Models/User.cs, src/Services/UserService.cs");
    has(&out, "  src/Services/UserService.cs -> src/Models/User.cs");
}

#[test]
fn csharp_edits_and_impact() {
    let dir = scratch("cs");
    let models = "namespace App;\n\npublic record Point(int X, int Y);\n\npublic enum Color\n{\n    Red,\n    Green\n}\n";
    let main = "namespace App;\n\nclass Main\n{\n    static int Sum(int a, int b) => a + b;\n\n    void Run()\n    {\n        var p = new Point(1, 2);\n        Sum(p.X, p.Y);\n    }\n}\n";
    std::fs::write(dir.join("Models.cs"), models).unwrap();
    std::fs::write(dir.join("Main.cs"), main).unwrap();

    let script = "@ Color end\nBlue\n@ Main.Run end\nvar c = Color.Blue;\n@ Point sub \"int Y\" \"int Y, int Z\"\n@ Main.Sum sub \"int b\" \"int b, int c\"\n";
    let (ok, out, err) = run_in(&dir, &["edit"], script, &[]);
    assert!(ok, "{err}");
    assert!(out.contains("may need updating: 1 construction of Point (fields +Z)") && out.contains("Main.cs:9"), "{out}");
    assert!(out.contains("call of Main::Sum ((a, b) -> (a, b, c))") && out.contains("Main.cs:10"), "{out}");
    let models = std::fs::read_to_string(dir.join("Models.cs")).unwrap();
    assert!(models.contains("    Green,\n    Blue\n}"), "{models}");
    assert!(std::fs::read_to_string(dir.join("Main.cs")).unwrap().contains("        Sum(p.X, p.Y);\n        var c = Color.Blue;\n    }"));

    let (ok, _, err) = run_in(&dir, &["replace", "Main.Sum"], "    static int Sum(int a {", &[]);
    assert!(!ok && err.contains("refused"), "{err}");
}

#[test]
fn java_map_outline_show_refs() {
    let map = humle(&["map", "java"]);
    has(&map, "  6 public class User");
    has(&map, "    17 public String toString()");
    has(&map, "      28 ADMIN");
    has(&map, "  4 public record Point(int x, int y)");
    has(&map, "  6 public @interface Audited");
    has(&map, "    8 String value() default \"\"");
    let pubs = humle(&["map", "--pub", "java"]);
    assert!(!pubs.contains("static class Cache") && pubs.contains("double area()"), "{pubs}");
    let out = humle(&["outline", "java/src/main/java/com/example/model/User.java"]);
    has(&out, "    8 private final String name");
    has(&out, "      // Creates a user.");
    // `User` is the class, `User::User` its constructor.
    let show = humle(&["show", "User", "--in", "java"]);
    assert!(show.starts_with("== java/src/main/java/com/example/model/User.java:5-41 User (class)"), "{show}");
    let show = humle(&["show", "User::User", "User.toString", "--in", "java"]);
    assert!(show.contains("User::User (ctor)") && show.contains("    @Override\n    public String toString()"), "{show}");
    let refs = humle(&["refs", "roles", "--in", "java"]);
    assert!(refs.starts_with("1 refs in 1 file"), "{refs}");
}

#[test]
fn deps_java_imports_wildcards_and_same_package() {
    let out = humle(&["deps", "--root", "java"]);
    has(&out, "  src/main/java/com/example/App.java -> src/main/java/com/example/model/Point.java, src/main/java/com/example/model/User.java, src/main/java/com/example/util/Strings.java");
    has(&out, "  src/main/java/com/example/util/Strings.java -> src/main/java/com/example/model/User.java");
}

#[test]
fn java_edit_and_impact() {
    let dir = scratch("java");
    let src = dir.join("src/main/java/p");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(dir.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(src.join("A.java"), "package p;\n\npublic class A {\n    public enum E { X, Y }\n\n    public int f(int a) {\n        return a;\n    }\n}\n").unwrap();
    std::fs::write(src.join("B.java"), "package p;\n\nclass B {\n    int g(A a) {\n        return a.f(1);\n    }\n}\n").unwrap();
    let script = "@ A end\nint h() { return 0; }\n@ A::E end\nZ\n@ A::f before \"return a\"\na++;\n";
    let (ok, _, err) = run_in(&dir, &["edit"], script, &[]);
    assert!(ok, "{err}");
    let a = std::fs::read_to_string(src.join("A.java")).unwrap();
    assert!(a.contains("        a++;\n        return a;") && a.contains("X, Y,\n        Z\n    }") && a.ends_with("    int h() { return 0; }\n}\n"), "{a}");
    let (ok, out, err) = run_in(&dir, &["replace", "A::f"], "    public int f(int a, int b) {\n        return a + b;\n    }\n", &[]);
    assert!(ok, "{err}");
    assert!(out.contains("may need updating: 1 call of A::f ((a) -> (a, b))") && out.contains("B.java:5"), "{out}");
}

#[test]
fn python_fields_decorators_async_and_relative_imports() {
    let out = humle(&["outline", "py/pkg/shapes.py"]);
    has(&out, "  7-24 @dataclass(frozen=True) class Box");
    has(&out, "    11 width: int");
    has(&out, "    14 KIND = \"box\"");
    has(&out, "    16-18 @property def area(self) -> int");
    has(&out, "    20-24 async def owner(self) -> User");
    has(&out, "      21-22 def pick()");
    has(&out, "    29 self.size = size");
    let map = humle(&["map", "py/pkg/shapes.py"]);
    assert!(!map.contains("width") && !map.contains("pick"), "fields and inner functions stay out of the map:\n{map}");
    let show = humle(&["show", "Box.width", "Plain.size", "--in", "py"]);
    assert!(show.contains("Box::width (field)") && show.contains("Plain::size (field)"), "{show}");
    let deps = humle(&["deps", "py/pkg/shapes.py"]);
    has(&deps, "  py/pkg/models.py {*, User}");
}

#[test]
fn python_edit_end_of_the_only_method_of_the_last_class() {
    let dir = scratch("py-last");
    std::fs::write(dir.join("t.py"), "class P:\n    def __init__(self):\n        x = 1\n").unwrap();
    let (ok, _, err) = run_in(&dir, &["edit"], "@ P::__init__ end\nself.y = 2\n", &[]);
    assert!(ok, "{err}");
    assert_eq!(std::fs::read_to_string(dir.join("t.py")).unwrap(), "class P:\n    def __init__(self):\n        x = 1\n        self.y = 2\n");
}

#[test]
fn go_map_outline_show_refs() {
    let map = humle(&["map", "go"]);
    has(&map, "go/models/user.go (28L)");
    has(&map, "  1 package models");
    has(&map, "  6 type User struct");
    has(&map, "  13 type ID = string");
    has(&map, "  16 const MaxAge = 150");
    has(&map, "  7 const Guest");
    has(&map, "  26 func (u *User) Greet() string");
    has(&map, "  6 type Store interface");
    has(&map, "    8 Put(u *models.User) error");
    assert!(!humle(&["map", "--pub", "go"]).contains("defaultName"));

    let out = humle(&["outline", "go/models/user.go"]);
    has(&out, "  6-10 type User struct");
    has(&out, "    // User is a customer.");
    has(&out, "    9 Email string `json:\"email\"`");

    let out = humle(&["show", "User.Greet", "Role::String", "Store.Put", "--in", "go"]);
    assert!(out.contains("== go/models/user.go:25-28 User::Greet (method)\n// Greet says hello.\nfunc (u *User) Greet() string {"), "{out}");
    assert!(out.contains("go/models/role.go:10-15 Role::String (method)"), "{out}");
    assert!(out.contains("Store::Put (method)\n\tPut(u *models.User) error"), "{out}");

    let out = humle(&["refs", "NewUser", "--in", "go"]);
    has(&out, "  21 def: func NewUser(name string, age int) *User {");
    has(&out, "  12: u := m.NewUser(\"ada\", 36)");
}

#[test]
fn go_deps_through_go_mod() {
    let out = humle(&["deps", "--root", "go"]);
    has(&out, "  main.go -> internal/store/store.go, models/role.go, models/user.go");
    has(&out, "  internal/store/store.go -> models/role.go, models/user.go");
    let (_, out, _) = run_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/go"), &["deps", "main.go"], "", &[]);
    has(&out, "  models/user.go {NewUser, Admin}");
    let (_, out, _) = run_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/go"), &["overview"], "", &[]);
    has(&out, "  go.mod: module example.com/shop (go 1.22)");
    has(&out, "    indirect (1): golang.org/x/sys@v0.20.0");
}

#[test]
fn go_edits_and_impact() {
    let dir = scratch("go");
    std::fs::write(dir.join("go.mod"), "module ex.com/app\n\ngo 1.22\n").unwrap();
    let models = "package main\n\ntype Point struct {\n\tX, Y int\n}\n\nfunc Sum(a, b int) int {\n\treturn a + b\n}\n";
    let main = "package main\n\nfunc main() {\n\tp := Point{1, 2}\n\tq := &Point{X: 1}\n\t_ = Sum(p.X, q.Y)\n}\n";
    std::fs::write(dir.join("models.go"), models).unwrap();
    std::fs::write(dir.join("main.go"), main).unwrap();

    let script = "@ Point end\nZ int\n@ Sum sub \"a, b int\" \"a, b, c int\"\n@ main end\n_ = p\n";
    let (ok, out, err) = run_in(&dir, &["edit"], script, &[]);
    assert!(ok, "{err}");
    assert!(out.contains("may need updating: 1 composite literal of Point (fields +Z)") && out.contains("main.go:4"), "{out}");
    assert!(out.contains("call of Sum ((a, b) -> (a, b, c))") && out.contains("main.go:6"), "{out}");
    assert!(std::fs::read_to_string(dir.join("models.go")).unwrap().contains("\tX, Y int\n\tZ int\n}"));
    assert!(std::fs::read_to_string(dir.join("main.go")).unwrap().contains("\t_ = Sum(p.X, q.Y)\n\t_ = p\n}"));

    let (ok, _, err) = run_in(&dir, &["replace", "Sum"], "func Sum(a int {\n", &[]);
    assert!(!ok && err.contains("refused"), "{err}");
    let (ok, _, err) = run_in(&dir, &["insert", "--after", "Sum"], "\nfunc Twice(a int) int { return 2 * a }\n", &[]);
    assert!(ok, "{err}");
    let (_, out, _) = run_in(&dir, &["show", "Twice"], "", &[]);
    assert!(out.contains("func Twice(a int) int"), "{out}");
}

#[test]
fn php_map_outline_show_and_refs() {
    let out = humle(&["map", "php"]);
    has(&out, "  5 namespace App\\Models");
    has(&out, "  10 final class User implements HasName");
    has(&out, "    20 public function __construct(public readonly int $id, private string $name, public Status $status = Status::Active)");
    has(&out, "  5 trait Greets");
    has(&out, "  5 enum Status: string");
    has(&out, "  4 function format_user(string $name, int $id = 0): string");
    assert!(!out.contains("$email"), "properties stay out of the map:\n{out}");
    assert!(!humle(&["map", "--pub", "php"]).contains("function check"));

    let out = humle(&["outline", "php/src/Models/User.php"]);
    has(&out, "  10-43 final class User implements HasName");
    has(&out, "    // A registered user.");
    has(&out, "    14 public const ROLE_ADMIN = 'admin'");
    has(&out, "    15 private const API_SECRET = …");
    has(&out, "    18 protected ?string $email = null");
    has(&out, "    21 public readonly int $id");
    has(&out, "      // The display name.");
    let out = humle(&["outline", "php/src/Models/Status.php"]);
    has(&out, "    7 case Active = 'active'");

    let out = humle(&["show", "User::rename", "User.id", "format_user", "--in", "php"]);
    assert!(out.contains("== php/src/Models/User.php:34-37 User::rename (method)\n    public function rename(string $name, bool $notify = false): void\n"), "{out}");
    assert!(out.contains("User::id (field)\n        public readonly int $id"), "{out}");
    assert!(out.contains("php/src/helpers.php:3-7 format_user (fn)\n/** Format a user for display. */"), "{out}");

    let out = humle(&["refs", "Status", "--in", "php"]);
    has(&out, "  5 def: enum Status: string");
    has(&out, "  25: $user->status = Status::Banned;");
}

#[test]
fn php_deps_psr4_requires_and_composer_overview() {
    let out = humle(&["deps", "--root", "php"]);
    has(&out, "  index.php -> src/Services/UserService.php, src/helpers.php");
    has(&out, "  src/Models/User.php -> src/Models/Greets.php, src/Models/HasName.php, src/Models/Status.php");
    has(&out, "  src/Services/UserService.php -> src/Models/HasName.php, src/Models/Status.php, src/Models/User.php, src/helpers.php");
    let out = humle(&["deps", "php/src/helpers.php"]);
    has(&out, "  php/index.php {format_user}");

    let dir = scratch("php-overview");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/php/composer.json"), dir.join("composer.json")).unwrap();
    let (ok, out, err) = run_in(&dir, &["overview"], "", &[]);
    assert!(ok, "{err}");
    has(&out, "  composer.json: acme/users [project] (php ^8.1)");
    has(&out, "    require (1): monolog/monolog@3.0");
    has(&out, "    autoload psr-4: App\\ -> src/");
}

#[test]
fn php_edits_and_impact() {
    let dir = scratch("php");
    let lib = "<?php\n\nnamespace App;\n\nclass Point\n{\n    public function __construct(public int $x, public int $y) {}\n\n    public function move(int $dx): void\n    {\n        $this->x += $dx;\n    }\n}\n\nfunction total(int $a, int $b): int\n{\n    return $a + $b;\n}\n";
    let main = "<?php\n\nuse App\\Point;\nuse function App\\total;\n\n$p = new Point(1, 2);\n$p->move(3);\necho total($p->x, $p->y);\n";
    std::fs::write(dir.join("Lib.php"), lib).unwrap();
    std::fs::write(dir.join("main.php"), main).unwrap();

    let script = "@ Point::move end\n$this->y += 1;\n@ Point::__construct sub \"public int $y\" \"public int $y, public int $z\"\n@ total sub \"int $b\" \"int $b, int $c = 0\"\n@ Point::move sub \"int $dx\" \"int $dx, int $dy\"\n";
    let (ok, out, err) = run_in(&dir, &["edit"], script, &[]);
    assert!(ok, "{err}");
    assert!(out.contains("1 call of Point::constructor ((x, y) -> (x, y, z))") && out.contains("main.php:6"), "{out}");
    assert!(out.contains("1 call of Point::move ((dx) -> (dx, dy))") && out.contains("main.php:7"), "{out}");
    assert!(!out.contains("total"), "a defaulted parameter breaks no call:\n{out}");
    let lib = std::fs::read_to_string(dir.join("Lib.php")).unwrap();
    assert!(lib.contains("        $this->x += $dx;\n        $this->y += 1;\n    }"), "{lib}");

    let (ok, _, err) = run_in(&dir, &["replace", "total"], "function total(int $a {", &[]);
    assert!(!ok && err.contains("refused"), "{err}");
    let twice = "function twice(int $a): int\n{\n    return total($a, $a);\n}\n";
    let (ok, _, err) = run_in(&dir, &["insert", "--after", "total"], twice, &[]);
    assert!(ok, "{err}");
    assert!(std::fs::read_to_string(dir.join("Lib.php")).unwrap().ends_with("}\n\nfunction twice(int $a): int\n{\n    return total($a, $a);\n}\n"));
}

#[test]
fn ruby_map_outline_show_and_refs() {
    let out = humle(&["map", "ruby"]);
    has(&out, "    7 class Cart");
    has(&out, "      13 class << self");
    has(&out, "        15 def anonymous");
    has(&out, "      27 def add(name, price = 0, *tags, qty: 1)");
    has(&out, "      38 def self.merge(a, b)");
    has(&out, "    5 Item = Struct.new(:name, :price)");
    assert!(out.contains("def audit") && !humle(&["map", "--pub", "ruby"]).contains("def audit"), "{out}");

    let out = humle(&["outline", "ruby/lib/shop/cart.rb"]);
    has(&out, "      8 attr_reader :customer, :items");
    has(&out, "      9 attr_accessor :coupon");
    has(&out, "      11 MAX_ITEMS = 50");
    has(&out, "        // Adds an item; returns self.");
    let out = humle(&["outline", "ruby/lib/shop.rb"]);
    has(&out, "    9 API_TOKEN = …");

    let out = humle(&["show", "Cart#add", "Shop.open", "Cart::anonymous", "--in", "ruby"]);
    assert!(out.contains("== ruby/lib/shop/cart.rb:26-30 Shop::Cart::add (method)\n    # Adds an item; returns self."), "{out}");
    assert!(out.contains("Shop::open (method)\n  # Builds a cart for a customer.\n  def self.open(customer)"), "{out}");
    assert!(out.contains("Shop::Cart::self::anonymous (method)"), "{out}");
    let out = humle(&["show", "Item", "--in", "ruby"]);
    assert!(out.contains("Shop::Item (struct)") && out.contains("def to_s"), "{out}");

    let out = humle(&["refs", "Cart", "--in", "ruby"]);
    has(&out, "  7 def: class Cart");
    has(&out, "  5: Shop::Cart.merge(cart, Shop::Cart.anonymous)");
}

#[test]
fn ruby_deps_and_overview() {
    let out = humle(&["deps", "--root", "ruby"]);
    has(&out, "  Rakefile -> lib/shop.rb");
    has(&out, "  lib/shop.rb -> lib/shop/cart.rb, lib/shop/item.rb");
    has(&out, "  lib/shop/cart.rb -> lib/shop/item.rb");
    has(&out, "  test/cart_test.rb -> lib/shop.rb");
    let out = humle(&["overview", "ruby"]);
    has(&out, "  Gemfile: 3 gems, gemspec");
    has(&out, "    [development, test] minitest ~> 5.0, rubocop");
    has(&out, "  shop.gemspec: shop 0.1.0 ruby >= 3.1");
    has(&out, "    deps (1): bigdecimal ~> 3.1");
}

#[test]
fn ruby_edits_impact_and_check() {
    let dir = scratch("ruby");
    let lib = "class Box\n  def initialize(w, h = 1)\n    @w = w\n  end\n\n  def area\n    @w\n  rescue StandardError\n    0\n  end\n\n  def self.make(n, scale: 1)\n    new(n)\n  end\nend\n";
    std::fs::write(dir.join("box.rb"), lib).unwrap();
    std::fs::write(dir.join("main.rb"), "require_relative \"box\"\n\nb = Box.new(2)\nBox.make(3, scale: 2)\nb.area\n").unwrap();
    std::fs::write(dir.join("Gemfile"), "source \"https://rubygems.org\"\n").unwrap();

    let script = "@ Box end\ndef volume\n  0\nend\n@ Box.area end\nlog\n@ Box#initialize sub \"h = 1\" \"h\"\n@ Box.make sub \"scale: 1\" \"zoom: 1\"\n";
    let (ok, out, err) = run_in(&dir, &["edit"], script, &[]);
    assert!(ok, "{err}");
    assert!(out.contains("1 call of Box::initialize ((w, h) -> (w, h))") && out.contains("main.rb:3"), "{out}");
    assert!(out.contains("call of Box::make ((n, scale) -> (n, zoom))") && out.contains("main.rb:4"), "{out}");
    let text = std::fs::read_to_string(dir.join("box.rb")).unwrap();
    assert!(text.contains("    @w\n    log\n  rescue"), "{text}");
    assert!(text.contains("    new(n)\n  end\n  def volume\n    0\n  end\nend\n"), "{text}");

    let (ok, _, err) = run_in(&dir, &["replace", "Box.area"], "  def area(\n", &[]);
    assert!(!ok && err.contains("refused"), "{err}");

    if Command::new("ruby").arg("-v").output().is_ok_and(|o| o.status.success()) {
        std::fs::write(dir.join("warn.rb"), "def f\n  x = 1\nend\n").unwrap();
        let (_, out, err) = run_in(&dir, &["check", "--tool", "ruby", "--warnings"], "", &[]);
        assert!(out.contains("ruby -wc: 2 warnings") && out.contains("warn.rb:2:1 warning assigned but unused variable - x"), "{out}{err}");
        std::fs::write(dir.join("bad.rb"), "class A\n  def g(\nend\n").unwrap();
        let (_, out, err) = run_in(&dir, &["check", "--tool", "ruby"], "", &[]);
        assert!(out.contains("error") && out.contains("bad.rb:") && out.contains("SyntaxError"), "{out}{err}");
    }
}

#[test]
fn zig_map_outline_show_and_refs() {
    let map = humle(&["map", "zig"]);
    has(&map, "  4 pub const Point = struct");
    has(&map, "    11 pub fn add(self: Point, other: Point) Point");
    has(&map, "  25 pub const Color = enum(u8)");
    has(&map, "    43 pub fn len(self: Self) usize");
    has(&map, "  52 test \"add points\"");
    has(&map, "  5 .dependencies = .{…}");
    let pubs = humle(&["map", "--pub", "zig"]);
    assert!(!pubs.contains("fn norm") && !pubs.contains("max_points") && pubs.contains("pub var counter"), "{pubs}");

    let out = humle(&["outline", "zig/src/geometry.zig"]);
    has(&out, "  4-18 pub const Point = struct");
    has(&out, "    // A point on the plane.");
    has(&out, "    6 y: i32 = 0");
    has(&out, "    22 square: u32");
    has(&out, "    35 OutOfBounds");

    let show = humle(&["show", "Point.add", "List.len", "--in", "zig"]);
    assert!(show.contains("== zig/src/geometry.zig:10-13 Point::add (method)\n    /// Adds two points."), "{show}");
    assert!(show.contains("List::len (method)"), "{show}");

    let refs = humle(&["refs", "scale", "--in", "zig"]);
    has(&refs, "  12 def: fn scale(v: i32, k: i32) i32 {");
    has(&refs, "  9: zap.start(scale(b.x, 2));");
}

#[test]
fn zig_deps_and_overview() {
    let out = humle(&["deps", "--root", "zig"]);
    has(&out, "  src/main.zig -> build.zig.zon, src/geometry.zig");
    let out = humle(&["deps", "zig/src/geometry.zig"]);
    has(&out, "  zig/src/main.zig {Point, Color}");
    let out = humle(&["deps", "zig/build.zig.zon"]);
    has(&out, "  zig/src/main.zig {zap}");
    let out = humle(&["overview", "zig"]);
    has(&out, "  build.zig.zon: shapes 0.2.0 (zig >= 0.14.0)");
    has(&out, "    dependencies (2): zap (https://example.com/zap-0.9.tar.gz), clap (deps/clap)");
}

#[test]
fn zig_edits_and_impact() {
    let dir = scratch("zig");
    let geo = "pub const Color = enum {\n    red,\n    green,\n};\n\npub const P = struct {\n    x: i32,\n\n    pub fn add(self: P, o: P) P {\n        return .{ .x = self.x + o.x };\n    }\n};\n";
    let main = "const g = @import(\"geo.zig\");\n\ntest \"sum\" {\n    const p = g.P{ .x = 1 };\n    _ = p.add(p);\n}\n";
    std::fs::write(dir.join("geo.zig"), geo).unwrap();
    std::fs::write(dir.join("main.zig"), main).unwrap();

    let script = "@ Color end\nblue,\n@ P end\n\npub fn neg(self: P) P {\n    return .{ .x = -self.x };\n}\n@ P.add sub \"o: P\" \"o: P, k: i32\"\n@ main.zig:3 end\n_ = p.neg();\n";
    let (ok, out, err) = run_in(&dir, &["edit"], script, &[]);
    assert!(ok, "{err}");
    assert!(out.contains("call of P::add ((o) -> (o, k))") && out.contains("main.zig:5"), "{out}");
    let geo = std::fs::read_to_string(dir.join("geo.zig")).unwrap();
    assert!(geo.contains("    green,\n    blue,\n};") && geo.contains("    }\n\n    pub fn neg(self: P) P {\n        return .{ .x = -self.x };\n    }\n};"), "{geo}");
    assert!(std::fs::read_to_string(dir.join("main.zig")).unwrap().contains("    _ = p.add(p);\n    _ = p.neg();\n}"));

    let (ok, _, err) = run_in(&dir, &["replace", "P.add"], "    pub fn add(self: P {", &[]);
    assert!(!ok && err.contains("refused"), "{err}");
}

#[test]
fn plan_board_new_take_done_next() {
    let dir = scratch("plan");
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    let me = [("HUMLE_AGENT", "core")];
    let (ok, out, err) = run_in(&dir, &["plan", "new", "login rewrite"], "- parse tokens\n- [ ] left panel\n", &me);
    assert!(ok, "{err}");
    assert_eq!(out, "login rewrite (0/2 done)\n## Plan\n#1 [ ] parse tokens\n#2 [ ] left panel\n");
    let (ok, _, err) = run_in(&dir, &["plan", "new", "again"], "x\n", &me);
    assert!(!ok && err.contains("open items"), "{err}");

    let (_, out, _) = run_in(&dir, &["plan", "add", "refs misses macros", "--bug"], "", &[("HUMLE_AGENT", "tester")]);
    assert_eq!(out, "added #3\n");
    let (_, out, _) = run_in(&dir, &["plan", "take", "1"], "", &me);
    assert_eq!(out, "#1 [~] parse tokens @core\n");
    let (ok, _, err) = run_in(&dir, &["plan", "take", "1"], "", &[("HUMLE_AGENT", "ui")]);
    assert!(!ok && err.contains("taken by core"), "{err}");
    let (_, out, _) = run_in(&dir, &["plan", "done", "1", "--note", "merged in a1b2c3"], "", &me);
    assert!(out.starts_with("#1 [x] parse tokens @core — merged in a1b2c3\nnext open: #2 left panel\nfresh context: "), "{out}");
    let (_, out, _) = run_in(&dir, &["plan", "next"], "", &[("HUMLE_AGENT", "ui")]);
    assert_eq!(out, "#2 [~] left panel @ui\n");
    let (_, out, _) = run_in(&dir, &["plan", "next"], "", &me);
    assert_eq!(out, "#3 [~] refs misses macros @core (by tester)\n");
    let (_, out, _) = run_in(&dir, &["plan", "next"], "", &me);
    assert_eq!(out, "nothing open\n");
    assert_eq!(
        std::fs::read_to_string(dir.join("plan.hml")).unwrap(),
        "# login rewrite\n\n## Plan\n- [x] #1 parse tokens @core — merged in a1b2c3\n- [~] #2 left panel @ui\n\n## Bugs\n- [~] #3 refs misses macros @core (by tester)\n"
    );
    assert!(!dir.join("plan.hml.lock").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
