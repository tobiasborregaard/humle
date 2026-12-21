//! The plan board: one `plan.hml` per repo (in its main checkout, so every
//! worktree shares it) that agents work from. Plain Markdown:
//! `# title`, then `## Plan`, `## Found`, `## Bugs` with items
//! `- [S] #ID text[ @owner][ (by name)][ — note]`. Hand edits and unknown
//! sections survive a rewrite; items are written in the canonical form.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, bail};
use serde_json::{Value, json};

use crate::live;

pub const FILE: &str = "plan.hml";
/// The sections humle writes to, in this order.
const KNOWN: [&str; 3] = ["Plan", "Found", "Bugs"];
const NOTE_SEP: &str = " — ";
/// `humle plan` collapses the done items of a section to one line past this many.
const DONE_SHOWN: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Todo,
    Doing,
    Done,
    /// Not going to be done (the user or an agent skipped it); `[-]`.
    Skipped,
}

impl State {
    fn mark(self) -> char {
        match self {
            State::Todo => ' ',
            State::Doing => '~',
            State::Done => 'x', State::Skipped => '-',
        }
    }
    fn name(self) -> &'static str {
        match self {
            State::Todo => "todo",
            State::Doing => "doing",
            State::Done => "done", State::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub indent: String,
    pub id: Option<u32>,
    pub state: State,
    pub text: String,
    pub owner: Option<String>,
    pub by: Option<String>,
    pub note: Option<String>,
}

impl Item {
    fn new(text: &str, by: Option<String>) -> Item {
        Item { indent: String::new(), id: None, state: State::Todo, text: text.trim().to_string(), owner: None, by, note: None }
    }

    /// `#2 [~] text @ui (by core) — note`, as `humle plan` prints it.
    pub fn compact(&self) -> String {
        let mut s = match self.id {
            Some(id) => format!("#{id} [{}] {}", self.state.mark(), self.text),
            None => format!("[{}] {}", self.state.mark(), self.text),
        };
        if let Some(o) = &self.owner {
            s += &format!(" @{o}");
        }
        if let Some(b) = &self.by {
            s += &format!(" (by {b})");
        }
        if let Some(n) = &self.note {
            s += NOTE_SEP;
            s += n;
        }
        s
    }

    fn line(&self) -> String {
        let mut s = format!("{}- [{}] ", self.indent, self.state.mark());
        if let Some(id) = self.id {
            s += &format!("#{id} ");
        }
        s += &self.text;
        if let Some(o) = &self.owner {
            s += &format!(" @{o}");
        }
        if let Some(b) = &self.by {
            s += &format!(" (by {b})");
        }
        if let Some(n) = &self.note {
            s += NOTE_SEP;
            s += n;
        }
        s
    }

    /// An item line: `- [ ] ...`, `* [X] ...`, indented or not.
    fn parse(line: &str) -> Option<Item> {
        let rest = line.trim_start();
        let indent = line[..line.len() - rest.len()].to_string();
        let rest = rest.strip_prefix("- [").or_else(|| rest.strip_prefix("* ["))?;
        let mut chars = rest.chars();
        let mark = chars.next()?;
        let rest = chars.as_str().strip_prefix(']')?;
        let state = match mark {
            ' ' => State::Todo,
            '~' => State::Doing,
            'x' | 'X' => State::Done, '-' => State::Skipped,
            _ => return None,
        };
        let mut rest = rest.trim();
        let mut id = None;
        if let Some(r) = rest.strip_prefix('#') {
            let digits = r.chars().take_while(char::is_ascii_digit).count();
            let after = &r[digits..];
            if digits > 0 && (after.is_empty() || after.starts_with(char::is_whitespace)) {
                id = r[..digits].parse().ok();
                rest = after.trim_start();
            }
        }
        let (mut head, note) = match rest.split_once(NOTE_SEP) {
            Some((h, n)) => (h.trim_end(), Some(n.trim().to_string()).filter(|n| !n.is_empty())),
            None => (rest, None),
        };
        let (mut owner, mut by) = (None, None);
        loop {
            if by.is_none()
                && let Some(h) = head.strip_suffix(')')
                && let Some(i) = h.rfind("(by ")
            {
                let name = h[i + 4..].trim();
                if !name.is_empty() && !name.contains(['(', ')']) {
                    by = Some(name.to_string());
                    head = h[..i].trim_end();
                    continue;
                }
            }
            if owner.is_none()
                && let Some(i) = head.rfind(" @")
            {
                let name = &head[i + 2..];
                if !name.is_empty() && !name.contains(char::is_whitespace) {
                    owner = Some(name.to_string());
                    head = head[..i].trim_end();
                    continue;
                }
            }
            break;
        }
        Some(Item { indent, id, state, text: head.to_string(), owner, by, note })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Item(Item),
    Raw(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub name: String,
    /// The heading line as written (kept for unknown sections).
    heading: String,
    pub entries: Vec<Entry>,
}

impl Section {
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.entries.iter().filter_map(|e| match e {
            Entry::Item(i) => Some(i),
            Entry::Raw(_) => None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    /// Lines before the first `## ` section (the `# title` among them).
    pub preamble: Vec<String>,
    pub sections: Vec<Section>,
    /// Parsing gave items ids the file lacks (hand edits): the next write stores them.
    pub assigned: bool,
}

impl Plan {
    pub fn parse(text: &str) -> Plan {
        let mut plan = Plan::default();
        for line in text.lines() {
            if let Some(name) = line.strip_prefix("## ") {
                plan.sections.push(Section { name: name.trim().to_string(), heading: line.to_string(), entries: Vec::new() });
                continue;
            }
            match plan.sections.last_mut() {
                None => plan.preamble.push(line.to_string()),
                Some(s) => s.entries.push(Item::parse(line).map_or_else(|| Entry::Raw(line.to_string()), Entry::Item)),
            }
        }
        plan.assigned = plan.assign_ids();
        plan
    }

    pub fn new(title: &str) -> Plan {
        let mut plan = Plan { preamble: vec![format!("# {}", title.trim()), String::new()], ..Plan::default() };
        plan.section_mut("Plan");
        plan
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        for l in &self.preamble {
            out += l;
            out.push('\n');
        }
        for s in &self.sections {
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            out += &s.heading;
            out.push('\n');
            for e in &s.entries {
                match e {
                    Entry::Item(i) => out += &i.line(),
                    Entry::Raw(l) => out += l,
                }
                out.push('\n');
            }
            // the blank line before the next heading is written by it
            while out.ends_with("\n\n") {
                out.pop();
            }
        }
        out
    }

    /// The commit the plan began at: `<!-- humle started <sha> -->` in the
    /// preamble, written by `humle plan new` (`humle changelog` starts there).
    pub fn started(&self) -> Option<&str> {
        self.preamble.iter().find_map(|l| l.trim().strip_prefix("<!-- humle started ")?.strip_suffix("-->")).map(str::trim)
    }

    /// Records the commit the plan begins at (replacing an older record).
    fn set_started(&mut self, sha: &str) {
        self.preamble.retain(|l| !l.trim().starts_with("<!-- humle started "));
        let at = self.preamble.iter().position(|l| l.starts_with("# ")).map_or(0, |i| i + 1);
        self.preamble.insert(at, format!("<!-- humle started {sha} -->"));
    }
    pub fn title(&self) -> Option<&str> {
        self.preamble.iter().find_map(|l| l.strip_prefix("# ")).map(str::trim)
    }

    fn set_title(&mut self, title: &str) {
        let line = format!("# {}", title.trim());
        match self.preamble.iter_mut().find(|l| l.starts_with("# ")) {
            Some(l) => *l = line,
            None => self.preamble.insert(0, line),
        }
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.sections.iter().flat_map(Section::items)
    }

    fn items_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        self.sections.iter_mut().flat_map(|s| s.entries.iter_mut()).filter_map(|e| match e {
            Entry::Item(i) => Some(i),
            Entry::Raw(_) => None,
        })
    }

    pub(crate) fn max_id(&self) -> u32 {
        self.items().filter_map(|i| i.id).max().unwrap_or(0)
    }

    /// Gives items without an `#ID` (or with a duplicate one) the next free ids, in file order.
    /// True if anything changed.
    fn assign_ids(&mut self) -> bool {
        let mut next = self.max_id();
        let mut seen = std::collections::HashSet::new();
        let mut changed = false;
        for i in self.items_mut() {
            if i.id.is_none_or(|id| !seen.insert(id)) {
                next += 1;
                i.id = Some(next);
                seen.insert(next);
                changed = true;
            }
        }
        changed
    }

    /// The section named `name` (case ignored), created in its known place if missing.
    fn section_mut(&mut self, name: &str) -> &mut Section {
        if let Some(i) = self.sections.iter().position(|s| s.name.eq_ignore_ascii_case(name)) {
            return &mut self.sections[i];
        }
        let rank = KNOWN.iter().position(|k| *k == name).unwrap_or(KNOWN.len());
        // after the last section that comes before it in KNOWN order, else first known after it
        let at = self
            .sections
            .iter()
            .rposition(|s| KNOWN.iter().position(|k| k.eq_ignore_ascii_case(&s.name)).is_some_and(|r| r < rank))
            .map(|i| i + 1)
            .or_else(|| self.sections.iter().position(|s| KNOWN.iter().any(|k| k.eq_ignore_ascii_case(&s.name))))
            .unwrap_or(self.sections.len());
        self.sections.insert(at, Section { name: name.to_string(), heading: format!("## {name}"), entries: Vec::new() });
        &mut self.sections[at]
    }

    /// Appends an item to a section (after its last item); returns its id.
    pub fn add(&mut self, section: &str, text: &str, by: Option<String>) -> u32 {
        let id = self.max_id() + 1;
        let mut item = Item::new(text, by);
        item.id = Some(id);
        let s = self.section_mut(section);
        let at = s.entries.iter().rposition(|e| matches!(e, Entry::Item(_))).map_or(s.entries.len(), |i| i + 1);
        // keep a trailing blank / comment after the items where it was
        let at = if at == 0 { s.entries.iter().take_while(|e| matches!(e, Entry::Raw(l) if !l.trim().is_empty())).count() } else { at };
        s.entries.insert(at, Entry::Item(item));
        id
    }

    pub fn get(&self, id: u32) -> Option<&Item> {
        self.items().find(|i| i.id == Some(id))
    }

    fn get_mut(&mut self, id: u32) -> anyhow::Result<&mut Item> {
        self.items_mut().find(|i| i.id == Some(id)).with_context(|| format!("no item #{id} on the plan board"))
    }

    /// The first todo item: Plan, then Found, then Bugs, then any other section.
    pub fn first_open(&self) -> Option<&Item> {
        self.open_items().into_iter().next()
    }

    /// Every todo item, in the order `first_open` hands them out.
    pub fn open_items(&self) -> Vec<&Item> {
        let rank = |s: &Section| KNOWN.iter().position(|k| k.eq_ignore_ascii_case(&s.name)).unwrap_or(KNOWN.len());
        let mut order: Vec<&Section> = self.sections.iter().collect();
        order.sort_by_key(|s| rank(s));
        order.into_iter().flat_map(Section::items).filter(|i| i.state == State::Todo).collect()
    }

    pub fn open_count(&self) -> usize {
        self.items().filter(|i| matches!(i.state, State::Todo | State::Doing)).count()
    }

    pub fn take(&mut self, id: u32, me: &str, force: bool) -> anyhow::Result<Item> {
        let item = self.get_mut(id)?;
        if !force {
            if matches!(item.state, State::Done | State::Skipped) {
                bail!("#{id} is {} already (--force to reopen it)", item.state.name());
            }
            if item.state == State::Doing && item.owner.as_deref().is_some_and(|o| o != me) {
                bail!("#{id} is taken by {} (--force to take it over)", item.owner.as_deref().unwrap_or("?"));
            }
        }
        item.state = State::Doing;
        item.owner = Some(me.to_string());
        Ok(item.clone())
    }

    pub fn done(&mut self, id: u32, me: &str, note: Option<&str>) -> anyhow::Result<Item> {
        let item = self.get_mut(id)?;
        item.state = State::Done;
        if item.owner.is_none() {
            item.owner = Some(me.to_string());
        }
        if let Some(n) = note.map(str::trim).filter(|n| !n.is_empty()) {
            item.note = Some(n.replace('\n', " "));
        }
        Ok(item.clone())
    }

    pub fn drop_item(&mut self, id: u32) -> anyhow::Result<Item> {
        let item = self.get_mut(id)?;
        item.state = State::Todo;
        item.owner = None;
        Ok(item.clone())
    }


    /// `[-]`: it will not be done; `note` says why.
    pub fn skip(&mut self, id: u32, note: Option<&str>) -> anyhow::Result<Item> {
        let item = self.get_mut(id)?;
        item.state = State::Skipped;
        if let Some(n) = note.map(str::trim).filter(|n| !n.is_empty()) {
            item.note = Some(n.replace('\n', " "));
        }
        Ok(item.clone())
    }

    /// New text for an item (owner, state and note stay).
    pub fn edit(&mut self, id: u32, text: &str) -> anyhow::Result<Item> {
        let text = text.replace('\n', " ");
        if text.trim().is_empty() {
            bail!("empty text; use `humle plan rm {id}` to delete the item");
        }
        let item = self.get_mut(id)?;
        item.text = text.trim().to_string();
        Ok(item.clone())
    }

    /// Deletes an item.
    pub fn remove(&mut self, id: u32) -> anyhow::Result<Item> {
        for s in &mut self.sections {
            if let Some(pos) = s.entries.iter().position(|e| matches!(e, Entry::Item(i) if i.id == Some(id)))
                && let Entry::Item(i) = s.entries.remove(pos)
            {
                return Ok(i);
            }
        }
        bail!("no item #{id}")
    }

    /// Takes the first todo item, if any.
    pub fn next(&mut self, me: &str) -> Option<Item> {
        let id = self.first_open()?.id?;
        self.take(id, me, true).ok()
    }

    /// The board as `humle plan` prints it.
    pub fn render(&self) -> String {
        let plan_items: Vec<&Item> = self.sections.iter().filter(|s| s.name.eq_ignore_ascii_case("Plan")).flat_map(Section::items).collect();
        let plan_items: Vec<&Item> = plan_items.into_iter().filter(|i| i.state != State::Skipped).collect();
        let done = plan_items.iter().filter(|i| i.state == State::Done).count();
        let mut out = format!("{} ({done}/{} done)\n", self.title().unwrap_or("Plan board"), plan_items.len());
        for s in &self.sections {
            let items: Vec<&Item> = s.items().collect();
            if items.is_empty() {
                continue;
            }
            out += &format!("## {}\n", s.name);
            let (finished, open): (Vec<&Item>, Vec<&Item>) = items.into_iter().partition(|i| matches!(i.state, State::Done | State::Skipped));
            for i in &open {
                out += &i.compact();
                out.push('\n');
            }
            if finished.len() > DONE_SHOWN {
                out += &format!("({} done)\n", finished.len());
            } else {
                for i in &finished {
                    out += &i.compact();
                    out.push('\n');
                }
            }
        }
        out
    }

    pub fn to_json(&self, path: &Path, updated: u64) -> Value {
        let sections: Vec<Value> = self
            .sections
            .iter()
            .map(|s| {
                let items: Vec<Value> = s
                    .items()
                    .map(|i| json!({ "id": i.id, "state": i.state.name(), "text": i.text, "owner": i.owner, "by": i.by, "note": i.note }))
                    .collect();
                json!({ "name": s.name, "items": items })
            })
            .collect();
        json!({ "path": path.display().to_string(), "title": self.title(), "updated": updated, "sections": sections })
    }
}

/* ------------------------------ the file ------------------------------ */

/// `plan.hml` of the project around the working directory (in its main checkout).
pub fn plan_path() -> anyhow::Result<PathBuf> {
    let root = match live::project_root() {
        Some(r) => r,
        None => std::env::current_dir()?,
    };
    Ok(live::main_checkout(&root).join(FILE))
}

/// Held while reading-modifying-writing `plan.hml` (or appending to the board):
/// `<file>.lock` next to it; removes the lock file when dropped.
pub(crate) struct Lock(PathBuf);

impl Lock {
    pub(crate) fn take(file: &Path) -> anyhow::Result<Lock> {
        let mut name = file.file_name().unwrap_or_default().to_os_string();
        name.push(".lock");
        let path = file.with_file_name(name);
        let start = std::time::Instant::now();
        loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(Lock(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let age = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
                    if age.is_some_and(|a| a > Duration::from_secs(10)) {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    if start.elapsed() > Duration::from_secs(2) {
                        bail!("{} is held by another agent (remove it if stale)", path.display());
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(e) => return Err(e).with_context(|| format!("cannot create {}", path.display())),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn read(path: &Path) -> anyhow::Result<Option<Plan>> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(Plan::parse(&t))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn write(path: &Path, plan: &Plan) -> anyhow::Result<()> {
    let tmp = path.with_extension("hml.tmp");
    std::fs::write(&tmp, plan.serialize()).with_context(|| format!("cannot write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))?;
    live::edited(path, None);
    Ok(())
}

/// Runs `f` on the board under the lock and writes it back.
pub(crate) fn modify<T>(path: &Path, f: impl FnOnce(&mut Plan) -> anyhow::Result<T>) -> anyhow::Result<T> {
    let _lock = Lock::take(path)?;
    let mut plan = read(path)?.with_context(|| format!("no plan board yet ({}): start one with `humle plan new \"title\"`", path.display()))?;
    let out = f(&mut plan)?;
    write(path, &plan)?;
    Ok(out)
}

/* ------------------------------ commands ------------------------------ */

pub enum Cmd {
    Show,
    New { title: String, force: bool },
    Add { text: String, section: &'static str },
    Take { id: u32, force: bool },
    Done { id: u32, note: Option<String> },
    Drop { id: u32 },
    Next,
    Skip { id: u32, note: Option<String> },
    Edit { id: u32, text: String },
    Rm { id: u32 },
}

/// `humle plan ...`
pub fn run(cmd: Cmd) -> anyhow::Result<String> {
    let path = plan_path()?;
    let me = live::agent();
    match cmd {
        Cmd::Show => {
            let Some(mut plan) = read(&path)? else {
                return Ok(format!("no plan board ({}); start one with `humle plan new \"title\"` and tasks on stdin\n", path.display()));
            };
            // hand-added items get their ids now, so everyone sees the same numbers
            if plan.assigned {
                plan = modify(&path, |p| Ok(p.clone()))?;
            }
            Ok(plan.render())
        }
        Cmd::New { title, force } => {
            let stdin = if std::io::stdin().is_terminal() { String::new() } else { crate::edit::read_stdin()? };
            let tasks = parse_tasks(&stdin);
            let _lock = Lock::take(&path)?;
            let mut plan = match read(&path)? {
                Some(old) if old.open_count() > 0 && !force => {
                    bail!("{} has {} open items; finish them or pass --force to add to it", path.display(), old.open_count())
                }
                Some(mut old) if force => {
                    if old.title() != Some(title.trim()) {
                        old.preamble.retain(|l| !l.trim().starts_with("<!-- humle started "));
                    }
                    old.set_title(&title);
                    old
                }
                _ => Plan::new(&title),
            };
            // a new plan (or a new title on an old one) starts the changelog here
            if plan.started().is_none()
                && let Some(head) = head_sha(path.parent().unwrap_or(Path::new(".")))
            {
                plan.set_started(&head);
            }
            for t in &tasks {
                plan.add("Plan", t, None);
            }
            write(&path, &plan)?;
            Ok(plan.render())
        }
        Cmd::Add { text, section } => {
            if text.trim().is_empty() {
                bail!("nothing to add");
            }
            let by = (section != "Plan").then(|| me.clone());
            let id = modify(&path, |p| Ok(p.add(section, &text.replace('\n', " "), by)))?;
            Ok(format!("added #{id}\n"))
        }
        Cmd::Take { id, force } => modify(&path, |p| p.take(id, &me, force)).map(|i| format!("{}\n", i.compact())),
        Cmd::Done { id, note } => {
            let (item, next) = modify(&path, |p| {
                let item = p.done(id, &me, note.as_deref())?;
                Ok((item, p.first_open().cloned()))
            })?;
            let mut out = format!("{}\n", item.compact());
            if let Some(n) = next {
                out += &format!("next open: #{} {}\n", n.id.unwrap_or(0), n.text);
                out += "fresh context: the next item is new work; a lead gives it to a new subagent, a main session ends its turn so the user can /clear, then `humle resume <name>`\n";
            }
            Ok(out)
        }
        Cmd::Drop { id } => modify(&path, |p| p.drop_item(id)).map(|i| format!("{}\n", i.compact())),
        Cmd::Skip { id, note } => modify(&path, |p| p.skip(id, note.as_deref())).map(|i| format!("{}\n", i.compact())),
        Cmd::Edit { id, text } => modify(&path, |p| p.edit(id, &text)).map(|i| format!("{}\n", i.compact())),
        Cmd::Rm { id } => modify(&path, |p| p.remove(id)).map(|i| format!("removed {}\n", i.compact())),
        Cmd::Next => Ok(match modify(&path, |p| Ok(p.next(&me)))? {
            Some(i) => format!("{}\n", i.compact()),
            None => "nothing open\n".to_string(),
        }),
    }
}

/// The full sha of HEAD in `dir`, if it is a git repository with commits.
fn head_sha(dir: &Path) -> Option<String> {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(["rev-parse", "--verify", "-q", "HEAD"]).output().ok()?;
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !sha.is_empty()).then_some(sha)
}
/// Task lines for `humle plan new`: one per line, `- ` / `* ` / `- [ ] ` prefixes allowed.
fn parse_tasks(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| {
            let l = l.trim();
            let l = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).unwrap_or(l).trim_start();
            let l = l.strip_prefix("[ ]").or_else(|| l.strip_prefix("[]")).unwrap_or(l);
            l.trim().to_string()
        })
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// `/humle-plan.json`: the board of `root` (None: the project live.json points at).
pub fn json_for(root: Option<&str>) -> Option<Vec<u8>> {
    let root = match root {
        Some(r) => PathBuf::from(r),
        None => {
            let feed: Value = serde_json::from_slice(&std::fs::read(live::live_path()?).ok()?).ok()?;
            PathBuf::from(feed["root"].as_str()?)
        }
    };
    let path = live::main_checkout(&root).join(FILE);
    let text = std::fs::read_to_string(&path).ok()?;
    let updated = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64);
    serde_json::to_vec(&Plan::parse(&text).to_json(&path, updated)).ok()
}


/// One line for the SessionStart hook after `/clear` or a compaction: the
/// open plan board and who holds what. None without a board or open items.
pub fn summary() -> Option<String> {
    let plan = read(&plan_path().ok()?).ok()??;
    let open = plan.open_count();
    if open == 0 {
        return None;
    }
    let doing: Vec<String> = plan
        .items()
        .filter(|i| i.state == State::Doing)
        .map(|i| format!("#{} @{}", i.id.unwrap_or(0), i.owner.as_deref().unwrap_or("?")))
        .collect();
    let doing = if doing.is_empty() { String::new() } else { format!(" (in progress: {})", doing.join(", ")) };
    Some(format!("the plan board \"{}\" has {open} open items{doing}", plan.title().unwrap_or("Plan board")))
}

/// `humle resume [name]`: everything an agent needs to carry on after its
/// context was cleared, in one call: its items on the plan board, the next
/// open one, what the message board holds for it, and the files it touched
/// last. A name given here is registered again (a cleared session is new).
pub fn resume(name: Option<String>) -> anyhow::Result<String> {
    let mut out = String::new();
    if let Some(n) = &name
        && live::agent_env().is_none()
    {
        crate::hook::agent(Some(n.clone()), None)?;
    }
    let me = name.unwrap_or_else(live::agent);
    out += &format!("you are {me}\n");
    match read(&plan_path()?)? {
        Some(plan) => {
            let done = plan.items().filter(|i| i.state == State::Done).count();
            let total = plan.items().filter(|i| i.state != State::Skipped).count();
            out += &format!("plan: {} ({done}/{total} done)\n", plan.title().unwrap_or("Plan board"));
            let mine: Vec<&Item> = plan.items().filter(|i| i.state == State::Doing && i.owner.as_deref() == Some(me.as_str())).collect();
            for i in &mine {
                out += &format!("yours: {}\n", i.compact());
            }
            let recent: Vec<&Item> = plan.items().filter(|i| i.state == State::Done && i.owner.as_deref() == Some(me.as_str())).collect();
            if let Some(i) = recent.last() {
                out += &format!("your last done: {}\n", i.compact());
            }
            if mine.is_empty() {
                match plan.first_open() {
                    Some(n) => out += &format!("next open: {} (humle plan take {})\n", n.compact(), n.id.unwrap_or(0)),
                    None => out += "nothing open on the plan\n",
                }
            }
        }
        None => out += "no plan board\n",
    }
    match crate::board::brief(&me) {
        Some(b) => out += &format!("board (humle msg --new marks these read):\n{b}"),
        None => out += "board: nothing new for you\n",
    }
    let files = recent_files(&me, 12);
    if !files.is_empty() {
        out += &format!("your recent files: {}\n", files.join(" "));
    }
    Ok(out)
}

/// The files `me` read or edited last in this project's live feed, newest first.
fn recent_files(me: &str, max: usize) -> Vec<String> {
    let Some(feed) = live::project_root().and_then(|r| live::project_feed(&r)) else { return Vec::new() };
    let Some(doc) = std::fs::read(feed).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for a in doc["activity"].as_array().into_iter().flatten().rev() {
        if a["agent"].as_str() != Some(me) {
            continue;
        }
        for f in a["edited"].as_array().into_iter().flatten().chain(a["files"].as_array().into_iter().flatten()) {
            if let Some(f) = f.as_str()
                && !out.iter().any(|o| o == f)
            {
                out.push(f.to_string());
            }
        }
        if out.len() >= max {
            break;
        }
    }
    out.truncate(max);
    out
}


/// The live view's plan panel: what the user changes by hand (`op` add, edit,
/// todo, done, skip, rm), written as "you".
pub fn web(root: Option<&str>, op: &str, id: Option<u32>, text: &str, section: Option<&str>) -> anyhow::Result<()> {
    let root = match root {
        Some(r) => PathBuf::from(r),
        None => {
            let feed: Value = serde_json::from_slice(&std::fs::read(live::live_path().context("no live feed")?)?)?;
            PathBuf::from(feed["root"].as_str().context("no project")?)
        }
    };
    let path = live::main_checkout(&root).join(FILE);
    if !path.exists() {
        bail!("no plan board in {}", root.display());
    }
    let need = || id.context("missing id");
    modify(&path, |p| {
        match op {
            "add" => {
                let section = section.unwrap_or("Plan");
                if text.trim().is_empty() {
                    bail!("nothing to add");
                }
                let by = (!section.eq_ignore_ascii_case("Plan")).then(|| "you".to_string());
                p.add(section, &text.replace('\n', " "), by);
            }
            "edit" => drop(p.edit(need()?, text)?),
            "todo" => drop(p.drop_item(need()?)?),
            "done" => drop(p.done(need()?, "you", None)?),
            "skip" => drop(p.skip(need()?, None)?),
            "rm" => drop(p.remove(need()?)?),
            _ => bail!("unknown op {op:?}"),
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: &str = "# Plan board for login rewrite

Some intro text.

## Plan
- [x] #1 Parse the new token format @core — merged in a1b2c3
- [~] #2 Left panel in live.html @ui
- [ ] #3 Document `humle plan` in SKILL.md

## Found
- [ ] #4 refs misses names in macros (by tester)

## Notes
free text the board keeps
- a plain bullet

## Bugs
- [ ] #5 check --changed ignores renamed files (by core)
";

    #[test]
    fn round_trip_keeps_everything() {
        let plan = Plan::parse(BOARD);
        assert!(!plan.assigned);
        assert_eq!(plan.serialize(), BOARD);
        assert_eq!(plan.title(), Some("Plan board for login rewrite"));
        let one = plan.get(1).unwrap();
        assert_eq!((one.state, one.text.as_str(), one.owner.as_deref(), one.note.as_deref()), (State::Done, "Parse the new token format", Some("core"), Some("merged in a1b2c3")));
        let four = plan.get(4).unwrap();
        assert_eq!((four.by.as_deref(), four.owner.as_deref()), (Some("tester"), None));
        assert_eq!(plan.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Plan", "Found", "Notes", "Bugs"]);
    }

    #[test]
    fn hand_edits_get_ids_and_canonical_form() {
        let text = "# t\n\n## Plan\n* [X] #3 shipped it\n- [ ] no id yet\n  - [ ] nested, also no id @bob\n- [ ] #3 duplicate\n- [?] not an item\n";
        let plan = Plan::parse(text);
        assert!(plan.assigned);
        let ids: Vec<u32> = plan.items().filter_map(|i| i.id).collect();
        assert_eq!(ids, [3, 4, 5, 6]);
        assert_eq!(plan.get(5).unwrap().owner.as_deref(), Some("bob"));
        assert_eq!(
            plan.serialize(),
            "# t\n\n## Plan\n- [x] #3 shipped it\n- [ ] #4 no id yet\n  - [ ] #5 nested, also no id @bob\n- [ ] #6 duplicate\n- [?] not an item\n"
        );
        // stable once written
        assert!(!Plan::parse(&plan.serialize()).assigned);
    }

    #[test]
    fn odd_text_is_not_mistaken_for_owner_or_ids() {
        let i = Item::parse("- [ ] #12abc mail foo@bar.com about (by the way) it").unwrap();
        assert_eq!(i.id, None);
        assert_eq!(i.owner, None);
        assert_eq!(i.by, None);
        assert_eq!(i.text, "#12abc mail foo@bar.com about (by the way) it");
        let i = Item::parse("- [~] #7 fix it (by ann) @bo — done-ish — really").unwrap();
        assert_eq!((i.owner.as_deref(), i.by.as_deref(), i.note.as_deref()), (Some("bo"), Some("ann"), Some("done-ish — really")));
    }

    #[test]
    fn add_take_done_next_drop() {
        let mut plan = Plan::new("work");
        assert_eq!(plan.add("Plan", "first", None), 1);
        assert_eq!(plan.add("Bugs", "a bug", Some("core".into())), 2);
        assert_eq!(plan.add("Found", "found it", Some("ui".into())), 3);
        assert_eq!(plan.add("Plan", "second", None), 4);
        assert_eq!(plan.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Plan", "Found", "Bugs"]);

        let t = plan.take(1, "core", false).unwrap();
        assert_eq!((t.state, t.owner.as_deref()), (State::Doing, Some("core")));
        assert!(plan.take(1, "ui", false).unwrap_err().to_string().contains("taken by core"));
        assert!(plan.take(1, "core", false).is_ok());

        // next skips taken items, Plan before Found before Bugs
        assert_eq!(plan.next("ui").unwrap().id, Some(4));
        assert_eq!(plan.next("ui").unwrap().id, Some(3));
        assert_eq!(plan.next("ui").unwrap().id, Some(2));
        assert!(plan.next("ui").is_none());

        let d = plan.done(1, "someone", Some("merged")).unwrap();
        assert_eq!((d.state, d.owner.as_deref(), d.note.as_deref()), (State::Done, Some("core"), Some("merged")));
        assert!(plan.take(1, "core", false).unwrap_err().to_string().contains("done"));
        let d = plan.drop_item(4).unwrap();
        assert_eq!((d.state, d.owner), (State::Todo, None));
        assert_eq!(plan.first_open().unwrap().id, Some(4));
        assert!(plan.done(99, "x", None).is_err());

        let text = plan.serialize();
        assert_eq!(
            text,
            "# work\n\n## Plan\n- [x] #1 first @core — merged\n- [ ] #4 second\n\n## Found\n- [~] #3 found it @ui (by ui)\n\n## Bugs\n- [~] #2 a bug @ui (by core)\n"
        );
        assert_eq!(Plan::parse(&text).serialize(), text);
    }

    #[test]
    fn skip_edit_remove() {
        let mut plan = Plan::new("work");
        let a = plan.add("Plan", "one", None);
        let b = plan.add("Plan", "two", None);
        let c = plan.add("Bugs", "three", Some("core".into()));
        plan.skip(a, Some("not needed")).unwrap();
        assert_eq!(plan.first_open().and_then(|i| i.id), Some(b));
        assert!(plan.take(a, "core", false).is_err());
        plan.edit(b, "two, reworded").unwrap();
        plan.remove(c).unwrap();
        assert!(plan.remove(c).is_err() && plan.edit(b, " ").is_err());
        let text = plan.serialize();
        assert!(text.contains("- [-] #1 one — not needed") && text.contains("#2 two, reworded") && !text.contains("three"), "{text}");
        let back = Plan::parse(&text);
        assert_eq!(back.get(a).map(|i| i.state), Some(State::Skipped));
        assert_eq!(back.open_count(), 1);
        assert!(back.render().starts_with("work (0/1 done)"), "{}", back.render());
    }

    #[test]
    fn render_groups_and_collapses_done() {
        let mut plan = Plan::new("big");
        for n in 0..12 {
            let id = plan.add("Plan", &format!("task {n}"), None);
            plan.done(id, "a", None).unwrap();
        }
        plan.add("Plan", "open one", None);
        let out = plan.render();
        assert_eq!(out, "big (12/13 done)\n## Plan\n#13 [ ] open one\n(12 done)\n");
    }

    #[test]
    fn json_shape() {
        let plan = Plan::parse(BOARD);
        let v = plan.to_json(Path::new("/repo/plan.hml"), 5);
        assert_eq!(v["title"], "Plan board for login rewrite");
        assert_eq!(v["sections"][0]["items"][0], json!({"id": 1, "state": "done", "text": "Parse the new token format", "owner": "core", "by": null, "note": "merged in a1b2c3"}));
        assert_eq!(v["sections"][0]["items"][1]["state"], "doing");
        assert_eq!(v["sections"][2]["items"], json!([]));
    }

    #[test]
    fn new_tasks_accept_bullets() {
        assert_eq!(parse_tasks("- [ ] one\n* two\n\nthree\n- four\n"), ["one", "two", "three", "four"]);
    }
}
