//! Ruby: `ruby -wc` on the changed Ruby files (all of them when none
//! changed), and RuboCop (`--format emacs`) when a binstub, an installed one
//! or a Gemfile.lock listing it is there.

use std::path::{Path, PathBuf};

use super::{changed_files, which, Diag, Tool};
use crate::lang::Lang;

pub(super) fn tools(root: &Path) -> Vec<Tool> {
    let is_ruby = |p: &Path| Lang::from_path(p) == Some(Lang::Ruby);
    let mut files: Vec<PathBuf> = changed_files(root).into_iter().filter(|f| is_ruby(f) && root.join(f).is_file()).collect();
    if files.is_empty() {
        files = crate::walk::source_files(root)
            .into_iter()
            .filter(|f| is_ruby(f))
            .map(|f| f.strip_prefix(root).map(Path::to_path_buf).unwrap_or(f))
            .collect();
    }
    if files.is_empty() {
        return Vec::new();
    }
    let files: Vec<String> = files.into_iter().map(|f| f.to_string_lossy().into_owned()).collect();
    let mut tools = Vec::new();
    // `ruby -c` checks one file per run.
    if let (Some(sh), Some(ruby)) = (which("sh"), which("ruby")) {
        let script = r#"for f do "$0" -wc "$f" >/dev/null || s=1; done; exit ${s:-0}"#;
        let mut args = vec!["-c".to_string(), script.into(), ruby.to_string_lossy().into_owned()];
        args.extend(files.iter().cloned());
        tools.push(Tool { name: "ruby -wc", program: sh, args, parse: parse_ruby });
    }
    // A binstub, an installed rubocop, or `bundle exec` when the lockfile has it.
    let locked = std::fs::read_to_string(root.join("Gemfile.lock")).is_ok_and(|t| t.contains("rubocop"));
    let rubocop = if root.join("bin/rubocop").is_file() {
        Some((root.join("bin/rubocop"), vec![]))
    } else if let Some(r) = which("rubocop") {
        Some((r, vec![]))
    } else if locked && let Some(bundle) = which("bundle") {
        Some((bundle, vec!["exec".to_string(), "rubocop".to_string()]))
    } else {
        None
    };
    if let Some((program, mut args)) = rubocop {
        args.extend(["--format", "emacs", "--force-exclusion"].map(String::from));
        args.extend(files);
        tools.push(Tool { name: "rubocop", program, args, parse: parse_rubocop });
    }
    tools
}

/// `ruby -wc` output: `a.rb:3: warning: msg`; Prism syntax errors as
/// `ruby: a.rb:3: syntax errors found (SyntaxError)` and a source excerpt
/// with `> 3 | …` lines and `| ^ message` carets (first one per line kept);
/// older parsers: `a.rb:3: syntax error, unexpected …`.
fn parse_ruby(text: &str, _root: &Path) -> Vec<Diag> {
    let mut out: Vec<Diag> = Vec::new();
    let mut excerpt: Option<(PathBuf, usize)> = None;
    for line in text.lines() {
        if let Some((file, at)) = &mut excerpt {
            let t = line.trim_start();
            if let Some(rest) = t.strip_prefix('>') {
                *at = rest.split('|').next().and_then(|n| n.trim().parse().ok()).unwrap_or(*at);
                continue;
            }
            if let Some(bar) = line.find('|').filter(|&b| line[..b].trim().is_empty() || line[..b].trim().parse::<usize>().is_ok()) {
                let code = &line[(bar + 2).min(line.len())..];
                if let Some(caret) = code.find('^') {
                    let msg = code[caret..].trim_start_matches(['^', '~']).trim();
                    if !out.iter().any(|d| d.error && d.file == *file && d.line == *at) {
                        out.push(diag(file.clone(), *at, caret + 1, msg, true));
                    }
                }
                continue;
            }
            excerpt = None;
        }
        let Some((file, ln, msg)) = locate(line) else { continue };
        if msg.starts_with("syntax errors found") {
            excerpt = Some((file, ln));
        } else if let Some(w) = msg.strip_prefix("warning: ") {
            out.push(diag(file, ln, 1, w, false));
        } else if msg.starts_with("syntax error") {
            out.push(diag(file, ln, 1, msg, true));
        }
    }
    out
}

/// `[prefix: ]file:line: message`, with a file name free of spaces.
fn locate(line: &str) -> Option<(PathBuf, usize, &str)> {
    let mut starts = vec![0];
    starts.extend(line.match_indices(": ").map(|(i, _)| i + 2));
    starts.into_iter().find_map(|s| {
        let rest = &line[s..];
        let (file, tail) = rest.split_once(':')?;
        let (num, msg) = tail.split_once(": ")?;
        let ok = !file.is_empty() && !file.contains(' ') && Lang::from_path(Path::new(file)) == Some(Lang::Ruby);
        ok.then_some(())?;
        Some((PathBuf::from(file), num.parse().ok()?, msg))
    })
}

fn diag(file: PathBuf, line: usize, col: usize, msg: &str, error: bool) -> Diag {
    let code = if error { "SyntaxError" } else { "" };
    Diag { error, file, line, col, code: code.into(), msg: msg.to_string(), tool: "ruby" }
}

/// `file:line:col: C: [Correctable] Style/Foo: message`; F and E are errors.
fn parse_rubocop(text: &str, _root: &Path) -> Vec<Diag> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(5, ':');
        let (Some(file), Some(ln), Some(col), Some(sev), Some(rest)) = (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
        let (Ok(ln), Ok(col)) = (ln.parse(), col.parse()) else { continue };
        let rest = rest.trim().trim_start_matches("[Correctable]").trim_start_matches("[Todo]").trim();
        let (code, msg) = rest.split_once(": ").filter(|(c, _)| c.contains('/') && !c.contains(' ')).unwrap_or(("", rest));
        let error = matches!(sev.trim(), "F" | "E");
        out.push(Diag { error, file: PathBuf::from(file), line: ln, col, code: code.into(), msg: msg.into(), tool: "rubocop" });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ruby_and_rubocop() {
        let r = Path::new("/r");
        let text = "ok.rb:2: warning: assigned but unused variable - x\nSyntax OK\n/usr/bin/ruby-mri: lib/bad.rb:3: syntax errors found (SyntaxError)\n  1 | class A\n> 3 |     1 +\n    |     ^ unexpected integer; expected a `)`\n    |       ^ unexpected 'end'\n> 5 | \n    | ^ expected an `end` to close the `class` statement\n\nold.rb:7: syntax error, unexpected end-of-input\n";
        let d = parse_ruby(text, r);
        let got: Vec<(&str, usize, usize, bool)> = d.iter().map(|d| (d.file.to_str().unwrap(), d.line, d.col, d.error)).collect();
        assert_eq!(got, vec![("ok.rb", 2, 1, false), ("lib/bad.rb", 3, 5, true), ("lib/bad.rb", 5, 1, true), ("old.rb", 7, 1, true)]);
        assert_eq!(d[1].msg, "unexpected integer; expected a `)`");
        let c = parse_rubocop("/r/a.rb:3:5: C: [Correctable] Style/StringLiterals: Prefer single quotes.\n/r/a.rb:9:1: F: Lint/Syntax: unexpected token\n", r);
        assert_eq!((c[0].line, c[0].col, c[0].code.as_str(), c[0].msg.as_str(), c[0].error), (3, 5, "Style/StringLiterals", "Prefer single quotes.", false));
        assert!(c[1].error);
    }
}
