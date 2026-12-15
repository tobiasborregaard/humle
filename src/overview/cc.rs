//! CMakeLists.txt and meson.build: project name, targets and packages.

use std::fmt::Write as _;

use crate::symbols::truncate;

pub(super) fn manifest(rel: &str, text: &str, out: &mut String) {
    let cmake = rel.ends_with("CMakeLists.txt");
    // (command, label) pairs; the first argument of each call is listed.
    let wanted: &[(&str, &str)] = if cmake {
        &[("project", "project"), ("add_executable", "executables"), ("add_library", "libraries"), ("find_package", "packages"), ("add_subdirectory", "subdirs")]
    } else {
        &[("project", "project"), ("executable", "executables"), ("library", "libraries"), ("shared_library", "libraries"), ("static_library", "libraries"), ("dependency", "packages"), ("subdir", "subdirs")]
    };
    let mut found: Vec<(&str, Vec<String>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        for &(cmd, label) in wanted {
            // `cmd(` at the start (CMake) or anywhere after `=` (meson)
            let lower = line.to_ascii_lowercase();
            let at = if lower.starts_with(&format!("{cmd}(")) || lower.starts_with(&format!("{cmd} (")) {
                Some(0)
            } else if !cmake {
                lower.find(&format!("= {cmd}(")).map(|i| i + 2)
            } else {
                None
            };
            let Some(at) = at else { continue };
            let args = &line[at..];
            let Some(open) = args.find('(') else { continue };
            let first = args[open + 1..]
                .split(|c: char| c == ',' || c == ')' || c.is_whitespace())
                .find(|s| !s.is_empty())
                .unwrap_or("")
                .trim_matches(['\'', '"']);
            if first.is_empty() || first.starts_with('$') {
                continue;
            }
            match found.iter_mut().find(|(l, _)| *l == label) {
                Some((_, v)) if !v.iter().any(|x| x == first) => v.push(first.to_string()),
                Some(_) => {}
                None => found.push((label, vec![first.to_string()])),
            }
        }
    }
    let project = found.iter().find(|(l, _)| *l == "project").map(|(_, v)| v.join(" ")).unwrap_or_default();
    let _ = writeln!(out, "  {rel}: {project}");
    for (label, names) in found.iter().filter(|(l, _)| *l != "project") {
        let _ = writeln!(out, "    {label}: {}", truncate(names.join(", "), 400));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cmake_and_meson() {
        let mut out = String::new();
        super::manifest("CMakeLists.txt", "project(shapes CXX)\nfind_package(Threads REQUIRED)\nadd_library(geo src/a.cpp)\nadd_executable(app main.cpp)\n", &mut out);
        assert_eq!(out, "  CMakeLists.txt: shapes\n    packages: Threads\n    libraries: geo\n    executables: app\n");
        let mut out = String::new();
        super::manifest("meson.build", "project('tool', 'c')\nm = dependency('libm')\nexe = executable('tool', 'main.c')\n", &mut out);
        assert_eq!(out, "  meson.build: tool\n    packages: libm\n    executables: tool\n");
    }
}
