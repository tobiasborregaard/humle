//! Zig: symbols (containers, fns, tests, consts), `@import` dependencies
//! (relative files and build.zig.zon packages), the build.zig.zon summary
//! for `overview`, and the container bodies `humle edit` inserts into.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use tree_sitter::Node;

use crate::lang::{Lang, Parsed, walk};
use crate::symbols::{Symbol, collapse, hide_secret, truncate};

const MAX_SIG: usize = 160;

/// Container expressions: `struct {…}`, `enum(u8) {…}`, `union(enum) {…}`, …
pub const CONTAINERS: &[&str] = &["struct_declaration", "enum_declaration", "union_declaration", "opaque_declaration", "error_set_declaration"];

pub fn items(file: &Parsed, root: Node, out: &mut Vec<Symbol>) {
    if file.path.extension().is_some_and(|e| e == "zon") {
        if let Some(top) = zon_root(root) {
            zon_items(file, top, out);
        }
        return;
    }
    members(file, root, false, out);
}

/// `in_type`: inside a container, where fns are methods and fields exist.
fn members(file: &Parsed, container: Node, in_type: bool, out: &mut Vec<Symbol>) {
    let error_set = container.kind() == "error_set_declaration";
    for node in container.named_children(&mut container.walk()) {
        let public = keyword(node, "pub");
        match node.kind() {
            "variable_declaration" => {
                let Some(name) = node.named_children(&mut node.walk()).find(|c| c.kind() == "identifier") else { continue };
                let name = ident(file.text(name));
                let value = node.named_children(&mut node.walk()).last();
                if let Some(c) = value.filter(|v| CONTAINERS.contains(&v.kind())) {
                    let kind = match c.kind() {
                        "struct_declaration" => "struct",
                        "enum_declaration" => "enum",
                        "union_declaration" => "union",
                        "opaque_declaration" => "opaque",
                        _ => "error",
                    };
                    let mut sym = symbol(file, node, name, kind, brace(c), public);
                    members(file, c, true, &mut sym.children);
                    out.push(sym);
                    continue;
                }
                if value.is_some_and(|v| imports(file, v).is_some()) {
                    continue; // `const std = @import("std");`: see `humle deps`
                }
                let kind = if keyword(node, "var") { "var" } else { "const" };
                let mut sym = symbol(file, node, name, kind, None, public);
                sym.sig = hide_secret(&sym.name, std::mem::take(&mut sym.sig));
                if sym.sig.len() > 80
                    && let Some(i) = sym.sig.find(" = ") {
                        sym.sig = format!("{} = …", &sym.sig[..i]);
                    }
                out.push(sym);
            }
            "function_declaration" => {
                let Some(name) = node.child_by_field_name("name") else { continue };
                let body = node.child_by_field_name("body");
                let kind = if in_type { "method" } else { "fn" };
                let mut sym = symbol(file, node, file.text(name).to_string(), kind, body, public);
                // Generic types: `fn List(comptime T: type) type { return struct {…}; }`
                if let Some(c) = body.and_then(returned_container) {
                    members(file, c, true, &mut sym.children);
                }
                out.push(sym);
            }
            "test_declaration" => {
                let block = node.named_children(&mut node.walk()).find(|c| c.kind() == "block");
                let name = node
                    .named_children(&mut node.walk())
                    .find(|c| matches!(c.kind(), "string" | "identifier"))
                    .map(|n| file.text(n).trim_matches('"').to_string())
                    .unwrap_or_default();
                out.push(symbol(file, node, name, "test", block, false));
            }
            "container_field" if in_type => {
                let Some(name) = node.child_by_field_name("name") else { continue };
                let name = ident(file.text(name));
                if name.is_empty() {
                    continue;
                }
                out.push(symbol(file, node, name, "field", None, true));
            }
            "identifier" if error_set => out.push(symbol(file, node, file.text(node).to_string(), "field", None, true)),
            _ => {}
        }
    }
}

/// `return struct {…};` among the statements of a fn body.
fn returned_container(body: Node) -> Option<Node> {
    body.named_children(&mut body.walk())
        .filter_map(|s| s.named_child(0).filter(|r| r.kind() == "return_expression"))
        .find_map(|r| r.named_child(0).filter(|c| CONTAINERS.contains(&c.kind())))
}

/// `@"odd name"` -> `odd name`.
fn ident(s: &str) -> String {
    s.strip_prefix("@\"").and_then(|s| s.strip_suffix('"')).unwrap_or(s).to_string()
}

fn keyword(node: Node, kw: &str) -> bool {
    node.children(&mut node.walk()).any(|c| !c.is_named() && c.kind() == kw)
}

/// The `{` of a container, where its members start.
fn brace(container: Node) -> Option<Node> {
    container.children(&mut container.walk()).find(|c| c.kind() == "{")
}

fn symbol(file: &Parsed, node: Node, name: String, kind: &'static str, body: Option<Node>, public: bool) -> Symbol {
    let end = body.map_or(node.end_byte(), |b| b.start_byte());
    let mut sig = collapse(&file.source[node.start_byte()..end]);
    while let Some(s) = sig.strip_suffix(['{', ';', ',', ' ']) {
        sig = s.to_string();
    }
    let (doc, full_start) = doc(file, node);
    let line = node.start_position().row + 1;
    Symbol {
        name,
        kind,
        sig: truncate(sig, MAX_SIG),
        doc,
        public,
        start_line: line,
        end_line: node.end_position().row + 1,
        name_line: line,
        full_start,
        full_end: node.end_byte(),
        children: Vec::new(),
    }
}

/// `///` comments directly above `node`: the first line, and where they start.
fn doc(file: &Parsed, node: Node) -> (Option<String>, usize) {
    let (mut start, mut row) = (node.start_byte(), node.start_position().row);
    let mut first = None;
    let mut prev = node.prev_sibling();
    while let Some(p) = prev {
        let t = file.text(p);
        if p.kind() != "comment" || !t.starts_with("///") || t.starts_with("////") || p.end_position().row + 1 < row {
            break;
        }
        let line = t.trim_start_matches('/').trim();
        if !line.is_empty() {
            first = Some(truncate(line.to_string(), MAX_SIG));
        }
        start = p.start_byte();
        row = p.start_position().row;
        prev = p.prev_sibling();
    }
    (first, start)
}

/* ------------------------------------------------------------ */
/* EDIT                                                         */
/* ------------------------------------------------------------ */

/// The node whose members `humle edit … start/end` goes between: a
/// container (`const P = struct {…}`) or a test's block.
pub fn body(n: Node) -> Option<Node> {
    match n.kind() {
        k if CONTAINERS.contains(&k) => Some(n),
        "variable_declaration" => n.named_children(&mut n.walk()).last().filter(|c| CONTAINERS.contains(&c.kind())),
        "test_declaration" => n.named_children(&mut n.walk()).find(|c| c.kind() == "block"),
        // build.zig.zon: `.dependencies = .{ … }`
        "assignment_expression" => n.child_by_field_name("right")?.named_children(&mut n.walk()).find(|c| c.kind() == "initializer_list"),
        _ => None,
    }
}

/// Where a container's `{` is, when the body node starts before it (`struct {`).
pub fn open_brace(b: Node) -> Option<usize> {
    CONTAINERS.contains(&b.kind()).then(|| brace(b)).flatten().map(|c| c.start_byte())
}

/* ------------------------------------------------------------ */
/* DEPS                                                         */
/* ------------------------------------------------------------ */

/// The `"spec"` of `@import("spec")`, if `n` is one.
fn imports(file: &Parsed, n: Node) -> Option<String> {
    let n = if n.kind() == "field_expression" { n.child_by_field_name("object")? } else { n };
    if n.kind() != "builtin_function" || n.named_child(0).is_none_or(|b| file.text(b) != "@import") {
        return None;
    }
    let args = n.named_children(&mut n.walk()).find(|c| c.kind() == "arguments")?;
    let s = args.named_child(0).filter(|s| s.kind() == "string")?;
    Some(file.text(s).trim_matches('"').to_string())
}

/// Files `file` imports: `@import("x.zig")` relative to it, with the names it
/// takes (`x.Foo`, `@import("x.zig").Foo`), and packages declared in the
/// nearest build.zig.zon, which stand for the manifest with the package name.
pub fn deps(file: &Parsed, known: impl Fn(&Path) -> Option<PathBuf>) -> Vec<(PathBuf, Vec<String>)> {
    let mut out = Vec::new();
    let dir = file.path.parent().unwrap_or(Path::new("."));
    let mut zon: Option<Option<(PathBuf, Vec<String>)>> = None;
    walk(file.root(), |n| {
        if n.kind() != "builtin_function" {
            return;
        }
        let Some(spec) = imports(file, n) else { return };
        if spec.ends_with(".zig") || spec.ends_with(".zon") {
            let Some(target) = known(&dir.join(&spec)) else { return };
            out.push((target, used_names(file, n)));
        } else if !matches!(spec.as_str(), "std" | "builtin" | "root") {
            let manifest = zon.get_or_insert_with(|| {
                let path = dir.ancestors().find_map(|d| known(&d.join("build.zig.zon")))?;
                let names = Parsed::load(&path).map(|z| zon_deps(&z).into_iter().map(|(n, _)| n).collect()).unwrap_or_default();
                Some((path, names))
            });
            if let Some((path, names)) = manifest
                && names.contains(&spec) {
                    out.push((path.clone(), vec![spec]));
                }
        }
    });
    out
}

/// Names taken from the module `@import` node `n` gives.
fn used_names(file: &Parsed, n: Node) -> Vec<String> {
    let Some(p) = n.parent() else { return Vec::new() };
    if p.kind() == "field_expression" {
        return p.child_by_field_name("member").map(|m| vec![file.text(m).to_string()]).unwrap_or_default();
    }
    if p.kind() != "variable_declaration" {
        return Vec::new();
    }
    let Some(alias) = p.named_children(&mut p.walk()).find(|c| c.kind() == "identifier").map(|a| file.text(a)) else { return Vec::new() };
    let mut names: Vec<String> = Vec::new();
    walk(file.root(), |e| {
        if e.kind() == "field_expression"
            && e.child_by_field_name("object").is_some_and(|o| o.kind() == "identifier" && file.text(o) == alias)
            && let Some(m) = e.child_by_field_name("member")
        {
            let m = file.text(m).to_string();
            if !names.contains(&m) {
                names.push(m);
            }
        }
    });
    names
}

/* ------------------------------------------------------------ */
/* BUILD.ZIG.ZON                                                */
/* ------------------------------------------------------------ */

/// The outer `.{ … }` of a .zon file.
fn zon_root(root: Node) -> Option<Node> {
    let mut found = None;
    walk(root, |n| {
        if found.is_none() && n.kind() == "anonymous_struct_initializer" {
            found = Some(n);
        }
    });
    found
}

/// `(name, assignment, value)` of each `.name = value` in `.{ … }`.
fn zon_fields<'t>(file: &Parsed, init: Node<'t>) -> Vec<(String, Node<'t>, Node<'t>)> {
    let Some(list) = init.named_children(&mut init.walk()).find(|c| c.kind() == "initializer_list") else { return Vec::new() };
    list.named_children(&mut list.walk())
        .filter(|a| a.kind() == "assignment_expression")
        .filter_map(|a| {
            let name = a.child_by_field_name("left")?.child_by_field_name("member")?;
            Some((ident(file.text(name)), a, a.child_by_field_name("right")?))
        })
        .collect()
}

fn zon_items(file: &Parsed, init: Node, out: &mut Vec<Symbol>) {
    for (name, assign, value) in zon_fields(file, init) {
        let list = value.named_children(&mut value.walk()).find(|c| c.kind() == "initializer_list");
        let nested = name == "dependencies" && list.is_some();
        let mut sym = symbol(file, assign, name, "field", list.filter(|_| nested), true);
        if nested {
            zon_items(file, value, &mut sym.children);
            sym.sig.push_str("{…}");
        }
        out.push(sym);
    }
}

/// `(name, url or path)` of each dependency in a build.zig.zon.
fn zon_deps(file: &Parsed) -> Vec<(String, String)> {
    let Some(top) = zon_root(file.root()) else { return Vec::new() };
    let Some((_, _, deps)) = zon_fields(file, top).into_iter().find(|(n, _, _)| n == "dependencies") else { return Vec::new() };
    zon_fields(file, deps)
        .into_iter()
        .map(|(name, _, v)| {
            let from = zon_fields(file, v)
                .into_iter()
                .find(|(k, _, _)| k == "path" || k == "url")
                .map(|(_, _, s)| file.text(s).trim_matches('"').to_string())
                .unwrap_or_default();
            (name, from)
        })
        .collect()
}

/// `overview` lines for a build.zig.zon: name, version, Zig version, dependencies.
pub fn manifest(rel: &str, text: &str, out: &mut String) {
    let Some(file) = Parsed::from_source(Path::new(rel), Lang::Zig, text.to_string()) else { return };
    let Some(top) = zon_root(file.root()) else { return };
    let field = |k: &str| {
        zon_fields(&file, top)
            .into_iter()
            .find(|(n, _, _)| n == k)
            .map(|(_, _, v)| file.text(v).trim_matches('"').trim_start_matches('.').to_string())
    };
    let mut head = field("name").unwrap_or_default();
    if let Some(v) = field("version") {
        let _ = write!(head, " {v}");
    }
    if let Some(z) = field("minimum_zig_version") {
        let _ = write!(head, " (zig >= {z})");
    }
    let _ = writeln!(out, "  {rel}: {}", head.trim());
    let deps: Vec<String> = zon_deps(&file)
        .into_iter()
        .map(|(n, from)| if from.is_empty() { n } else { format!("{n} ({})", truncate(from, 80)) })
        .collect();
    if !deps.is_empty() {
        let _ = writeln!(out, "    dependencies ({}): {}", deps.len(), truncate(deps.join(", "), 900));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zon_manifest_summary() {
        let zon = ".{\n    .name = .demo,\n    .version = \"0.1.0\",\n    .minimum_zig_version = \"0.14.0\",\n    .dependencies = .{\n        .zap = .{ .url = \"https://x/zap.tar.gz\", .hash = \"h\" },\n        .@\"known-folders\" = .{ .path = \"deps/kf\" },\n    },\n}\n";
        let mut out = String::new();
        manifest("build.zig.zon", zon, &mut out);
        assert_eq!(out, "  build.zig.zon: demo 0.1.0 (zig >= 0.14.0)\n    dependencies (2): zap (https://x/zap.tar.gz), known-folders (deps/kf)\n");
    }
}
