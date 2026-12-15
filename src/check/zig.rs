//! Zig: `zig build` next to a build.zig, else `zig ast-check` on the changed
//! `.zig` files (all of them when none changed).

use std::path::{Path, PathBuf};

use super::cc::parse_cc;
use super::{changed_files, which, Diag, Tool};

pub(super) fn tools(root: &Path) -> Vec<Tool> {
    let Some(zig) = which("zig") else { return Vec::new() };
    if root.join("build.zig").is_file() {
        let args = ["build", "--color", "off"].map(String::from).to_vec();
        return vec![Tool { name: "zig build", program: zig, args, parse: parse_zig }];
    }
    let is_zig = |p: &Path| p.extension().is_some_and(|e| e == "zig");
    let mut files: Vec<PathBuf> = changed_files(root).into_iter().filter(|f| is_zig(f) && root.join(f).is_file()).collect();
    if files.is_empty() {
        files = crate::walk::source_files(root)
            .into_iter()
            .filter(|f| is_zig(f))
            .map(|f| f.strip_prefix(root).map(Path::to_path_buf).unwrap_or(f))
            .collect();
    }
    let Some(sh) = which("sh").filter(|_| !files.is_empty()) else { return Vec::new() };
    // `zig ast-check` takes one file: loop in the shell, keep going on errors.
    let mut args = vec!["-c".to_string(), "for f in \"$@\"; do \"$0\" ast-check --color off \"$f\"; done".into(), zig.to_string_lossy().into_owned()];
    args.extend(files.into_iter().map(|f| f.to_string_lossy().into_owned()));
    vec![Tool { name: "zig ast-check", program: sh, args, parse: parse_zig }]
}

/// `src/main.zig:12:5: error: msg`, then the source line and a caret; notes
/// and `referenced by` traces are skipped. Paths are made relative to the root.
fn parse_zig(text: &str, root: &Path) -> Vec<Diag> {
    let mut out: Vec<Diag> = Vec::new();
    for mut d in parse_cc(text, root) {
        if let Ok(rel) = d.file.strip_prefix(root) {
            d.file = rel.to_path_buf();
        }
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
    fn parses_zig_output() {
        let text = "install\n└─ install demo\n   └─ zig build-exe demo Debug native 1 errors\n\
            /r/src/main.zig:12:5: error: use of undeclared identifier 'foo'\n    foo();\n    ^~~\n\
            src/util.zig:3:9: note: called from here\n\
            src/util.zig:7:1: error: expected ';' after declaration\n\
            referenced by:\n    main: src/main.zig:10:5\n\
            error: the following command failed with 1 compilation errors:\n";
        let d = parse_zig(text, Path::new("/r"));
        let got: Vec<_> = d.iter().map(|d| (d.file.to_str().unwrap(), d.line, d.col, d.error)).collect();
        assert_eq!(got, [("src/main.zig", 12, 5, true), ("src/util.zig", 7, 1, true)]);
        assert_eq!(d[0].msg, "use of undeclared identifier 'foo'");
    }
}
