//! Claude Code hooks and agent names.
//!
//! - `humle hook session-start`: starts the live view (if nothing listens on its
//!   port) and tells Claude that humle is there and how to name itself.
//! - `humle hook pre-tool`: refuses to Read/Grep .env files (values are secret)
//!   and, once per file and session, turns a whole-file Read of a large source
//!   file back to `humle outline` / `humle show`.
//! - `humle hook post-tool`: puts Read/Edit/Write into the live feed, so the live
//!   view follows all of Claude's work, not only humle calls.
//! - `humle hook stop`: an agent that ends its turn while it still holds a
//!   plan item is sent back once to tick it (`humle plan done`) or hand it back.
//! - `humle hook install|uninstall`: adds or removes these in
//!   ~/.claude/settings.json.
//!
//! A hook must never get in Claude's way by failing: every error ends in a
//! silent exit 0.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{lang::Lang, live, ui};

/// Whole-file Reads of source files longer than this are redirected once.
const BIG_FILE_LINES: usize = 300;

fn stdin_json() -> Value {
    let mut s = String::new();
    let _ = std::io::stdin().read_to_string(&mut s);
    serde_json::from_str(&s).unwrap_or(Value::Null)
}

fn cache_dir() -> Option<PathBuf> {
    Some(live::live_path()?.parent()?.to_path_buf())
}

fn session_key(session: Option<&str>) -> String {
    session
        .map(str::to_string)
        .or_else(|| std::env::var("CLAUDE_CODE_SESSION_ID").ok())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "shell".to_string())
}

/* ---------------- agent names ---------------- */

fn agents_file() -> Option<PathBuf> {
    Some(cache_dir()?.join("agents.json"))
}

fn load_agents() -> serde_json::Map<String, Value> {
    agents_file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The name registered for this session with `humle agent`, if any.
pub fn registered_name() -> Option<String> {
    let agents = load_agents();
    agents.get(&session_key(None))?.get("name")?.as_str().map(str::to_string)
}

/// `humle agent --done`: drops this agent's name registration; the live feed
/// records it as done (see live::try_update), so the view lets it go.
pub fn agent_done() -> anyhow::Result<String> {
    let name = live::agent();
    let sub = live::agent_env().is_some();
    let key = if sub { format!("agent:{name}") } else { session_key(None) };
    let mut agents = load_agents();
    if agents.remove(&key).is_some()
        && let Some(path) = agents_file() {
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_string_pretty(&agents)?)?;
            std::fs::rename(&tmp, &path)?;
        }
    // The feed update after this command must still credit `name`.
    // SAFETY: no other threads run at this point of the command.
    unsafe { std::env::set_var("HUMLE_AGENT", &name) };
    Ok(format!("{name} is done\n"))
}

/// `humle agent [name] [--task text]`: registers (or shows) the name this
/// session's work appears under in the live view.
pub fn agent(name: Option<String>, task: Option<String>) -> anyhow::Result<String> {
    // A subagent shares its parent's session id; when it runs under
    // HUMLE_AGENT, registering must not rename the whole session.
    let sub = live::agent_env().is_some();
    let Some(name) = name else {
        return Ok(format!("{}\n", live::agent()));
    };
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    anyhow::ensure!(!name.is_empty(), "agent name is empty");
    let key = if sub { format!("agent:{name}") } else { session_key(None) };
    let path = agents_file().ok_or_else(|| anyhow::anyhow!("no cache directory"))?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let mut agents = load_agents();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    // Forget registrations older than a week.
    agents.retain(|_, v| now.saturating_sub(v["t"].as_u64().unwrap_or(0)) < 7 * 24 * 3600 * 1000);
    agents.insert(key.clone(), json!({ "name": name, "task": task, "t": now }));
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&agents)?)?;
    std::fs::rename(&tmp, &path)?;
    if sub {
        return Ok(format!("registered task for {name} (attribution comes from HUMLE_AGENT)\n"));
    }
    let shared = if key == "shell" { " (no Claude session found: applies to this machine's shell)" } else { "" };
    Ok(format!(
        "registered as {name}{shared}. Subagents share their parent's session: they prefix every humle command with HUMLE_AGENT=<name> instead.\n"
    ))
}

/* ---------------- hooks ---------------- */

pub fn hook(event: &str) -> anyhow::Result<String> {
    let out = match event {
        "session-start" => session_start(),
        "pre-tool" => pre_tool(&stdin_json()),
        "stop" => stop(&stdin_json()),
        "post-tool" => post_tool(&stdin_json()),
        "install" => return install(true),
        "uninstall" => return install(false),
        other => anyhow::bail!("unknown hook {other} (session-start, pre-tool, post-tool, stop, install, uninstall)"),
    };
    Ok(out.map(|v| v.to_string() + "\n").unwrap_or_default())
}

fn session_start() -> Option<Value> {
    let input = stdin_json();
    let view = if std::env::var("HUMLE_UI").is_ok_and(|v| v == "0") {
        String::new()
    } else {
        match ui::ensure(ui::port()) {
            Ok(url) => format!(" The user follows your work live at {url}."),
            Err(_) => String::new(),
        }
    };
    // After /clear or a compaction the agent forgot its place on the plan.
    let resume = match input["source"].as_str() {
        Some("clear" | "compact") => crate::plan::summary()
            .map(|s| format!(" Your context was just cleared: {s}. Run `humle resume <your-name>` before anything else to pick up your item, the board messages for you and your recent files.")),
        _ => None,
    }
    .unwrap_or_default();
    // the project brief, or the request to write it (cheap: one file, two git calls)
    let brief = crate::brief::hook_context().unwrap_or_default();
    let text = format!(
        "humle (formerly ccp; `hml` is a short alias) is installed: use the humle skill (humle map / outline / show / refs / deps / overview, humle replace / insert, humle check for type checking and linting, humle env) \
         before reading whole source files; it costs far fewer tokens. Never read .env files: use `humle env`.{view} \
         When you are one of several agents on a task, first run `humle agent <short-name> --task \"<what you are doing>\"` \
         so your work shows under that name, and finish with `humle agent --done`; a subagent that shares this session prefixes its humle commands with HUMLE_AGENT=<short-name> (and ends with HUMLE_AGENT=<short-name> humle agent --done).{resume}{brief}"
    );
    Some(json!({ "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": text } }))
}

/// Stop: unread board messages for this agent come first (once); then, if
/// it still holds a plan item, it is kept going once to tick or hand it back.
fn stop(input: &Value) -> Option<Value> {
    if input["stop_hook_active"].as_bool() == Some(true) {
        return None;
    }
    if let Some(cwd) = input["cwd"].as_str() {
        let _ = std::env::set_current_dir(cwd);
    }
    let me = hook_agent(input)?;
    if let Some(msgs) = crate::board::deliver(&me) {
        let reason = format!("Board messages for you:\n{msgs}\nAnswer with `humle msg --to <from> \"...\"` if needed, then continue or stop.");
        return Some(json!({ "decision": "block", "reason": reason }));
    }
    let plan = crate::plan::read(&crate::plan::plan_path().ok()?).ok()??;
    let id = taken_by(&plan, &me)?;
    Some(json!({ "decision": "block", "reason": stop_reason(id) }))
}

/// The agent a hook runs for: HUMLE_AGENT (`humle start` sets it), the
/// subagent's type, else the name registered for the session. None: unnamed.
fn hook_agent(input: &Value) -> Option<String> {
    live::agent_env().or_else(|| input["agent_type"].as_str().filter(|a| !a.is_empty()).map(str::to_string)).or_else(|| {
        let agents = load_agents();
        agents.get(&session_key(input["session_id"].as_str()))?.get("name")?.as_str().map(str::to_string)
    })
}

/// PostToolUse: records file reads and edits in the live feed, and hands the
/// agent its unread board messages (any tool; cheap when the board is unchanged).
fn post_tool(input: &Value) -> Option<Value> {
    if let Some(cwd) = input["cwd"].as_str() {
        let _ = std::env::set_current_dir(cwd);
    }
    track_files(input);
    let msgs = crate::board::deliver(&hook_agent(input)?)?;
    let text = format!("Board messages for you (answer with `humle msg --to <from> \"...\"` if needed):\n{msgs}");
    Some(json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "additionalContext": text } }))
}

/// The first item `me` holds on the plan.
fn taken_by(plan: &crate::plan::Plan, me: &str) -> Option<u32> {
    plan.items().find(|i| i.state == crate::plan::State::Doing && i.owner.as_deref() == Some(me)).and_then(|i| i.id)
}

fn stop_reason(id: u32) -> String {
    format!(
        "Item #{id} is still taken by you: finish it and tick it with `humle plan done {id} --note \"...\"`, \
         or hand it back with `humle plan drop {id}` and write why on the board (`humle msg`)."
    )
}

fn deny(reason: String) -> Option<Value> {
    Some(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }
    }))
}

/// `.env`, `.env.local`, `prod.env`... but not `.env.example` and friends.
fn is_env_file(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    let env_like = name == ".env" || name.starts_with(".env.") || name.ends_with(".env");
    let example = ["example", "sample", "template", "dist", "defaults"].iter().any(|s| name.ends_with(s));
    env_like && !example
}

fn pre_tool(input: &Value) -> Option<Value> {
    let tool = input["tool_name"].as_str()?;
    let ti = &input["tool_input"];
    if tool == "Grep" && ti["pattern"].is_string() && ti["path"].is_null() && ti["glob"].as_str().is_some_and(|g| g.contains(".env")) {
        return deny("grepping .env files would print secret values; use `humle env list` / `humle env check`.".into());
    }
    let cwd = input["cwd"].as_str().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let path = ti["file_path"].as_str().or_else(|| ti["path"].as_str()).map(|p| cwd.join(p))?;
    if is_env_file(&path) {
        return deny(format!(
            "{} holds secret values, which must not enter the conversation. Use `humle env list {0}` (key names), \
             `humle env check` (compare without values), `humle env set KEY --gen ...` or `--stdin`.",
            path.display()
        ));
    }
    if tool != "Read" || std::env::var("HUMLE_HOOK_NUDGE").is_ok_and(|v| v == "0") {
        return None;
    }
    if !ti["offset"].is_null() || !ti["limit"].is_null() || Lang::from_path(&path).is_none() {
        return None;
    }
    let lines = std::fs::read(&path).ok()?.iter().filter(|&&b| b == b'\n').count();
    if lines <= BIG_FILE_LINES {
        return None;
    }
    // Only once per file and session: a second Read goes through.
    let session = session_key(input["session_id"].as_str());
    let seen_file = cache_dir()?.join("hook-seen").join(format!("{}.txt", session.replace(['/', '.'], "_")));
    let key = path.display().to_string();
    let seen = std::fs::read_to_string(&seen_file).unwrap_or_default();
    if seen.lines().any(|l| l == key) {
        return None;
    }
    std::fs::create_dir_all(seen_file.parent()?).ok()?;
    std::fs::write(&seen_file, format!("{seen}{key}\n")).ok()?;
    deny(format!(
        "{} has {lines} lines. Read it with humle first: `humle outline {0}` (signatures, line numbers), \
         then `humle show <Symbol>` for the parts you need, or Read with offset/limit. \
         If you really need the whole file, Read it again and it will go through.",
        path.display()
    ))
}

fn track_files(input: &Value) {
    let Some(tool) = input["tool_name"].as_str() else { return };
    let Some(file) = input["tool_input"]["file_path"].as_str() else { return };
    if let Some(cwd) = input["cwd"].as_str() {
        let _ = std::env::set_current_dir(cwd);
    }
    // Subagents' tool calls carry their agent type in newer Claude Code.
    if let Some(a) = input["agent_type"].as_str().filter(|a| !a.is_empty()) {
        // SAFETY of set_var: single-threaded at this point in a short-lived hook process.
        unsafe { std::env::set_var("HUMLE_AGENT", a) };
    }
    let path = PathBuf::from(file);
    match tool {
        "Read" => live::touch(&path, None),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            live::edited(&path, None);
            let ti = &input["tool_input"];
            let texts: Vec<&str> = match tool {
                "Edit" => ti["new_string"].as_str().into_iter().collect(),
                "MultiEdit" => ti["edits"].as_array().map(|es| es.iter().filter_map(|e| e["new_string"].as_str()).collect()).unwrap_or_default(),
                "Write" => ti["content"].as_str().into_iter().collect(),
                _ => vec![],
            };
            // the file is already written: find each new text in it for its line number
            let now = std::fs::read_to_string(&path).unwrap_or_default();
            for t in texts {
                let line = now.find(t).map_or(1, |i| now[..i].matches('\n').count() + 1);
                live::inserted(&path, line, t);
            }
        }
        _ => return,
    }
    let shown = path.file_name().and_then(|n| n.to_str()).unwrap_or(file).to_string();
    live::update(&tool.to_ascii_lowercase(), &[shown], 0);
}

/* ---------------- settings.json ---------------- */

/// The skill shipped with this binary, so a downloaded release can install it.
const SKILL_MD: &str = include_str!("../skill/SKILL.md");

fn claude_dir() -> anyhow::Result<PathBuf> {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Ok(PathBuf::from(d));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("HOME is not set"))?;
    Ok(PathBuf::from(home).join(".claude"))
}

/// `humle setup`: writes the embedded SKILL.md (+ VERSION) to
/// ~/.claude/skills/humle (or $CLAUDE_SKILLS_DIR/humle) and installs the hooks.
pub fn setup(hooks: bool, uninstall: bool) -> anyhow::Result<String> {
    let skills = std::env::var_os("CLAUDE_SKILLS_DIR").map(PathBuf::from).map_or_else(|| claude_dir().map(|d| d.join("skills")), Ok)?;
    let dir = skills.join("humle");
    // The skill of ccp, this tool's old name, is replaced by humle's.
    let old = skills.join("ccp");
    let migrated = old.join("SKILL.md").is_file() && std::fs::remove_dir_all(&old).is_ok();
    if uninstall {
        let mut out = install(false)?;
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        out.push_str(&format!("skill removed from {}\n", dir.display()));
        return Ok(out);
    }
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("SKILL.md"), SKILL_MD)?;
    std::fs::write(dir.join("VERSION"), format!("{}\n", env!("CARGO_PKG_VERSION")))?;
    let mut out = format!("skill -> {} (new Claude Code sessions pick it up)\n", dir.join("SKILL.md").display());
    if migrated {
        out.push_str(&format!("removed the old ccp skill {}\n", old.display()));
    }
    out.push_str(&if hooks { install(true)? } else { "hooks skipped (--no-hooks)\n".into() });
    Ok(out)
}
fn install(add: bool) -> anyhow::Result<String> {
    let dir = claude_dir()?;
    let path = dir.join("settings.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".into());
    let mut settings: Value = serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("{} is not valid JSON: {e}", path.display()))?;
    let exe = std::env::current_exe()?.display().to_string();
    // Also match this binary's own path: a release may install it under another name.
    // `ccp hook ` matches the hooks of this tool's old name, which are replaced.
    let ours = |cmd: &str| ["humle hook ", "hml hook ", "ccp hook "].iter().any(|p| cmd.contains(p)) || cmd.starts_with(&format!("{exe} hook "));

    let hooks = settings
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("{} is not a JSON object", path.display()))?
        .entry("hooks")
        .or_insert_with(|| json!({}));
    // Drop earlier humle entries, keep everything else as it was.
    if let Some(obj) = hooks.as_object_mut() {
        for groups in obj.values_mut() {
            if let Some(arr) = groups.as_array_mut() {
                for g in arr.iter_mut() {
                    if let Some(hs) = g["hooks"].as_array_mut() {
                        hs.retain(|h| !h["command"].as_str().is_some_and(ours));
                    }
                }
                arr.retain(|g| g["hooks"].as_array().is_none_or(|h| !h.is_empty()));
            }
        }
        obj.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
    }
    if add {
        let entry = |matcher: Option<&str>, sub: &str| {
            let mut g = json!({ "hooks": [{ "type": "command", "command": format!("{exe} hook {sub}"), "timeout": 10 }] });
            if let Some(m) = matcher {
                g["matcher"] = json!(m);
            }
            g
        };
        let obj = hooks.as_object_mut().unwrap();
        for (event, matcher, sub) in [
            ("SessionStart", None, "session-start"),
            ("PreToolUse", Some("Read|Grep"), "pre-tool"),
            ("Stop", None, "stop"),
            ("PostToolUse", None, "post-tool"),
        ] {
            obj.entry(event).or_insert_with(|| json!([])).as_array_mut().unwrap().push(entry(matcher, sub));
        }
    }
    if hooks.as_object().is_some_and(|o| o.is_empty()) {
        settings.as_object_mut().unwrap().remove("hooks");
    }
    std::fs::create_dir_all(&dir)?;
    // Keep the backup from before the first install (also as ccp); don't overwrite it.
    let old_backup = path.with_extension("json.ccp-backup");
    let backup = if old_backup.exists() { old_backup } else { path.with_extension("json.humle-backup") };
    if path.exists() && !backup.exists() {
        std::fs::copy(&path, &backup)?;
    }
    let tmp = path.with_extension("json.humle-tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&settings)? + "\n")?;
    std::fs::rename(&tmp, &path)?;
    Ok(if add {
        format!("humle hooks installed in {} (backup: {})\n", path.display(), backup.display())
    } else {
        format!("humle hooks removed from {}\n", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_blocks_only_on_items_held() {
        let plan = crate::plan::Plan::parse("# Plan: t\n\n## Plan\n- [~] #4 four @w1\n- [x] #5 five @w2\n- [ ] #6 six\n");
        assert_eq!(taken_by(&plan, "w1"), Some(4));
        assert_eq!(taken_by(&plan, "w2"), None);
        assert!(stop_reason(4).contains("humle plan done 4 --note"));
        assert!(stop_reason(4).contains("humle plan drop 4"));
        // a hook that already sent the agent back lets it stop
        assert_eq!(stop(&json!({"stop_hook_active": true})), None);
    }
}
