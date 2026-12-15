//! Go: symbols (package, funcs, methods as `Type::Method`, structs with
//! fields, interfaces with methods, types, consts, vars), imports resolved
//! through go.mod's module path to package directories, and go.mod
//! summaries for `overview`.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use tree_sitter::Node;

use crate::lang::{Parsed, walk};
use crate::symbols::{Symbol, collapse, hide_secret, truncate};

const MAX_SIG: usize = 160;

/* ---------------------------- symbols ---------------------------- */

pub fn items(file: &Parsed, root: Node, out: &mut Vec<Symbol>) {
    for node in root.named_children(&mut root.walk()) {
        match node.kind() {
            "package_clause" => {
                let Some(name) = node.named_child(0) else { continue };
                // Named `package x`, so `show main` means the func, not every main package.
                out.push(symbol(file, node, format!("package {}", file.text(name)), "package", node.end_byte(), true));
            }
            "function_declaration" | "method_declaration" => {
                let Some(name) = node.child_by_field_name("name") else { continue };
                let name = file.text(name).to_string();
                let public = exported(&name);
                let end = node.child_by_field_name("body").map_or(node.end_byte(), |b| b.start_byte());
                let (name, kind) = match node.child_by_field_name("receiver").and_then(|r| receiver_type(file, r)) {
                    Some(ty) => (format!("{ty}::{name}"), "method"),
                    None => (name, "fn"),
                };
                out.push(symbol(file, node, name, kind, end, public));
            }
            "type_declaration" => {
                let specs: Vec<Node> = node.named_children(&mut node.walk()).filter(|c| matches!(c.kind(), "type_spec" | "type_alias")).collect();
                let single = specs.len() == 1 && !has_paren(node);
                for spec in specs {
                    out.push(type_symbol(file, if single { node } else { spec }, spec, !single));
                }
            }
            "const_declaration" | "var_declaration" => {
                let kw = if node.kind() == "const_declaration" { "const" } else { "var" };
                let mut specs = Vec::new();
                for c in node.named_children(&mut node.walk()) {
                    match c.kind() {
                        "const_spec" | "var_spec" => specs.push(c),
                        "var_spec_list" => specs.extend(c.named_children(&mut c.walk()).filter(|s| s.kind() == "var_spec")),
                        _ => {}
                    }
                }
                let single = specs.len() == 1 && !has_paren(node) && !node.named_children(&mut node.walk()).any(|c| c.kind() == "var_spec_list");
                for spec in specs {
                    let range = if single { node } else { spec };
                    let mut cur = spec.walk();
                    for name in spec.children_by_field_name("name", &mut cur).filter(|n| n.kind() == "identifier") {
                        let name = file.text(name).to_string();
                        let mut sym = symbol(file, range, name.clone(), kw, range.end_byte(), exported(&name));
                        if !single {
                            sym.sig = format!("{kw} {}", sym.sig);
                        }
                        sym.sig = hide_secret(&name, std::mem::take(&mut sym.sig));
                        if sym.sig.len() > 80
                            && let Some(i) = sym.sig.find(" = ")
                        {
                            sym.sig = format!("{} = …", &sym.sig[..i]);
                        }
                        out.push(sym);
                    }
                }
            }
            _ => {}
        }
    }
}

/// `type X struct {…}` / `type X interface {…}` / `type X = Y` / `type X Y`.
/// `range`: the node the symbol spans (the declaration when it is alone).
fn type_symbol(file: &Parsed, range: Node, spec: Node, grouped: bool) -> Symbol {
    let name = spec.child_by_field_name("name").map_or(String::new(), |n| file.text(n).to_string());
    let ty = spec.child_by_field_name("type");
    let (kind, sig_end) = match ty.map(|t| (t, t.kind())) {
        Some((t, "struct_type")) => ("struct", t.named_child(0).map_or(t.end_byte(), |b| b.start_byte())),
        Some((t, "interface_type")) => ("interface", t.start_byte() + file.text(t).find('{').unwrap_or(t.end_byte() - t.start_byte())),
        _ => ("type", range.end_byte()),
    };
    let public = exported(&name);
    let mut sym = symbol(file, range, name, kind, sig_end, public);
    if grouped {
        sym.sig = format!("type {}", sym.sig);
    }
    match ty.map(|t| (t, t.kind())) {
        Some((t, "struct_type")) => {
            if let Some(list) = t.named_child(0) {
                fields(file, list, &mut sym.children);
            }
        }
        Some((t, "interface_type")) => {
            for m in t.named_children(&mut t.walk()) {
                match m.kind() {
                    "method_elem" => {
                        let Some(n) = m.child_by_field_name("name") else { continue };
                        let n = file.text(n).to_string();
                        let public = exported(&n);
                        sym.children.push(symbol(file, m, n, "method", m.end_byte(), public));
                    }
                    "type_elem" => {
                        let text = collapse(file.text(m));
                        sym.children.push(symbol(file, m, text, "embed", m.end_byte(), true));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    sym
}

fn fields(file: &Parsed, list: Node, out: &mut Vec<Symbol>) {
    for f in list.named_children(&mut list.walk()).filter(|c| c.kind() == "field_declaration") {
        let mut cur = f.walk();
        let names: Vec<String> = f.children_by_field_name("name", &mut cur).map(|n| file.text(n).to_string()).collect();
        // Embedded `*sync.Mutex` / `models.User`: the field is named after the type.
        let names = if names.is_empty() { f.child_by_field_name("type").map(|t| vec![type_base(file.text(t))]).unwrap_or_default() } else { names };
        for name in names {
            let public = exported(&name);
            out.push(symbol(file, f, name, "field", f.end_byte(), public));
        }
    }
}

/// `*pkg.Name[T]` -> `Name`.
fn type_base(t: &str) -> String {
    let t = t.trim_start_matches('*');
    let t = t.split('[').next().unwrap_or(t);
    t.rsplit('.').next().unwrap_or(t).trim().to_string()
}

/// `(s *Store[T])` -> `Store`.
fn receiver_type(file: &Parsed, recv: Node) -> Option<String> {
    let p = recv.named_children(&mut recv.walk()).find(|c| c.kind() == "parameter_declaration")?;
    let t = type_base(file.text(p.child_by_field_name("type")?));
    (!t.is_empty()).then_some(t)
}

fn has_paren(n: Node) -> bool {
    n.children(&mut n.walk()).any(|c| c.kind() == "(")
}

fn exported(name: &str) -> bool {
    name.rsplit("::").next().and_then(|n| n.chars().next()).is_some_and(char::is_uppercase)
}

fn symbol(file: &Parsed, node: Node, name: String, kind: &'static str, sig_end: usize, public: bool) -> Symbol {
    let mut sig = collapse(&file.source[node.start_byte()..sig_end.max(node.start_byte())]);
    while let Some(s) = sig.strip_suffix(['{', ';', ' ']) {
        sig = s.to_string();
    }
    let (doc, full_start) = doc(file, node);
    Symbol {
        name,
        kind,
        sig: truncate(sig, MAX_SIG),
        doc,
        public,
        start_line: node.start_position().row + 1,
        end_line: node.end_position().row + 1,
        name_line: node.start_position().row + 1,
        full_start,
        full_end: node.end_byte(),
        children: Vec::new(),
    }
}

/// `//` (or `/* */`) comments directly above `node`: their first line of
/// text, and where they start.
fn doc(file: &Parsed, node: Node) -> (Option<String>, usize) {
    let mut start = node.start_byte();
    let mut row = node.start_position().row;
    let mut texts = Vec::new();
    let mut prev = node.prev_sibling();
    while let Some(p) = prev {
        if p.kind() != "comment" || p.end_position().row + 1 != row {
            break;
        }
        texts.push(file.text(p));
        start = p.start_byte();
        row = p.start_position().row;
        prev = p.prev_sibling();
    }
    texts.reverse();
    let first = texts
        .iter()
        .flat_map(|t| t.lines())
        .map(|l| l.trim().trim_start_matches("//").trim_start_matches("/*").trim_end_matches("*/").trim())
        .find(|l| !l.is_empty() && !l.starts_with("go:"))
        .map(|l| truncate(l.to_string(), MAX_SIG));
    (first, start)
}

/* ------------------------------ deps ----------------------------- */

/// Go modules and packages of the project.
#[derive(Default)]
pub struct GoIndex {
    /// (module dir, module path), longest path first.
    modules: Vec<(PathBuf, String)>,
    /// Package directory -> its non-test .go files.
    packages: HashMap<PathBuf, Vec<PathBuf>>,
}

impl GoIndex {
    pub fn build(files: &HashSet<PathBuf>) -> GoIndex {
        let mut idx = GoIndex::default();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "go")) {
            let Some(dir) = f.parent() else { continue };
            if !f.to_string_lossy().ends_with("_test.go") {
                idx.packages.entry(dir.to_path_buf()).or_default().push(f.clone());
            }
            // The nearest go.mod above each package directory.
            for d in dir.ancestors() {
                if !seen.insert(d.to_path_buf()) {
                    break;
                }
                if let Some(m) = std::fs::read_to_string(d.join("go.mod")).ok().as_deref().and_then(module_path) {
                    idx.modules.push((d.to_path_buf(), m));
                    break;
                }
            }
        }
        for v in idx.packages.values_mut() {
            v.sort();
        }
        idx.modules.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
        idx
    }

    /// The package directory of import path `p`, if it is in the project.
    fn resolve(&self, p: &str) -> Option<&Vec<PathBuf>> {
        self.modules.iter().find_map(|(dir, m)| {
            let rest = p.strip_prefix(m.as_str())?;
            let rest = if rest.is_empty() { "" } else { rest.strip_prefix('/')? };
            self.packages.get(&dir.join(rest))
        })
    }
}

/// `module example.com/app` from go.mod text.
pub fn module_path(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_prefix("module ")).map(|m| m.trim().trim_matches('"').to_string())
}

/// Every file of each imported project package, with the names this file
/// takes from it (`pkg.Name`), or `*` when none can be told.
pub fn deps(idx: &GoIndex, file: &Parsed) -> Vec<(PathBuf, Vec<String>)> {
    if idx.modules.is_empty() {
        return Vec::new();
    }
    let mut imports: Vec<(String, &Vec<PathBuf>)> = Vec::new();
    walk(file.root(), |n| {
        if n.kind() != "import_spec" {
            return;
        }
        let Some(path) = n.child_by_field_name("path") else { return };
        let path = file.text(path).trim_matches(['"', '`']);
        let Some(files) = idx.resolve(path) else { return };
        let alias = match n.child_by_field_name("name") {
            Some(a) => file.text(a).to_string(),
            None => package_name(files).unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_string()),
        };
        imports.push((alias, files));
    });
    if imports.is_empty() {
        return Vec::new();
    }
    // `pkg.Name` in expressions and types.
    let mut used: HashMap<&str, Vec<String>> = HashMap::new();
    walk(file.root(), |n| {
        let (pkg, name) = match n.kind() {
            "selector_expression" => (n.child_by_field_name("operand"), n.child_by_field_name("field")),
            "qualified_type" => (n.child_by_field_name("package"), n.child_by_field_name("name")),
            _ => return,
        };
        let (Some(pkg), Some(name)) = (pkg, name) else { return };
        if matches!(pkg.kind(), "identifier" | "package_identifier") {
            let list = used.entry(file.text(pkg)).or_default();
            let name = file.text(name).to_string();
            if !list.contains(&name) {
                list.push(name);
            }
        }
    });
    let mut out = Vec::new();
    for (alias, files) in imports {
        let names = match used.get(alias.as_str()) {
            Some(names) if alias != "." && alias != "_" => names.clone(),
            _ => vec!["*".to_string()],
        };
        for f in files {
            out.push((f.clone(), names.clone()));
        }
    }
    out
}

/// The `package x` name of a package's files.
fn package_name(files: &[PathBuf]) -> Option<String> {
    let text = std::fs::read_to_string(files.first()?).ok()?;
    text.lines().find_map(|l| l.strip_prefix("package ")).map(|p| p.split_whitespace().next().unwrap_or("").to_string())
}

/* ---------------------------- overview --------------------------- */

/// go.mod: module, Go version, direct and indirect requirements, replaces.
pub fn manifest(rel: &str, text: &str, out: &mut String) {
    let mut go = String::new();
    let (mut direct, mut indirect, mut replace) = (Vec::new(), Vec::new(), 0);
    let mut block = "";
    for line in text.lines().map(str::trim) {
        let line = line.split("//").next().unwrap_or("").trim().to_string() + if line.contains("// indirect") { " //indirect" } else { "" };
        let line = line.as_str();
        if line == ")" {
            block = "";
            continue;
        }
        let (kw, rest) = match line.split_once(' ') {
            Some((k, r)) if block.is_empty() => (k, r.trim()),
            _ => (block, line),
        };
        if rest == "(" {
            block = match kw {
                "require" => "require",
                "replace" => "replace",
                _ => "other",
            };
            continue;
        }
        match kw {
            "go" => go = rest.to_string(),
            "require" => {
                let mut parts = rest.split_whitespace();
                let (Some(m), Some(v)) = (parts.next(), parts.next()) else { continue };
                let dep = format!("{m}@{v}");
                if rest.ends_with("//indirect") { indirect.push(dep) } else { direct.push(dep) }
            }
            "replace" if !rest.is_empty() => replace += 1,
            _ => {}
        }
    }
    let module = module_path(text).unwrap_or_default();
    let go = if go.is_empty() { String::new() } else { format!(" (go {go})") };
    let _ = writeln!(out, "  {rel}: module {module}{go}");
    for (label, list) in [("require", &direct), ("indirect", &indirect)] {
        if !list.is_empty() {
            let _ = writeln!(out, "    {label} ({}): {}", list.len(), truncate(list.join(", "), 900));
        }
    }
    if replace > 0 {
        let _ = writeln!(out, "    replace: {replace}");
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use super::*;

    fn outline(src: &str) -> Vec<String> {
        let file = Parsed::from_source(Path::new("x.go"), crate::lang::Lang::Go, src.to_string()).unwrap();
        let mut syms = Vec::new();
        items(&file, file.root(), &mut syms);
        let mut out = Vec::new();
        fn rec(s: &[Symbol], depth: usize, out: &mut Vec<String>) {
            for s in s {
                out.push(format!("{}{} {} {} | {}", "  ".repeat(depth), s.start_line, s.kind, s.name, s.sig));
                rec(&s.children, depth + 1, out);
            }
        }
        rec(&syms, 0, &mut out);
        out
    }

    #[test]
    fn symbols() {
        let src = "package app\n\n// Point is a point.\ntype Point struct {\n\tX, Y int\n\t*sync.Mutex\n}\n\ntype (\n\tID = string\n\tShape interface {\n\t\tArea() float64\n\t\tfmt.Stringer\n\t}\n)\n\nconst (\n\tA = iota\n\tb\n)\n\nvar apiKey = \"secret\"\n\nfunc (p *Point[T]) Move(dx int) {}\n\nfunc New() *Point { return nil }\n";
        let got = outline(src);
        let want = [
            "1 package package app | package app",
            "4 struct Point | type Point struct",
            "  5 field X | X, Y int",
            "  5 field Y | X, Y int",
            "  6 field Mutex | *sync.Mutex",
            "10 type ID | type ID = string",
            "11 interface Shape | type Shape interface",
            "  12 method Area | Area() float64",
            "  13 embed fmt.Stringer | fmt.Stringer",
            "18 const A | const A = iota",
            "19 const b | const b",
            "22 var apiKey | var apiKey = …",
            "24 method Point::Move | func (p *Point[T]) Move(dx int)",
            "26 fn New | func New() *Point",
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn go_mod_summary() {
        let text = "module example.com/app\n\ngo 1.22\n\nrequire github.com/a/b v1.0.0\n\nrequire (\n\tgithub.com/c/d v0.2.0\n\tgolang.org/x/e v0.1.0 // indirect\n)\n\nreplace github.com/a/b => ../b\n";
        let mut out = String::new();
        manifest("go.mod", text, &mut out);
        assert_eq!(
            out,
            "  go.mod: module example.com/app (go 1.22)\n    require (2): github.com/a/b@v1.0.0, github.com/c/d@v0.2.0\n    indirect (1): golang.org/x/e@v0.1.0\n    replace: 1\n"
        );
    }
}
