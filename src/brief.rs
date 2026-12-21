//! The project brief: `.humle/project.md` in the main checkout, a short
//! hand-written (agent-written) description of the project that every new
//! session gets from the SessionStart hook, so agents do not rediscover the
//! architecture each time.
//!
//! - `humle brief`: print it (or say it is missing).
//! - `humle brief --prompt`: how to write it.
//! - `humle brief --claim`: take the writer's claim (`.humle/project.md.lock`,
//!   expires after [`CLAIM_TTL`]) so only the first agent writes it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, bail};

use crate::live;

pub const FILE: &str = ".humle/project.md";
/// A claim older than this is abandoned: another agent may take it.
pub const CLAIM_TTL: Duration = Duration::from_secs(15 * 60);
/// What the hook injects at most.
const MAX_LINES: usize = 60;
const MAX_BYTES: usize = 4096;
/// Commits since the brief last changed after which it is called stale.
const STALE_COMMITS: u64 = 50;

/// The main checkout of the project around the working directory.
pub fn project_dir() -> anyhow::Result<PathBuf> {
    let root = match live::project_root() {
        Some(r) => r,
        None => std::env::current_dir()?,
    };
    Ok(live::main_checkout(&root))
}

fn lock_path(brief: &Path) -> PathBuf {
    brief.with_file_name("project.md.lock")
}

/// Age of the writer's claim, when one is held and not expired.
fn fresh_claim(brief: &Path) -> Option<Duration> {
    let age = std::fs::metadata(lock_path(brief)).and_then(|m| m.modified()).ok()?.elapsed().unwrap_or_default();
    (age < CLAIM_TTL).then_some(age)
}

/// The instruction for writing the brief.
pub fn prompt() -> String {
    format!(
        "Write the project brief {FILE} (in the main checkout; create .humle/ if needed):\n\
         1. Run `humle overview` and `humle map` (map subdirectories for signatures; `humle deps` for the import graph).\n\
         2. Write at most {MAX_LINES} lines of Markdown, plain and factual:\n\
         \x20  - Purpose: what the project is and who uses it (2-3 lines).\n\
         \x20  - Architecture: the main modules / directories and what each owns, how data flows between them.\n\
         \x20  - Conventions: naming, error handling, formatting, patterns the code follows.\n\
         \x20  - Build, test, check: the exact commands.\n\
         \x20  - Gotchas: what surprises newcomers (generated code, shared state, slow tests, things not to touch).\n\
         3. No secrets or .env values, no file-by-file listing (`humle map` does that), nothing you did not see.\n\
         Every later session gets this file at start, so keep it short and true. Refresh it when you change the architecture.\n"
    )
}

/// `humle brief [--prompt | --claim]`
pub fn run(want_prompt: bool, claim: bool) -> anyhow::Result<String> {
    if want_prompt {
        return Ok(prompt());
    }
    let path = project_dir()?.join(FILE);
    if claim {
        return take_claim(&path, &live::agent());
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            // written: the claim has done its job
            let _ = std::fs::remove_file(lock_path(&path));
            let mut out = text;
            if !out.ends_with('\n') {
                out.push('\n');
            }
            if let Some(n) = commits_since(&path).filter(|&n| n > STALE_COMMITS) {
                out.push_str(&format!("({n} commits since the brief changed: it may be stale, refresh it if the architecture moved)\n"));
            }
            Ok(out)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(match fresh_claim(&path) {
            Some(age) => format!("no project brief yet ({}); {} is writing it (claimed {} min ago)\n", path.display(), claim_owner(&path), age.as_secs() / 60),
            None => format!("no project brief yet ({}): `humle brief --claim`, then write it as `humle brief --prompt` says\n", path.display()),
        }),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn claim_owner(brief: &Path) -> String {
    std::fs::read_to_string(lock_path(brief)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "another agent".into())
}

/// Takes the writer's claim: fails while another agent holds a fresh one.
/// The same agent may claim again (it refreshes the claim).
pub fn take_claim(brief: &Path, me: &str) -> anyhow::Result<String> {
    let lock = lock_path(brief);
    if let Some(dir) = lock.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    loop {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(mut f) => {
                use std::io::Write;
                let _ = writeln!(f, "{me}");
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let owner = claim_owner(brief);
                match fresh_claim(brief) {
                    Some(age) if owner != me => bail!("{owner} is already writing the project brief (claimed {} min ago); go on with your task", age.as_secs() / 60),
                    _ => {
                        // expired, or ours: take it over
                        std::fs::remove_file(&lock).with_context(|| format!("cannot remove {}", lock.display()))?;
                    }
                }
            }
            Err(e) => return Err(e).with_context(|| format!("cannot create {}", lock.display())),
        }
    }
    let what = if brief.exists() { "refresh" } else { "write" };
    Ok(format!(
        "claimed: {what} {} now (the claim expires in {} min).\n\n{}",
        brief.display(),
        CLAIM_TTL.as_secs() / 60,
        prompt()
    ))
}

/// Commits since the brief last changed: since its last commit when git
/// tracks it, else since its modification time. None outside git.
fn commits_since(brief: &Path) -> Option<u64> {
    let dir = brief.parent()?.parent()?;
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let last = git(&["log", "-1", "--format=%H", "--", FILE]).filter(|h| !h.is_empty());
    let count = match last {
        Some(h) => git(&["rev-list", "--count", &format!("{h}..HEAD")])?,
        None => {
            let mtime = std::fs::metadata(brief).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            git(&["rev-list", "--count", &format!("--since={mtime}"), "HEAD"])?
        }
    };
    count.parse().ok()
}

/// Caps the brief for the hook: at most [`MAX_LINES`] lines and [`MAX_BYTES`]
/// bytes, saying so when it cut.
pub fn cap(text: &str) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let mut out = String::new();
    let mut cut = false;
    for (i, line) in lines.iter().enumerate() {
        if i >= MAX_LINES || out.len() + line.len() + 1 > MAX_BYTES {
            cut = true;
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    if cut {
        out.push_str(&format!("[brief truncated at {MAX_LINES} lines / {} KB: `humle brief` prints it all]\n", MAX_BYTES / 1024));
    }
    out
}

/// The SessionStart hook's part: the brief (capped), or the request to write
/// it when there is none and nobody has claimed it. Cheap: a file read and at
/// most two git calls.
pub fn hook_context() -> Option<String> {
    hook_context_in(&project_dir().ok()?)
}

pub fn hook_context_in(dir: &Path) -> Option<String> {
    let path = dir.join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) if !text.trim().is_empty() => {
            let stale = if commits_since(&path).is_some_and(|n| n > STALE_COMMITS) {
                " (may be stale: refresh it if you change the architecture)"
            } else {
                ""
            };
            Some(format!("\n\nProject brief ({FILE}){stale}:\n{}", cap(&text)))
        }
        _ if fresh_claim(&path).is_some() => None,
        _ => Some(
            " No project brief yet: run `humle brief --claim`; if it succeeds, write .humle/project.md as `humle brief --prompt` says before your task."
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("humle-brief-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn cap_cuts_long_briefs() {
        let long: String = (0..100).map(|i| format!("line {i}\n")).collect();
        let c = cap(&long);
        assert_eq!(c.lines().count(), MAX_LINES + 1);
        assert!(c.ends_with("prints it all]\n"));
        assert_eq!(cap("short\n"), "short\n");
        let wide = "x".repeat(1000) + "\n";
        assert!(cap(&wide.repeat(10)).len() < MAX_BYTES + 100);
    }

    #[test]
    fn claim_is_exclusive_and_hook_follows_it() {
        let d = tmp("claim");
        let brief = d.join(FILE);
        assert!(hook_context_in(&d).unwrap().contains("humle brief --claim"));
        assert!(take_claim(&brief, "a").unwrap().starts_with("claimed: write"));
        assert!(take_claim(&brief, "a").is_ok(), "the owner may claim again");
        assert!(take_claim(&brief, "b").unwrap_err().to_string().contains("a is already writing"));
        assert_eq!(hook_context_in(&d), None, "claimed: nobody else is asked");
        std::fs::write(&brief, "# Demo\nPurpose: tests.\n").unwrap();
        let ctx = hook_context_in(&d).unwrap();
        assert!(ctx.contains("Project brief (.humle/project.md):\n# Demo\nPurpose: tests.\n"), "{ctx}");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
