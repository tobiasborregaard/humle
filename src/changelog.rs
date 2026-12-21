//! `humle changelog [--prompt] [--since <rev>]`: the material for release
//! notes (the plan board's done items with owners and notes, and the commits
//! since the plan began), or with `--prompt` a self-contained prompt for a
//! fresh Claude session that turns it into CHANGELOG.md.
//!
//! Contract: `humle changelog --prompt` prints the prompt on stdout and exits
//! 0 (the supervisor shells out to exactly that).

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use crate::plan::{self, Plan, State};

/// Commits listed at most.
const MAX_COMMITS: usize = 300;
/// Without any idea where the plan began: this many recent commits.
const FALLBACK_COMMITS: usize = 30;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// Where the commit list starts, and how that was found.
#[derive(Debug, PartialEq)]
pub enum Since {
    Rev(String, &'static str),
    /// No start known: the last [`FALLBACK_COMMITS`] commits.
    Recent,
}

/// The start of the plan: `--since`, else the `<!-- humle started -->` record
/// `humle plan new` writes, else the last commit that changed the plan's
/// title (when plan.hml is tracked), else the parent of the oldest commit the
/// done items' notes mention.
pub fn since(dir: &Path, plan: Option<&Plan>, plan_file: &Path, given: Option<&str>) -> Since {
    if let Some(g) = given {
        return Since::Rev(g.to_string(), "--since");
    }
    let exists = |rev: &str| git(dir, &["rev-parse", "--verify", "-q", &format!("{rev}^{{commit}}")]).is_some();
    if let Some(s) = plan.and_then(Plan::started).filter(|s| exists(s)) {
        return Since::Rev(s.to_string(), "plan start");
    }
    if let (Some(pdir), Some(name)) = (plan_file.parent(), plan_file.file_name().and_then(|n| n.to_str()))
        && let Some(h) = git(pdir, &["log", "-1", "--format=%H", "-G", "^# ", "--", name]).filter(|h| !h.is_empty())
    {
        return Since::Rev(format!("{h}^"), "plan title commit");
    }
    // `#3 ... — 65f1b73, tests pass`: notes often name the commit
    let mut shas: Vec<String> = plan
        .into_iter()
        .flat_map(Plan::items)
        .filter(|i| i.state == State::Done)
        .filter_map(|i| i.note.as_deref())
        .flat_map(|n| n.split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|w| (7..=40).contains(&w.len()) && w.chars().all(|c| c.is_ascii_hexdigit()) && w.chars().any(|c| c.is_ascii_digit()))
        .filter_map(|w| git(dir, &["rev-parse", "--verify", "-q", &format!("{w}^{{commit}}")]))
        .collect();
    // the oldest one HEAD contains (branch commits may have been cherry-picked)
    shas.sort();
    shas.dedup();
    shas.retain(|s| git(dir, &["merge-base", "--is-ancestor", s, "HEAD"]).is_some());
    let time = |sha: &str| git(dir, &["log", "-1", "--format=%ct", sha]).and_then(|t| t.parse::<u64>().ok()).unwrap_or(u64::MAX);
    let oldest = shas.iter().min_by_key(|s| time(s));
    match oldest {
        Some(o) if exists(&format!("{o}^")) => Since::Rev(format!("{o}^"), "oldest commit in the notes"),
        _ => Since::Recent,
    }
}

/// The material: done items, then commits.
pub fn material(given_since: Option<&str>) -> anyhow::Result<String> {
    let dir = match crate::live::project_root() {
        Some(r) => r,
        None => std::env::current_dir()?,
    };
    let plan_file = plan::plan_path()?;
    let plan = plan::read(&plan_file)?;
    let since = since(&dir, plan.as_ref(), &plan_file, given_since);
    Ok(render(plan.as_ref(), &since, &commits(&dir, &since)))
}

fn commits(dir: &Path, since: &Since) -> Vec<String> {
    let n = format!("-{}", MAX_COMMITS + 1);
    let log = match since {
        Since::Rev(r, _) => git(dir, &["log", "--oneline", "--no-merges", &n, &format!("{r}..HEAD")]),
        Since::Recent => git(dir, &["log", "--oneline", "--no-merges", &format!("-{FALLBACK_COMMITS}")]),
    };
    log.unwrap_or_default().lines().map(str::to_string).collect()
}

pub fn render(plan: Option<&Plan>, since: &Since, commits: &[String]) -> String {
    let mut out = String::new();
    match plan {
        Some(p) => {
            let _ = writeln!(out, "Plan: {}", p.title().unwrap_or("(untitled)"));
            let done: Vec<_> = p.items().filter(|i| i.state == State::Done).collect();
            let _ = writeln!(out, "Done items ({}):", done.len());
            for i in done {
                let mut line = format!("- {}", i.text);
                if let Some(o) = &i.owner {
                    line += &format!(" [@{o}]");
                }
                if let Some(n) = &i.note {
                    line += &format!(" — {n}");
                }
                let _ = writeln!(out, "{line}");
            }
            let open = p.open_count();
            if open > 0 {
                let _ = writeln!(out, "({open} items still open: not part of this release)");
            }
        }
        None => out.push_str("No plan board (plan.hml): the commits are all there is.\n"),
    }
    match since {
        Since::Rev(r, how) => {
            let short: String = r.chars().take(12).collect();
            let _ = writeln!(out, "\nCommits since {short} ({how}), newest first ({}):", commits.len().min(MAX_COMMITS));
        }
        Since::Recent => {
            let _ = writeln!(out, "\nRecent commits (where the plan began is unknown; pass --since <rev>), newest first:");
        }
    }
    for c in commits.iter().take(MAX_COMMITS) {
        let _ = writeln!(out, "  {c}");
    }
    if commits.len() > MAX_COMMITS {
        let _ = writeln!(out, "  (more commits not shown)");
    }
    if commits.is_empty() {
        out.push_str("  (none)\n");
    }
    out
}

/// The prompt for the release-notes agent: self-contained, material included.
pub fn prompt(material: &str) -> String {
    format!(
        "You are the release-notes agent. First run `humle agent release-notes --task \"update CHANGELOG.md\"`.\n\
         \n\
         Here is the material (the plan board's done items with who did them and their notes, and the commits since the plan began):\n\
         \n\
         <material>\n{}</material>\n\
         \n\
         Update CHANGELOG.md in the project root (create it if missing) in Keep a Changelog style (https://keepachangelog.com): \
         a `# Changelog` heading, newest release on top, an `## [Unreleased]` section (or the version the latest commit names, \
         e.g. \"Release 1.2.0\", with today's date) grouped under `### Added`, `### Changed`, `### Fixed` (and `### Removed` if needed). \
         Keep every existing entry below untouched.\n\
         \n\
         Rules:\n\
         - Write for users: what they can now do or what behaves differently, one line each, not commit subjects or internal refactors.\n\
         - Merge items and commits that describe the same change; leave out pure chores (formatting, CI, merges) unless users notice them.\n\
         - Do not invent anything that is not in the material: no features, numbers, versions or credits it does not state. \
         When something is unclear, read the commit (`git show --stat <sha>`) rather than guess.\n\
         - Change only CHANGELOG.md.\n\
         \n\
         When it is written, finish with `humle agent --done`.\n",
        material
    )
}

/// `humle changelog [--prompt] [--since <rev>]`
pub fn run(want_prompt: bool, since: Option<&str>) -> anyhow::Result<String> {
    let m = material(since)?;
    Ok(if want_prompt { prompt(&m) } else { m })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: &str = "# Release 2\n<!-- humle started abc1234 -->\n\n## Plan\n- [x] #1 Login form @ui — 1a2b3c4, tested\n- [ ] #2 Logout\n- [-] #3 Dark mode — later\n";

    #[test]
    fn started_record_is_read() {
        let p = Plan::parse(BOARD);
        assert_eq!(p.started(), Some("abc1234"));
        assert_eq!(p.title(), Some("Release 2"));
    }

    #[test]
    fn render_lists_done_items_and_commits() {
        let p = Plan::parse(BOARD);
        let out = render(Some(&p), &Since::Rev("abc1234".into(), "plan start"), &["1a2b3c4 Add login form".into()]);
        assert!(out.contains("Plan: Release 2\nDone items (1):\n- Login form [@ui] — 1a2b3c4, tested\n"), "{out}");
        assert!(out.contains("(1 items still open"));
        assert!(!out.contains("Dark mode"));
        assert!(out.contains("Commits since abc1234 (plan start), newest first (1):\n  1a2b3c4 Add login form\n"));
        let none = render(None, &Since::Recent, &[]);
        assert!(none.contains("No plan board") && none.contains("(none)"));
    }

    #[test]
    fn prompt_is_self_contained() {
        let p = prompt("MATERIAL\n");
        assert!(p.starts_with("You are the release-notes agent"));
        assert!(p.contains("<material>\nMATERIAL\n</material>"));
        assert!(p.contains("CHANGELOG.md") && p.contains("Keep a Changelog") && p.contains("humle agent --done"));
    }

    #[test]
    fn given_since_wins() {
        assert_eq!(since(Path::new("/nonexistent"), None, Path::new("/nonexistent/plan.hml"), Some("v1.0")), Since::Rev("v1.0".into(), "--since"));
        assert_eq!(since(Path::new("/nonexistent"), None, Path::new("/nonexistent/plan.hml"), None), Since::Recent);
    }
}
