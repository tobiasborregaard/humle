//! The message board: `board.jsonl` next to `plan.hml` (in the main checkout,
//! so every worktree shares it) where agents and the user write to each other.
//! One JSON object per line:
//! `{"id":1,"ts":<unix ms>,"from":"core","to":null,"kind":"msg","re":null,"text":"..."}`
//! (`to` null: everyone; `kind` msg | ask | done; `re`: the id replied to).
//! What each agent has read is kept in the cache (`board-read.json`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use serde_json::{Map, Value, json};

use crate::{live, plan};

pub const FILE: &str = "board.jsonl";
/// `humle msg` with no flags prints this many.
const TAIL: usize = 20;
/// `/humle-board.json` serves this many.
const WEB_TAIL: usize = 200;
/// The user, as an author or addressee.
const USER: &str = "you";

#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub id: u64,
    pub ts: u64,
    pub from: String,
    pub to: Option<String>,
    pub kind: String,
    pub re: Option<u64>,
    pub text: String,
}

impl Msg {
    fn to_json(&self) -> Value {
        json!({"id": self.id, "ts": self.ts, "from": self.from, "to": self.to, "kind": self.kind, "re": self.re, "text": self.text})
    }

    fn from_json(v: &Value) -> Option<Msg> {
        Some(Msg {
            id: v["id"].as_u64()?,
            ts: v["ts"].as_u64().unwrap_or(0),
            from: v["from"].as_str().unwrap_or("?").to_string(),
            to: v["to"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
            kind: v["kind"].as_str().unwrap_or("msg").to_string(),
            re: v["re"].as_u64(),
            text: v["text"].as_str().unwrap_or("").to_string(),
        })
    }

    /// `#3 12:04 core → ui  ? text` (`?` an ask, `✓` done, `↳#2` a reply);
    /// continuation lines of the text are indented.
    fn line(&self, offset_s: i64) -> String {
        let mins = (self.ts as i64 / 1000 + offset_s).div_euclid(60);
        let (h, m) = (mins.div_euclid(60).rem_euclid(24), mins.rem_euclid(60));
        let mut s = format!("#{} {h:02}:{m:02} {}", self.id, self.from);
        if let Some(to) = &self.to {
            s += &format!(" → {to}");
        }
        s += " ";
        match self.kind.as_str() {
            "ask" => s += " ?",
            "done" => s += " ✓",
            _ => {}
        }
        if let Some(re) = self.re {
            s += &format!(" ↳#{re}");
        }
        let mut lines = self.text.trim_end().lines();
        s += &format!(" {}", lines.next().unwrap_or(""));
        for l in lines {
            s += "\n    ";
            s += l;
        }
        s
    }

    /// For `me`: to it, or to everyone, and not its own.
    fn concerns(&self, me: &str) -> bool {
        self.from != me && self.to.as_deref().is_none_or(|t| t == me)
    }
}

/* ------------------------------ the file ------------------------------ */

/// `board.jsonl` of the project around the working directory (in its main checkout).
pub fn board_path() -> anyhow::Result<PathBuf> {
    Ok(plan::plan_path()?.with_file_name(FILE))
}

/// The board of `root` (None: the project live.json points at).
fn path_for(root: Option<&str>) -> Option<PathBuf> {
    let root = match root {
        Some(r) => PathBuf::from(r),
        None => {
            let feed: Value = serde_json::from_slice(&std::fs::read(live::live_path()?).ok()?).ok()?;
            PathBuf::from(feed["root"].as_str()?)
        }
    };
    Some(live::main_checkout(&root).join(FILE))
}

fn parse(text: &str) -> Vec<Msg> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| Msg::from_json(&serde_json::from_str(l).ok()?))
        .collect()
}

/// All messages, oldest first; no file is an empty board.
fn read(path: &Path) -> anyhow::Result<Vec<Msg>> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(parse(&t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Appends a message (the next id) under the plan lock; returns it.
fn append(path: &Path, from: &str, to: Option<&str>, kind: &str, re: Option<u64>, text: &str) -> anyhow::Result<Msg> {
    let text = text.trim();
    if text.is_empty() {
        bail!("nothing to post");
    }
    if !matches!(kind, "msg" | "ask" | "done") {
        bail!("unknown kind {kind:?} (msg, ask, done)");
    }
    let _lock = plan::Lock::take(path)?;
    let all = read(path)?;
    let mut to = to.map(str::trim).filter(|t| !t.is_empty() && *t != "all" && *t != "*").map(str::to_string);
    if let Some(re) = re {
        let orig = all.iter().find(|m| m.id == re).with_context(|| format!("no message #{re}"))?;
        // a reply goes back to whoever asked, unless told otherwise
        if to.is_none() {
            to = if orig.from == from { orig.to.clone() } else { Some(orig.from.clone()) };
        }
    }
    let msg = Msg {
        id: all.iter().map(|m| m.id).max().unwrap_or(0) + 1,
        ts: now_ms(),
        from: from.to_string(),
        to,
        kind: kind.to_string(),
        re,
        text: text.to_string(),
    };
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    writeln!(f, "{}", msg.to_json())?;
    Ok(msg)
}

/* ------------------------------ read marks ------------------------------ */

fn marks_file() -> Option<PathBuf> {
    Some(live::live_path()?.parent()?.join("board-read.json"))
}

fn load_marks() -> Map<String, Value> {
    marks_file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The last id `me` has read on the board at `path`.
fn last_read(marks: &Map<String, Value>, path: &Path, me: &str) -> u64 {
    marks.get(&path.to_string_lossy().into_owned()).and_then(|b| b.get(me)).and_then(Value::as_u64).unwrap_or(0)
}

fn mark_read(path: &Path, me: &str, id: u64) {
    let mut marks = load_marks();
    if last_read(&marks, path, me) >= id {
        return;
    }
    set_mark(&mut marks, path.to_string_lossy().into_owned(), me, id);
    save_marks(marks);
}

fn set_mark(marks: &mut Map<String, Value>, key: String, me: &str, value: u64) {
    let board = marks.entry(key).or_insert_with(|| json!({}));
    if let Some(b) = board.as_object_mut() {
        b.insert(me.to_string(), json!(value));
    }
}

fn save_marks(marks: Map<String, Value>) {
    let Some(file) = marks_file() else { return };
    let tmp = file.with_extension("json.tmp");
    if std::fs::write(&tmp, Value::Object(marks).to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// Messages for `me` it has not read (past `last`): to it, or to everyone, not its own.
pub fn pending<'a>(all: &'a [Msg], me: &str, last: u64) -> Vec<&'a Msg> {
    all.iter().filter(|m| m.id > last && m.concerns(me)).collect()
}

/// Every message of this project's board and each name's last read id.
pub fn snapshot(names: &[String]) -> (Vec<Msg>, Vec<u64>) {
    let Ok(path) = board_path() else { return (Vec::new(), vec![0; names.len()]) };
    let marks = load_marks();
    let last = names.iter().map(|n| last_read(&marks, &path, n)).collect();
    (read(&path).unwrap_or_default(), last)
}

/// Marks this project's board read for `me` up to message `id`.
pub fn mark_read_to(me: &str, id: u64) {
    if let Ok(path) = board_path() {
        mark_read(&path, me, id);
    }
}

/// For the hooks: the unread messages for `me`, rendered, and marked read.
/// Cheap when nothing changed: the board's mtime is stamped per agent in the
/// marks file and an unchanged board is not parsed. None: nothing new.
pub fn deliver(me: &str) -> Option<String> {
    if me == USER {
        return None;
    }
    let path = board_path().ok()?;
    let mtime = std::fs::metadata(&path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
    let mut marks = load_marks();
    let seen = format!("{}@seen", path.to_string_lossy());
    if marks.get(&seen).and_then(|b| b.get(me)).and_then(Value::as_u64) == Some(mtime) {
        return None;
    }
    let all = read(&path).ok()?;
    let hits = pending(&all, me, last_read(&marks, &path, me));
    set_mark(&mut marks, seen, me, mtime);
    if let Some(max) = hits.iter().map(|m| m.id).max() {
        set_mark(&mut marks, path.to_string_lossy().into_owned(), me, max);
    }
    save_marks(marks);
    (!hits.is_empty()).then(|| render(&hits, local_offset()))
}

/// Unread messages that `me` should know about: to it, to everyone from the
/// user, and open asks to everyone. Returns (count, from the user).
fn unread_for(all: &[Msg], me: &str, last: u64) -> (usize, usize) {
    let answered = |id: u64| all.iter().any(|m| m.re == Some(id));
    let hits = all.iter().filter(|m| {
        m.id > last
            && m.from != me
            && (m.to.as_deref() == Some(me)
                || (m.to.is_none() && (m.from == USER || (m.kind == "ask" && !answered(m.id)))))
    });
    hits.fold((0, 0), |(n, u), m| (n + 1, u + usize::from(m.from == USER)))
}

/// The one-line stderr notice other humle commands print when the board has
/// something for this agent; None when there is no board or nothing new.
pub fn notice() -> Option<String> {
    let path = board_path().ok()?;
    if !path.exists() {
        return None;
    }
    let me = live::agent();
    if me == USER {
        return None; // the user reads the board in the live view
    }
    let all = read(&path).ok()?;
    let (n, from_user) = unread_for(&all, &me, last_read(&load_marks(), &path, &me));
    (n > 0).then(|| {
        let who = if from_user > 0 { format!(" ({from_user} from you)") } else { String::new() };
        format!("humle: {n} new on the board{who}: humle msg --new")
    })
}


/// For `humle resume`: what `me` has not read yet that concerns it, plus asks
/// to everyone nobody answered. Leaves the read mark alone. None: nothing.
pub fn brief(me: &str) -> Option<String> {
    let path = board_path().ok()?;
    let all = read(&path).ok()?;
    let last = last_read(&load_marks(), &path, me);
    let answered = |id: u64| all.iter().any(|m| m.re == Some(id));
    let hits: Vec<&Msg> = all
        .iter()
        .filter(|m| m.concerns(me) && (m.id > last || (m.kind == "ask" && m.to.is_none() && !answered(m.id))))
        .collect();
    if hits.is_empty() {
        return None;
    }
    let skip = hits.len().saturating_sub(8);
    let mut out = render(&hits[skip..], local_offset());
    if skip > 0 {
        out = format!("({skip} older: humle msg --new)\n{out}");
    }
    Some(out)
}

/* ------------------------------ commands ------------------------------ */

/// Seconds east of UTC for clock times (`date +%z`; UTC if that fails).
fn local_offset() -> i64 {
    let out = std::process::Command::new("date").arg("+%z").output().ok();
    let z = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let (sign, digits) = match z.as_bytes().first() {
        Some(b'-') => (-1, &z[1..]),
        Some(b'+') => (1, &z[1..]),
        _ => return 0,
    };
    if digits.len() != 4 {
        return 0;
    }
    let (h, m): (i64, i64) = (digits[..2].parse().unwrap_or(0), digits[2..].parse().unwrap_or(0));
    sign * (h * 3600 + m * 60)
}

fn render(msgs: &[&Msg], offset_s: i64) -> String {
    let mut out = String::new();
    for m in msgs {
        out += &m.line(offset_s);
        out.push('\n');
    }
    out
}

pub enum Cmd {
    /// The last messages (`all`: every one).
    Show { all: bool },
    /// What is new for this agent since it last read; marks it read.
    New,
    Post { text: String, to: Option<String>, ask: bool, re: Option<u64> },
}

/// `humle msg ...`
pub fn run(cmd: Cmd) -> anyhow::Result<String> {
    let path = board_path()?;
    let me = live::agent();
    match cmd {
        Cmd::Post { text, to, ask, re } => {
            let m = append(&path, &me, to.as_deref(), if ask { "ask" } else { "msg" }, re, &text)?;
            // what it answered or wrote below is read by now
            mark_read(&path, &me, m.id);
            Ok(match &m.to {
                Some(to) => format!("posted #{} → {to}\n", m.id),
                None => format!("posted #{}\n", m.id),
            })
        }
        Cmd::Show { all } => {
            let msgs = read(&path)?;
            if msgs.is_empty() {
                return Ok("the board is empty: humle msg \"text\" [--to name] [--ask] [--re id]\n".to_string());
            }
            let start = if all { 0 } else { msgs.len().saturating_sub(TAIL) };
            let shown: Vec<&Msg> = msgs[start..].iter().collect();
            let mut out = String::new();
            if start > 0 {
                out += &format!("({start} older: --all)\n");
            }
            out += &render(&shown, local_offset());
            // everything up to the end is seen, unless something unread fell off the top
            let last = last_read(&load_marks(), &path, &me);
            if !msgs[..start].iter().any(|m| m.id > last && m.concerns(&me)) {
                mark_read(&path, &me, msgs.last().map_or(0, |m| m.id));
            }
            Ok(out)
        }
        Cmd::New => {
            let msgs = read(&path)?;
            let last = last_read(&load_marks(), &path, &me);
            let new: Vec<&Msg> = msgs.iter().filter(|m| m.id > last && m.concerns(&me)).collect();
            if let Some(max) = msgs.last() {
                mark_read(&path, &me, max.id);
            }
            if new.is_empty() {
                return Ok("nothing new\n".to_string());
            }
            Ok(render(&new, local_offset()))
        }
    }
}

/* ------------------------------ live view ------------------------------ */

/// `/humle-board.json`: `{"messages": [...]}` (the last 200) of `root`; None
/// when that project has no board.
pub fn json_for(root: Option<&str>) -> Option<Vec<u8>> {
    let text = std::fs::read_to_string(path_for(root)?).ok()?;
    let msgs = parse(&text);
    let tail = &msgs[msgs.len().saturating_sub(WEB_TAIL)..];
    serde_json::to_vec(&json!({"messages": tail.iter().map(Msg::to_json).collect::<Vec<_>>()})).ok()
}

/// Posts `text` from `from` (to `to`, or everyone) on the board of the project
/// around the working directory.
pub fn post(from: &str, to: Option<&str>, text: &str) -> anyhow::Result<()> {
    append(&board_path()?, from, to, "msg", None, text).map(|_| ())
}
/// The live view's message box: the user ("you") posts to the board of `root`
/// (created if missing). `to` empty or "all": everyone; `kind` defaults to msg.
pub fn web(root: Option<&str>, text: &str, to: Option<&str>, re: Option<u64>, kind: Option<&str>) -> anyhow::Result<()> {
    let path = path_for(root).context("no project")?;
    if !path.parent().is_some_and(Path::is_dir) {
        bail!("no project at {}", path.parent().unwrap_or(&path).display());
    }
    append(&path, USER, to, kind.filter(|k| !k.is_empty()).unwrap_or("msg"), re, text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: u64, from: &str, to: Option<&str>, kind: &str, re: Option<u64>, text: &str) -> Msg {
        Msg { id, ts: 0, from: from.into(), to: to.map(Into::into), kind: kind.into(), re, text: text.into() }
    }

    #[test]
    fn line_format() {
        // 12:04 UTC
        let mut m = msg(3, "core", Some("ui"), "ask", None, "which port?");
        m.ts = (12 * 3600 + 4 * 60) * 1000;
        assert_eq!(m.line(0), "#3 12:04 core → ui  ? which port?");
        assert_eq!(m.line(3600), "#3 13:04 core → ui  ? which port?");
        let mut r = msg(4, "ui", None, "msg", Some(3), "8080\nand the second line\n");
        r.ts = m.ts;
        assert_eq!(r.line(0), "#4 12:04 ui  ↳#3 8080\n    and the second line");
        let plain = msg(5, "you", None, "msg", None, "hi");
        assert_eq!(plain.line(0), "#5 00:00 you  hi");
    }

    #[test]
    fn json_round_trip() {
        let m = msg(7, "graph", Some("you"), "done", Some(2), "line \"one\"\nline two");
        let back = Msg::from_json(&serde_json::from_str(&m.to_json().to_string()).unwrap()).unwrap();
        assert_eq!(back, m);
        let text = format!("{}\nnot json\n\n{}\n", m.to_json(), msg(8, "a", None, "msg", None, "x").to_json());
        let all = parse(&text);
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].to, None);
    }

    #[test]
    fn append_numbers_and_routes_replies() {
        let dir = std::env::temp_dir().join(format!("humle-board-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let _ = std::fs::remove_file(&path);
        let a = append(&path, "core", None, "ask", None, "  who owns ui.rs?  ").unwrap();
        assert_eq!((a.id, a.text.as_str(), a.to.as_deref()), (1, "who owns ui.rs?", None));
        let b = append(&path, "ui", None, "msg", Some(1), "me").unwrap();
        assert_eq!((b.id, b.to.as_deref(), b.re), (2, Some("core"), Some(1)));
        let c = append(&path, "core", Some("all"), "msg", None, "thanks").unwrap();
        assert_eq!(c.to, None);
        assert!(append(&path, "core", None, "msg", Some(99), "x").is_err());
        assert!(append(&path, "core", None, "msg", None, "  ").is_err());
        assert!(append(&path, "core", None, "shout", None, "x").is_err());
        assert_eq!(read(&path).unwrap(), vec![a, b, c]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unread_counts() {
        let all = vec![
            msg(1, "you", None, "msg", None, "hello all"),
            msg(2, "ui", None, "msg", None, "fyi"),
            msg(3, "ui", Some("core"), "msg", None, "for core"),
            msg(4, "graph", None, "ask", None, "open ask"),
            msg(5, "ui", None, "ask", None, "answered ask"),
            msg(6, "docs", None, "msg", Some(5), "answer"),
            msg(7, "core", None, "ask", None, "my own ask"),
            msg(8, "ui", Some("graph"), "msg", None, "not mine"),
        ];
        // 1 (user to all), 3 (to me), 4 (open ask); not 2, 5, 6, 7, 8
        assert_eq!(unread_for(&all, "core", 0), (3, 1));
        assert_eq!(unread_for(&all, "core", 3), (1, 0));
        assert_eq!(unread_for(&all, "core", 8), (0, 0));
        // --new shows everything to me or everyone that is not my own
        let new: Vec<u64> = all.iter().filter(|m| m.concerns("core")).map(|m| m.id).collect();
        assert_eq!(new, vec![1, 2, 3, 4, 5, 6]);
    }
}
