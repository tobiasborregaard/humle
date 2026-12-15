//! PHP: `php -l` on the changed `.php` files (all of them when none
//! changed), and PHPStan when the project has `vendor/bin/phpstan`.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Diag, Tool, changed_files, which};

pub(super) fn tools(root: &Path) -> Vec<Tool> {
    let is_php = |p: &Path| p.extension().is_some_and(|e| e == "php");
    let mut tools = Vec::new();
    if let Some(php) = which("php") {
        let mut files: Vec<PathBuf> = changed_files(root).into_iter().filter(|f| is_php(f) && root.join(f).is_file()).collect();
        if files.is_empty() && root.join("composer.json").is_file() {
            files = crate::walk::source_files(root)
                .into_iter()
                .filter(|f| is_php(f))
                .map(|f| f.strip_prefix(root).map(Path::to_path_buf).unwrap_or(f))
                .collect();
        }
        if !files.is_empty() {
            // `php -l` lints one file per run before PHP 8.3. The php binary is
            // `$0` and the files are `$@`, so no name is spliced into the script.
            let script = r#"for f; do "$0" -l -d display_errors=stderr -d error_reporting=-1 "$f"; done"#;
            let mut args = vec!["-c".to_string(), script.into(), php.to_string_lossy().into_owned()];
            args.extend(files.iter().map(|f| f.to_string_lossy().into_owned()));
            let sh = which("sh").unwrap_or_else(|| PathBuf::from("/bin/sh"));
            tools.push(Tool { name: "php -l", program: sh, args, parse: parse_php_lint });
        }
    }
    let phpstan = root.join("vendor/bin/phpstan");
    if phpstan.is_file() {
        let mut args: Vec<String> = ["analyse", "--error-format=json", "--no-progress", "--no-interaction"].map(String::from).to_vec();
        if !["phpstan.neon", "phpstan.neon.dist", "phpstan.dist.neon"].iter().any(|c| root.join(c).is_file()) {
            args.extend(["src", "app", "lib"].iter().filter(|d| root.join(d).is_dir()).map(|d| d.to_string()));
        }
        tools.push(Tool { name: "phpstan", program: phpstan, args, parse: parse_phpstan });
    }
    tools
}

/// `PHP Parse error:  syntax error, unexpected token "}" in src/a.php on line 12`
/// (also `Fatal error`, `Warning`, `Deprecated`; with or without the `PHP ` prefix).
pub(super) fn parse_php_lint(text: &str, _root: &Path) -> Vec<Diag> {
    let mut out: Vec<Diag> = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches("PHP ");
        let Some((level, rest)) = line.split_once(':') else { continue };
        let error = match level.trim() {
            "Parse error" | "Fatal error" | "Compile Error" => true,
            "Warning" | "Deprecated" | "Notice" | "Compile Warning" => false,
            _ => continue,
        };
        let Some((msg_file, l)) = rest.rsplit_once(" on line ") else { continue };
        let Some((msg, file)) = msg_file.rsplit_once(" in ") else { continue };
        let Ok(l) = l.trim().parse::<usize>() else { continue };
        let code = level.trim().to_lowercase().replace(' ', "-");
        let d = Diag { error, file: PathBuf::from(file.trim()), line: l, col: 1, code, msg: msg.trim().to_string(), tool: "" };
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// `phpstan analyse --error-format=json`: `files.<path>.messages[]` with
/// `message`, `line` and `identifier`; project-level `errors[]` are skipped.
pub(super) fn parse_phpstan(text: &str, _root: &Path) -> Vec<Diag> {
    let json = text.find("\n{").map_or(text, |i| &text[i + 1..]);
    let json = if text.starts_with('{') { text } else { json };
    let Ok(v) = serde_json::from_str::<Value>(json.trim()) else { return Vec::new() };
    let mut out = Vec::new();
    for (file, f) in v.get("files").and_then(Value::as_object).into_iter().flatten() {
        for m in f.get("messages").and_then(Value::as_array).into_iter().flatten() {
            out.push(Diag {
                error: true,
                file: PathBuf::from(file),
                line: m.get("line").and_then(Value::as_u64).unwrap_or(1) as usize,
                col: 1,
                code: m.get("identifier").and_then(Value::as_str).unwrap_or("phpstan").to_string(),
                msg: m.get("message").and_then(Value::as_str).unwrap_or("").to_string(),
                tool: "",
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_lint_and_phpstan() {
        let r = Path::new("/r");
        let lint = "PHP Parse error:  syntax error, unexpected token \"}\", expecting \";\" in src/A.php on line 12\nErrors parsing src/A.php\nNo syntax errors detected in src/B.php\nPHP Deprecated:  Optional parameter $a declared before required parameter $b in src/C.php on line 3\nParse error: syntax error, unexpected token \"}\", expecting \";\" in src/A.php on line 12\n";
        let d = parse_php_lint(lint, r);
        assert_eq!(d.len(), 2, "{:?}", d.iter().map(|d| &d.msg).collect::<Vec<_>>());
        assert_eq!((d[0].file.to_str(), d[0].line, d[0].code.as_str(), d[0].error), (Some("src/A.php"), 12, "parse-error", true));
        assert_eq!(d[0].msg, "syntax error, unexpected token \"}\", expecting \";\"");
        assert!(!d[1].error && d[1].line == 3 && d[1].file.ends_with("C.php"));
        let stan = r#"Note: Using configuration file /r/phpstan.neon.
{"totals":{"errors":0,"file_errors":2},"files":{"/r/src/A.php":{"errors":2,"messages":[{"message":"Method App\\A::f() should return int but returns string.","line":7,"ignorable":true,"identifier":"return.type"},{"message":"Undefined variable: $x","line":9,"ignorable":true}]}},"errors":[]}"#;
        let s = parse_phpstan(stan, r);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].line, s[0].code.as_str(), s[0].error), (7, "return.type", true));
        assert_eq!((s[1].code.as_str(), s[1].msg.as_str()), ("phpstan", "Undefined variable: $x"));
    }
}
