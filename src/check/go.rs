//! Go: `go vet ./...` next to a go.mod (vet type checks too, so compile
//! errors show up as well).

use std::path::Path;

use super::{which, Diag, Tool};

pub(super) fn tools(root: &Path) -> Vec<Tool> {
    if !root.join("go.mod").is_file() {
        return Vec::new();
    }
    let Some(go) = which("go") else { return Vec::new() };
    vec![Tool { name: "go vet", program: go, args: vec!["vet".into(), "./...".into()], parse: parse_go }]
}

/// `./pkg/a.go:12:5: msg`, `vet: pkg/a.go:3:2: msg`, `a.go:7: msg`;
/// `# package` headers and indented continuation lines are skipped.
pub(super) fn parse_go(text: &str, _root: &Path) -> Vec<Diag> {
    let mut out: Vec<Diag> = Vec::new();
    for line in text.lines() {
        if line.starts_with(['#', ' ', '\t']) {
            continue;
        }
        let line = line.strip_prefix("vet: ").unwrap_or(line);
        let mut parts = line.splitn(4, ':');
        let (Some(file), Some(l), Some(third)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if !file.ends_with(".go") {
            continue;
        }
        let Ok(l) = l.parse::<usize>() else { continue };
        let (col, msg) = match third.parse::<usize>() {
            Ok(c) => (c, parts.next().unwrap_or("")),
            Err(_) => (0, line.splitn(3, ':').nth(2).unwrap_or("")),
        };
        let file = file.strip_prefix("./").unwrap_or(file);
        let d = Diag { error: true, file: file.into(), line: l, col, code: String::new(), msg: msg.trim().to_string(), tool: "" };
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_go_vet_output() {
        let text = "# example.com/app/store\n\
            ./store/store.go:12:5: undefined: Foo\n\
            vet: models/user.go:3:2: \"fmt\" imported and not used\n\
            main.go:20: fmt.Printf format %d has arg s of wrong type string\n\
            \tsome continuation\n\
            go: errors parsing go.mod\n";
        let d = parse_go(text, Path::new("/r"));
        let got: Vec<_> = d.iter().map(|d| (d.file.to_str().unwrap(), d.line, d.col, d.msg.as_str())).collect();
        assert_eq!(
            got,
            [
                ("store/store.go", 12, 5, "undefined: Foo"),
                ("models/user.go", 3, 2, "\"fmt\" imported and not used"),
                ("main.go", 20, 0, "fmt.Printf format %d has arg s of wrong type string"),
            ]
        );
        assert!(d.iter().all(|d| d.error));
    }
}
