//! `humle start`: Claude Code agents in tmux, one fresh session per plan item.
//!
//! - `humle start` makes the tmux session `humle-<repo>`: window `humle` runs
//!   `humle watch` and the supervisor, window `agents` one pane per agent.
//! - The supervisor (`humle start --supervise --session S`) reads plan.hml every
//!   two seconds. An agent whose item is done (or whose pane died) gets the
//!   next open item: the supervisor takes it in the agent's name and respawns
//!   the pane with `claude "<prompt for that item>"`, so every item starts in a
//!   fresh context (respawn, not `/clear`). When the plan is finished it starts
//!   one changelog session (`humle changelog --prompt`) and exits.
//!
//! The run (agent -> pane -> item) is kept in `~/.cache/humle/start/<session>.json`.
//! The decisions are a pure function (`decide`) so they are tested without tmux.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, bail};
use serde_json::{Value, json};

use crate::{live, plan, ui};
use crate::board::Msg;
use plan::{Item, Plan, State};

/// How often an item is handed out before the supervisor gives up on it
/// (an agent whose pane dies while it holds the item hands it back).
const MAX_TRIES: u32 = 2;
const TICK: Duration = Duration::from_secs(2);

pub struct Opts {
    pub ui: bool,
    pub agents: usize,
    pub names: Vec<String>,
    pub attach: bool,
    pub claude_args: String,
    pub prompt: Option<String>,
}

/// One agent of the run: its tmux pane and the item it works on.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub name: String,
    pub pane: String,
    pub item: Option<u32>,
    /// Writing the plan for `--prompt` (busy until new items show up).
    pub planning: bool,
}

/// The state of a `humle start` run, kept between supervisor ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub session: String,
    pub root: PathBuf,
    pub claude_args: String,
    pub agents: Vec<Slot>,
    /// `--prompt` not yet given to the first agent.
    pub lead: Option<String>,
    /// The plan's highest item id when the lead started planning.
    pub lead_after: u32,
    /// How often each item was handed out.
    pub tries: BTreeMap<u32, u32>,
    /// The changelog session was started.
    pub changelog: bool,
}

impl Run {
    pub fn to_json(&self) -> Value {
        json!({
            "session": self.session,
            "root": self.root.display().to_string(),
            "claude_args": self.claude_args,
            "agents": self.agents.iter().map(|s| json!({"name": s.name, "pane": s.pane, "item": s.item, "planning": s.planning})).collect::<Vec<_>>(),
            "lead": self.lead,
            "lead_after": self.lead_after,
            "tries": self.tries.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
            "changelog": self.changelog,
        })
    }

    pub fn from_json(v: &Value) -> Option<Run> {
        let agents = v["agents"]
            .as_array()?
            .iter()
            .map(|a| {
                Some(Slot {
                    name: a["name"].as_str()?.to_string(),
                    pane: a["pane"].as_str()?.to_string(),
                    item: a["item"].as_u64().map(|i| i as u32),
                    planning: a["planning"].as_bool().unwrap_or(false),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let tries = v["tries"]
            .as_object()
            .map(|o| o.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_u64()? as u32))).collect())
            .unwrap_or_default();
        Some(Run {
            session: v["session"].as_str()?.to_string(),
            root: PathBuf::from(v["root"].as_str()?),
            claude_args: v["claude_args"].as_str().unwrap_or("").to_string(),
            agents,
            lead: v["lead"].as_str().map(str::to_string),
            lead_after: v["lead_after"].as_u64().unwrap_or(0) as u32,
            tries,
            changelog: v["changelog"].as_bool().unwrap_or(false),
        })
    }

    fn path(session: &str) -> anyhow::Result<PathBuf> {
        let cache = live::live_path().and_then(|p| p.parent().map(Path::to_path_buf)).context("no cache directory ($HOME unset)")?;
        Ok(cache.join("start").join(format!("{session}.json")))
    }

    fn load(session: &str) -> anyhow::Result<Run> {
        let path = Run::path(session)?;
        let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let v: Value = serde_json::from_str(&text).with_context(|| format!("{} is not valid JSON", path.display()))?;
        Run::from_json(&v).with_context(|| format!("{} is not a humle start run", path.display()))
    }

    fn save(&self) -> anyhow::Result<()> {
        let path = Run::path(&self.session)?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.to_json())? + "\n")?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}

/// The prompt an agent starts with for one item.
pub fn task_prompt(name: &str, item: &Item) -> String {
    let id = item.id.unwrap_or(0);
    format!(
        "You are agent {name} (HUMLE_AGENT is set), started by `humle start`. First run `humle resume {name}`. \
         Your item is #{id}: {text}. It is taken for you: work only on it. \
         When it is finished, run `humle check` and the tests, tick it with `humle plan done {id} --note \"<one line: what changed>\"`, then end your turn. \
         Do not take more items: you get a fresh session for the next one. \
         Off-task findings go to `humle plan add --found \"...\"`; if you cannot finish, `humle plan drop {id}` and say why with `humle msg`.",
        text = item.text
    )
}

/// The prompt of the first agent when the run starts from `--prompt`.
pub fn lead_prompt(name: &str, goal: &str) -> String {
    format!(
        "You are agent {name} (HUMLE_AGENT is set), the planning lead of `humle start`. The goal: {goal}\n\
         Read the code as needed (humle map / outline / show), then write the plan board: \
         `humle plan new \"<title>\"` with one small, independent task per line on stdin. \
         Do not implement anything and do not take items: other agents get them in fresh sessions. End your turn once the plan is written."
    )
}

/// What the supervisor does next.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Give the `--prompt` to this agent: it writes the plan.
    Lead { agent: usize },
    /// Take this item for the agent and respawn its pane with it.
    Assign { agent: usize, item: u32 },
    /// The agent's pane died while it held the item: hand the item back.
    Release { agent: usize, item: u32 },
    /// Nothing for this agent: stop its session.
    Idle { agent: usize },
    /// The plan is finished: start the changelog session in this agent's pane.
    Changelog { agent: usize },
    /// Nothing left to wait for: the supervisor exits.
    Finish,
}

/// The supervisor's decisions for one tick: `plan` as it is now (None: no
/// board yet), the run, and whether each agent's pane still runs.
pub fn decide(plan: Option<&Plan>, run: &Run, alive: &[bool]) -> Vec<Action> {
    let empty = Plan::new("");
    let plan = plan.unwrap_or(&empty);
    let mut actions = Vec::new();
    let mut open = plan
        .open_items()
        .into_iter()
        .filter_map(|i| i.id)
        .filter(|id| run.tries.get(id).copied().unwrap_or(0) < MAX_TRIES);
    let mut busy = false;
    for (i, slot) in run.agents.iter().enumerate() {
        let alive = alive.get(i).copied().unwrap_or(false);
        if i == 0 && run.lead.is_some() {
            actions.push(Action::Lead { agent: 0 });
            busy = true;
            continue;
        }
        if slot.planning && alive && plan.max_id() <= run.lead_after {
            busy = true;
            continue;
        }
        if let Some(id) = slot.item
            && let Some(it) = plan.get(id)
            && it.state == State::Doing
            && it.owner.as_deref() == Some(slot.name.as_str())
        {
            if alive {
                busy = true;
                continue;
            }
            actions.push(Action::Release { agent: i, item: id });
        }
        match open.next() {
            Some(id) => {
                actions.push(Action::Assign { agent: i, item: id });
                busy = true;
            }
            None if alive || slot.item.is_some() || slot.planning => actions.push(Action::Idle { agent: i }),
            None => {}
        }
    }
    let doing = plan.items().any(|i| i.state == State::Doing);
    if !busy && !doing && !actions.iter().any(|a| matches!(a, Action::Release { .. })) {
        if !run.changelog && plan.items().next().is_some() && plan.open_count() == 0 && !run.agents.is_empty() {
            actions.push(Action::Changelog { agent: 0 });
        }
        actions.push(Action::Finish);
    }
    actions
}

/// A pane looks idle (waiting for input) when its screen did not change
/// between two polls.
pub fn pane_idle(prev: Option<&str>, now: &str) -> bool {
    prev == Some(now)
}

/// Which unread board messages are typed into which agent's pane: only agents
/// at work (an item, or planning) whose pane is `ready` (alive and idle);
/// `last` is each agent's last read message id.
pub fn route<'a>(msgs: &'a [Msg], agents: &[Slot], ready: &[bool], last: &[u64]) -> Vec<(usize, Vec<&'a Msg>)> {
    agents
        .iter()
        .enumerate()
        .filter(|(i, s)| ready.get(*i).copied().unwrap_or(false) && (s.item.is_some() || s.planning))
        .map(|(i, s)| (i, crate::board::pending(msgs, &s.name, last.get(i).copied().unwrap_or(0))))
        .filter(|(_, m)| !m.is_empty())
        .collect()
}

/// One board message as typed into a pane: one line, never a slash command.
pub fn typed(m: &Msg) -> String {
    let text: Vec<&str> = m.text.split_whitespace().collect();
    format!("[board #{} from {}] {}", m.id, m.from, text.join(" "))
}


/// `'text'` for sh.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The shell command of an agent pane.
fn claude_cmd(name: &str, claude_args: &str, prompt: &str) -> String {
    let args = claude_args.trim();
    let args = if args.is_empty() { String::new() } else { format!("{args} ") };
    format!("env HUMLE_AGENT={} claude {args}{}", quote(name), quote(prompt))
}

fn idle_cmd(name: &str, what: &str) -> String {
    format!("echo {}", quote(&format!("{name}: {what}")))
}

fn tmux(args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("tmux").args(args).output().context("cannot run tmux")?;
    if !out.status.success() {
        bail!("tmux {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn session_name(root: &Path) -> String {
    let dir = root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "repo".into());
    // tmux reads `.` and `:` in targets as window / pane separators
    format!("humle-{}", dir.replace(['.', ':', ' '], "-"))
}

fn attach(session: &str) -> anyhow::Result<()> {
    let target = format!("={session}");
    let sub = if std::env::var_os("TMUX").is_some() { "switch-client" } else { "attach-session" };
    let status = Command::new("tmux").args([sub, "-t", &target]).status().context("cannot run tmux")?;
    if !status.success() {
        bail!("tmux {sub} -t {session} failed");
    }
    Ok(())
}

/// `humle start`: makes the tmux session and starts the supervisor.
pub fn start(opts: Opts) -> anyhow::Result<String> {
    if Command::new("tmux").arg("-V").output().map(|o| !o.status.success()).unwrap_or(true) {
        bail!("humle start runs the agents in tmux, which is not installed (e.g. `sudo apt install tmux`, `brew install tmux`)");
    }
    let root = match live::project_root() {
        Some(r) => r,
        None => std::env::current_dir()?,
    };
    let session = session_name(&root);
    if tmux(&["has-session", "-t", &format!("={session}")]).is_ok() {
        if !opts.attach {
            return Ok(format!("tmux session {session} already runs: tmux attach -t {session}\n"));
        }
        attach(&session)?;
        return Ok(String::new());
    }
    let plan = plan::read(&plan::plan_path()?)?;
    let open = plan.as_ref().map_or(0, |p| p.open_items().len());
    if open == 0 && opts.prompt.is_none() {
        bail!(
            "no open items on the plan board: write one with `humle plan new \"title\"` (one task per line on stdin), \
             or give `--prompt \"goal\"` and the first agent writes it"
        );
    }
    let names: Vec<String> = if opts.names.is_empty() {
        (1..=opts.agents.max(1)).map(|i| format!("worker-{i}")).collect()
    } else {
        opts.names.iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect()
    };
    if names.is_empty() {
        bail!("no agent names in --names");
    }
    if let Some(n) = names.iter().find(|n| !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
        bail!("agent name {n:?}: use letters, digits, - and _");
    }

    let exe = std::env::current_exe().context("cannot find the humle binary")?.display().to_string();
    let dir = root.display().to_string();
    let mut out = String::new();
    match ui::ensure(ui::port()) {
        Ok(url) => {
            out += &format!("live view: {url}\n");
            if opts.ui {
                let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
                let _ = Command::new(opener).arg(&url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
            }
        }
        Err(e) => out += &format!("live view not started: {e:#}\n"),
    }

    tmux(&["new-session", "-d", "-s", &session, "-n", "humle", "-c", &dir, "-x", "220", "-y", "60", &format!("{} watch", quote(&exe))])?;
    let wait = |name: &str| format!("{}; exec sleep 3600", idle_cmd(name, "waiting for the supervisor"));
    let first = tmux(&["new-window", "-t", &format!("={session}:"), "-n", "agents", "-c", &dir, "-P", "-F", "#{pane_id}", &wait(&names[0])])?;
    let agents_win = format!("={session}:agents");
    for (opt, val) in [("remain-on-exit", "on"), ("pane-border-status", "top"), ("pane-border-format", " #{?@agent,#{@agent},#{pane_title}} ")] {
        tmux(&["set-option", "-w", "-t", &agents_win, opt, val])?;
    }
    let mut agents = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let pane = if i == 0 {
            first.clone()
        } else {
            let p = tmux(&["split-window", "-t", &first, "-c", &dir, "-P", "-F", "#{pane_id}", &wait(name)])?;
            tmux(&["select-layout", "-t", &agents_win, "tiled"])?;
            p
        };
        tmux(&["select-pane", "-t", &pane, "-T", name])?;
        tmux(&["set-option", "-p", "-t", &pane, "@agent", name])?;
        agents.push(Slot { name: name.clone(), pane, item: None, planning: false });
    }
    let run = Run {
        session: session.clone(),
        root: root.clone(),
        claude_args: opts.claude_args.clone(),
        agents,
        lead: opts.prompt.clone(),
        lead_after: 0,
        tries: BTreeMap::new(),
        changelog: false,
    };
    run.save()?;
    let supervisor = format!("{} start --supervise --session {}", quote(&exe), quote(&session));
    let humle_win = format!("={session}:humle");
    // the supervisor's summary stays on screen after it exits
    tmux(&["set-option", "-w", "-t", &humle_win, "remain-on-exit", "on"])?;
    tmux(&["split-window", "-t", &humle_win, "-h", "-c", &dir, &supervisor])?;
    tmux(&["select-window", "-t", &agents_win])?;

    out += &format!("tmux session {session}: {} agent(s) ({}), supervisor in window humle\n", names.len(), names.join(", "));
    if opts.attach {
        print!("{out}");
        attach(&session)?;
        return Ok(String::new());
    }
    out += &format!("attach: tmux attach -t {session}\n");
    Ok(out)
}

/// Whether each pane of the session still runs its command; None when the
/// session is gone.
fn panes_alive(session: &str) -> Option<BTreeMap<String, bool>> {
    let text = tmux(&["list-panes", "-s", "-t", &format!("={session}"), "-F", "#{pane_id} #{pane_dead}"]).ok()?;
    Some(text.lines().filter_map(|l| l.split_once(' ')).map(|(id, dead)| (id.to_string(), dead != "1")).collect())
}

fn respawn(run: &Run, pane: &str, cmd: &str) -> anyhow::Result<()> {
    tmux(&["respawn-pane", "-k", "-t", pane, "-c", &run.root.display().to_string(), cmd]).map(|_| ())
}

fn say(line: &str) {
    println!("{line}");
}

/// `humle start --supervise --session S`: hands out plan items until the plan is finished.
pub fn supervise(session: &str) -> anyhow::Result<String> {
    let mut run = Run::load(session)?;
    // the plan of the repo the run was started in, whatever this pane's cwd
    std::env::set_current_dir(&run.root).ok();
    let path = plan::plan_path()?;
    say(&format!("supervisor of {session}: {} agent(s), plan {}", run.agents.len(), path.display()));
    let exe = std::env::current_exe().context("cannot find the humle binary")?;
    let mut warned: HashSet<u32> = HashSet::new();
    // each agent pane's screen at the last poll, for the board delivery
    let mut screens: BTreeMap<String, String> = BTreeMap::new();
    loop {
        let Some(panes) = panes_alive(session) else {
            return Ok(format!("tmux session {session} is gone\n"));
        };
        let alive: Vec<bool> = run.agents.iter().map(|s| panes.get(&s.pane).copied().unwrap_or(false)).collect();
        let plan = match plan::read(&path) {
            Ok(p) => p,
            Err(e) => {
                say(&format!("cannot read the plan: {e:#}"));
                None
            }
        };
        for (id, n) in &run.tries {
            if *n >= MAX_TRIES && plan.as_ref().and_then(|p| p.get(*id)).is_some_and(|i| i.state == State::Todo) && warned.insert(*id) {
                say(&format!("#{id} was handed out {n} times and is left open: take it by hand"));
            }
        }
        let actions = decide(plan.as_ref(), &run, &alive);
        let mut finish = false;
        for action in &actions {
            if let Action::Lead { agent } | Action::Assign { agent, .. } | Action::Idle { agent } | Action::Changelog { agent } = *action {
                screens.remove(&run.agents[agent].pane);
            }
            if let Err(e) = apply(&mut run, &path, &exe, action, &mut finish) {
                say(&format!("{action:?}: {e:#}"));
            }
        }
        deliver(&run, &alive, &mut screens);
        run.save()?;
        if finish {
            let summary = plan::read(&path).ok().flatten().map(|p| {
                let done = p.items().filter(|i| i.state == State::Done).count();
                let skipped = p.items().filter(|i| i.state == State::Skipped).count();
                format!("plan finished: {done} done, {skipped} skipped, {} open", p.open_count())
            });
            return Ok(format!("{}\nsupervisor done\n", summary.unwrap_or_else(|| "no plan board".into())));
        }
        std::thread::sleep(TICK);
    }
}


/// Types unread board messages into the panes of agents at work that sit
/// idle (screen unchanged since the last poll), and marks them read.
fn deliver(run: &Run, alive: &[bool], screens: &mut BTreeMap<String, String>) {
    let mut ready = Vec::new();
    for (i, slot) in run.agents.iter().enumerate() {
        let at_work = alive.get(i).copied().unwrap_or(false) && (slot.item.is_some() || slot.planning);
        let now = if at_work { tmux(&["capture-pane", "-p", "-t", &slot.pane]).ok() } else { None };
        ready.push(match now {
            Some(now) => {
                let idle = pane_idle(screens.get(&slot.pane).map(String::as_str), &now);
                screens.insert(slot.pane.clone(), now);
                idle
            }
            None => {
                screens.remove(&slot.pane);
                false
            }
        });
    }
    if !ready.contains(&true) {
        return;
    }
    let names: Vec<String> = run.agents.iter().map(|s| s.name.clone()).collect();
    let (msgs, last) = crate::board::snapshot(&names);
    for (i, hits) in route(&msgs, &run.agents, &ready, &last) {
        let slot = &run.agents[i];
        // one line, one Enter: several messages are one input
        let text = hits.iter().map(|m| typed(m)).collect::<Vec<_>>().join(" ");
        let sent = tmux(&["send-keys", "-t", &slot.pane, "-l", &text]).and_then(|_| tmux(&["send-keys", "-t", &slot.pane, "Enter"]));
        if let Err(e) = sent {
            say(&format!("{}: board messages not delivered: {e:#}", slot.name));
            continue;
        }
        if let Some(max) = hits.iter().map(|m| m.id).max() {
            crate::board::mark_read_to(&slot.name, max);
            say(&format!("{}: typed {} board message(s) into its pane", slot.name, hits.len()));
        }
        // the screen changes now: wait for idle again
        screens.remove(&slot.pane);
    }
}

fn apply(run: &mut Run, path: &Path, exe: &Path, action: &Action, finish: &mut bool) -> anyhow::Result<()> {
    match *action {
        Action::Lead { agent } => {
            let goal = run.lead.take().unwrap_or_default();
            run.lead_after = plan::read(path).ok().flatten().map_or(0, |p| p.max_id());
            let slot = &run.agents[agent];
            respawn(run, &slot.pane, &claude_cmd(&slot.name, &run.claude_args, &lead_prompt(&slot.name, &goal)))?;
            run.agents[agent].planning = true;
            say(&format!("{}: writes the plan", run.agents[agent].name));
        }
        Action::Assign { agent, item } => {
            let name = run.agents[agent].name.clone();
            let it = plan::modify(path, |p| p.take(item, &name, false))?;
            *run.tries.entry(item).or_default() += 1;
            let slot = &mut run.agents[agent];
            slot.item = Some(item);
            slot.planning = false;
            let cmd = claude_cmd(&name, &run.claude_args, &task_prompt(&name, &it));
            respawn(run, &run.agents[agent].pane, &cmd)?;
            say(&format!("{name}: #{item} {}", it.text));
        }
        Action::Release { agent, item } => {
            let name = run.agents[agent].name.clone();
            run.agents[agent].item = None;
            plan::modify(path, |p| {
                if p.get(item).is_some_and(|i| i.state == State::Doing && i.owner.as_deref() == Some(name.as_str())) {
                    p.drop_item(item)?;
                }
                Ok(())
            })?;
            say(&format!("{name}: its session ended with #{item} taken; handed it back"));
        }
        Action::Idle { agent } => {
            let slot = &mut run.agents[agent];
            slot.item = None;
            slot.planning = false;
            let (name, pane) = (slot.name.clone(), slot.pane.clone());
            respawn(run, &pane, &idle_cmd(&name, "nothing open"))?;
            say(&format!("{name}: nothing open, idle"));
        }
        Action::Changelog { agent } => {
            run.changelog = true;
            let out = Command::new(exe).args(["changelog", "--prompt"]).current_dir(&run.root).output();
            match out {
                Ok(o) if o.status.success() && !o.stdout.is_empty() => {
                    let prompt = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    let slot = &run.agents[agent];
                    respawn(run, &slot.pane, &claude_cmd(&slot.name, &run.claude_args, &prompt))?;
                    say(&format!("{}: writes the changelog", slot.name));
                }
                Ok(o) => say(&format!("no changelog session: humle changelog --prompt failed: {}", String::from_utf8_lossy(&o.stderr).trim())),
                Err(e) => say(&format!("no changelog session: {e}")),
            }
        }
        Action::Finish => *finish = true,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(agents: &[(&str, Option<u32>)]) -> Run {
        Run {
            session: "humle-x".into(),
            root: PathBuf::from("/tmp/x"),
            claude_args: "--model opus".into(),
            agents: agents.iter().enumerate().map(|(i, (n, it))| Slot { name: n.to_string(), pane: format!("%{i}"), item: *it, planning: false }).collect(),
            lead: None,
            lead_after: 0,
            tries: BTreeMap::new(),
            changelog: false,
        }
    }

    fn board(lines: &str) -> Plan {
        Plan::parse(&format!("# Plan: t\n\n## Plan\n{lines}"))
    }

    #[test]
    fn prompts_name_the_agent_and_item() {
        let p = board("- [ ] #3 Fix the parser\n");
        let t = task_prompt("worker-1", p.get(3).unwrap());
        assert!(t.contains("humle resume worker-1"));
        assert!(t.contains("#3: Fix the parser"));
        assert!(t.contains("humle plan done 3 --note"));
        assert!(lead_prompt("lead", "rewrite login").contains("rewrite login"));
        assert_eq!(claude_cmd("w", "", "it's"), r"env HUMLE_AGENT='w' claude 'it'\''s'");
        assert_eq!(claude_cmd("w", " --model opus ", "x"), "env HUMLE_AGENT='w' claude --model opus 'x'");
        assert_eq!(session_name(Path::new("/a/my.repo")), "humle-my-repo");
    }

    #[test]
    fn state_file_roundtrip() {
        let mut r = run(&[("a", Some(2)), ("b", None)]);
        r.lead = Some("goal".into());
        r.agents[1].planning = true;
        r.tries.insert(2, 1);
        r.changelog = true;
        assert_eq!(Run::from_json(&r.to_json()), Some(r));
    }

    #[test]
    fn free_agents_get_open_items_in_order() {
        let p = board("- [x] #1 done\n- [ ] #2 two\n- [ ] #3 three\n- [ ] #4 four\n");
        let a = decide(Some(&p), &run(&[("a", None), ("b", Some(1))]), &[false, true]);
        assert_eq!(a, vec![Action::Assign { agent: 0, item: 2 }, Action::Assign { agent: 1, item: 3 }]);
    }

    #[test]
    fn busy_agents_are_left_alone_and_idle_ones_stopped() {
        let p = board("- [~] #1 one @a\n- [x] #2 two @b\n");
        let a = decide(Some(&p), &run(&[("a", Some(1)), ("b", Some(2))]), &[true, true]);
        assert_eq!(a, vec![Action::Idle { agent: 1 }]);
        // already idle (pane dead, no item): nothing to do, and no finish while #1 is taken
        let a = decide(Some(&p), &run(&[("a", Some(1)), ("b", None)]), &[true, false]);
        assert_eq!(a, vec![]);
    }

    #[test]
    fn dead_pane_with_taken_item_hands_it_back() {
        let p = board("- [~] #1 one @a\n");
        let a = decide(Some(&p), &run(&[("a", Some(1))]), &[false]);
        assert_eq!(a, vec![Action::Release { agent: 0, item: 1 }, Action::Idle { agent: 0 }]);
        // an item handed out too often is not given again
        let mut r = run(&[("a", None)]);
        r.tries.insert(1, MAX_TRIES);
        let p = board("- [ ] #1 one\n");
        assert_eq!(decide(Some(&p), &r, &[false]), vec![Action::Finish]);
    }

    #[test]
    fn finished_plan_starts_the_changelog_once() {
        let p = board("- [x] #1 one @a\n- [-] #2 two\n");
        let mut r = run(&[("a", Some(1)), ("b", None)]);
        assert_eq!(decide(Some(&p), &r, &[true, false]), vec![Action::Idle { agent: 0 }, Action::Changelog { agent: 0 }, Action::Finish]);
        r.changelog = true;
        r.agents[0].item = None;
        assert_eq!(decide(Some(&p), &r, &[false, false]), vec![Action::Finish]);
    }

    #[test]
    fn lead_plans_first_and_stays_busy_until_items_appear() {
        let mut r = run(&[("lead", None), ("b", None)]);
        r.lead = Some("goal".into());
        assert_eq!(decide(None, &r, &[true, true]), vec![Action::Lead { agent: 0 }, Action::Idle { agent: 1 }]);
        r.lead = None;
        r.agents[0].planning = true;
        r.agents[1].item = None;
        assert_eq!(decide(None, &r, &[true, false]), vec![]);
        let p = board("- [ ] #1 one\n- [ ] #2 two\n");
        assert_eq!(decide(Some(&p), &r, &[true, false]), vec![Action::Assign { agent: 0, item: 1 }, Action::Assign { agent: 1, item: 2 }]);
    }

    fn msg(id: u64, from: &str, to: Option<&str>, text: &str) -> Msg {
        Msg { id, ts: 0, from: from.into(), to: to.map(str::to_string), kind: "msg".into(), re: None, text: text.into() }
    }

    #[test]
    fn idle_panes_get_their_unread_messages() {
        assert!(pane_idle(Some("x"), "x"));
        assert!(!pane_idle(None, "x"));
        assert!(!pane_idle(Some("x"), "y"));
        let msgs = vec![msg(1, "you", None, "all"), msg(2, "a", Some("b"), "to b"), msg(3, "you", Some("a"), "to a\nline 2"), msg(4, "c", Some("c"), "self")];
        let mut r = run(&[("a", Some(1)), ("b", Some(2)), ("c", None)]);
        // a ready and at work; b at work but busy; c ready but idle without an item
        let routed = route(&msgs, &r.agents, &[true, false, true], &[0, 0, 0]);
        assert_eq!(routed.len(), 1);
        assert_eq!(routed[0].0, 0);
        assert_eq!(routed[0].1.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1, 3]);
        // already read up to #1
        let routed = route(&msgs, &r.agents, &[true, true, false], &[1, 0, 0]);
        assert_eq!(routed.iter().map(|(i, m)| (*i, m.iter().map(|m| m.id).collect::<Vec<_>>())).collect::<Vec<_>>(), vec![(0, vec![3]), (1, vec![1, 2])]);
        r.agents[2].planning = true;
        assert_eq!(route(&msgs, &r.agents, &[false, false, true], &[0, 0, 0])[0].0, 2);
        assert_eq!(typed(&msgs[2]), "[board #3 from you] to a line 2");
    }
}
