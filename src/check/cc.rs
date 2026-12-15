//! C / C++: clang-tidy when there is a compile database, else
//! `clang -fsyntax-only` or `gcc -fsyntax-only` on the changed sources
//! (all sources when none changed).

use std::path::{Path, PathBuf};

use super::{changed_files, which, Diag, Tool};

const SOURCES: &[&str] = &["c", "cc", "cpp", "cxx", "c++"];
const PROJECT_FILES: &[&str] = &["CMakeLists.txt", "Makefile", "makefile", "GNUmakefile", "compile_commands.json", "meson.build"];

pub(super) fn tools(root: &Path) -> Vec<Tool> {
    let db_dir = ["", "build"].iter().map(|d| root.join(d)).find(|d| d.join("compile_commands.json").is_file());
    if db_dir.is_none() && !PROJECT_FILES.iter().any(|f| root.join(f).is_file()) {
        return Vec::new();
    }
    let is_source = |p: &Path| p.extension().and_then(|e| e.to_str()).is_some_and(|e| SOURCES.contains(&e));
    let mut files: Vec<PathBuf> = changed_files(root).into_iter().filter(|f| is_source(f) && root.join(f).is_file()).collect();
    if files.is_empty() {
        files = crate::walk::source_files(root)
            .into_iter()
            .filter(|f| is_source(f))
            .map(|f| f.strip_prefix(root).map(Path::to_path_buf).unwrap_or(f))
            .collect();
    }
    if files.is_empty() {
        return Vec::new();
    }
    let files = files.into_iter().map(|f| f.to_string_lossy().into_owned());
    if let (Some(dir), Some(tidy)) = (&db_dir, which("clang-tidy")) {
        let mut args = vec!["-p".to_string(), dir.to_string_lossy().into_owned(), "--quiet".into()];
        args.extend(files);
        return vec![Tool { name: "clang-tidy", program: tidy, args, parse: parse_cc }];
    }
    let Some((name, program)) = [("clang", "clang"), ("gcc", "gcc")].iter().find_map(|(n, b)| Some((*n, which(b)?))) else {
        return Vec::new();
    };
    let mut args: Vec<String> = ["-fsyntax-only", "-fdiagnostics-color=never", "-Wall", "-I."].map(String::from).to_vec();
    args.extend(["include", "src"].iter().filter(|d| root.join(d).is_dir()).map(|d| format!("-I{d}")));
    args.extend(files);
    vec![Tool { name, program, args, parse: parse_cc }]
}

/// `file:line:col: error: message [-Wflag]` from clang, gcc and clang-tidy;
/// notes and `In file included from` lines are skipped.
pub(super) fn parse_cc(text: &str, _root: &Path) -> Vec<Diag> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(4, ':');
        let (Some(file), Some(l), Some(c), Some(rest)) = (parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
        let (Ok(l), Ok(col)) = (l.parse::<usize>(), c.parse::<usize>()) else { continue };
        let Some((level, msg)) = rest.trim().split_once(": ") else { continue };
        let error = match level {
            "error" | "fatal error" => true,
            "warning" => false,
            _ => continue,
        };
        let (msg, code) = match msg.strip_suffix(']').and_then(|m| m.rsplit_once(" [")) {
            Some((m, c)) if !c.contains(' ') => (m.to_string(), c.to_string()),
            _ => (msg.to_string(), String::new()),
        };
        out.push(Diag { error, file: file.into(), line: l, col, code, msg, tool: "" });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_compiler_output() {
        let text = "In file included from src/main.c:1:\n\
            src/a.h:3:5: error: unknown type name 'foo'\n\
            src/main.c: In function 'main':\n\
            src/main.c:7:9: warning: unused variable 'x' [-Wunused-variable]\n\
            src/main.c:7:9: note: declared here\n\
            /r/b.cpp:2:1: fatal error: 'x.h' file not found\n\
            1 error generated.\n";
        let d = parse_cc(text, Path::new("/r"));
        let got: Vec<_> = d.iter().map(|d| (d.file.to_str().unwrap(), d.line, d.error, d.code.as_str())).collect();
        assert_eq!(got, [("src/a.h", 3, true, ""), ("src/main.c", 7, false, "-Wunused-variable"), ("/r/b.cpp", 2, true, "")]);
        assert_eq!(d[1].msg, "unused variable 'x'");
    }
}
