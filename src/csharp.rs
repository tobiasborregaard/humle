//! C#: symbols, `using` dependencies (through a namespace index, since C#
//! namespaces do not map to file paths) and .NET project detection.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use tree_sitter::Node;

use crate::lang::{Parsed, walk};
use crate::symbols::{Symbol, collapse, hide_secret, truncate};

const MAX_SIG: usize = 160;

/* ---------------------------- symbols ---------------------------- */

/// Namespaces are one-line entries followed by their types at the same
/// level, so maps and name lists show the types, not one namespace each.
pub fn items(file: &Parsed, container: Node, out: &mut Vec<Symbol>) {
    members(file, container, None, out);
}

/// `parent`: kind of the enclosing type, `None` at namespace level.
fn members(file: &Parsed, container: Node, parent: Option<&str>, out: &mut Vec<Symbol>) {
    for node in container.named_children(&mut container.walk()) {
        let k = node.kind();
        if k.starts_with("preproc_if") || k.starts_with("preproc_el") {
            members(file, node, parent, out);
            continue;
        }
        let name_of = |n: Node| n.child_by_field_name("name").map(|n| file.text(n).to_string());
        match k {
            "namespace_declaration" | "file_scoped_namespace_declaration" => {
                let Some(name) = node.child_by_field_name("name") else { continue };
                let mut sym = symbol(file, node, file.text(name).to_string(), "namespace", None, true);
                sym.sig = format!("namespace {}", file.text(name));
                if k == "namespace_declaration" {
                    sym.end_line = name.end_position().row + 1;
                    sym.full_end = name.end_byte();
                }
                out.push(sym);
                if let Some(body) = node.child_by_field_name("body") {
                    members(file, body, None, out);
                }
            }
            "global_statement" => members(file, node, parent, out),
            "class_declaration" | "struct_declaration" | "record_declaration" | "interface_declaration" | "enum_declaration" => {
                let Some(name) = name_of(node) else { continue };
                let kind = match k {
                    "class_declaration" => "class",
                    "struct_declaration" => "struct",
                    "record_declaration" => "record",
                    "interface_declaration" => "interface",
                    _ => "enum",
                };
                let body = node.child_by_field_name("body");
                let mut sym = symbol(file, node, name, kind, body, visible(file, node, parent));
                if let Some(body) = body {
                    members(file, body, Some(kind), &mut sym.children);
                }
                out.push(sym);
            }
            "delegate_declaration" => {
                let Some(name) = name_of(node) else { continue };
                out.push(symbol(file, node, name, "delegate", None, visible(file, node, parent)));
            }
            "method_declaration" | "constructor_declaration" | "destructor_declaration" | "local_function_statement" => {
                let Some(mut name) = name_of(node) else { continue };
                let kind = match k {
                    "constructor_declaration" => "ctor",
                    "local_function_statement" => "fn",
                    _ => "method",
                };
                if k == "destructor_declaration" {
                    name = format!("~{name}");
                }
                let body = node.child_by_field_name("body");
                out.push(symbol(file, node, name, kind, body, visible(file, node, parent)));
            }
            "operator_declaration" | "conversion_operator_declaration" => {
                let op = node.child_by_field_name("operator").or_else(|| node.child_by_field_name("type"));
                let name = format!("operator {}", op.map_or("", |o| file.text(o)));
                let body = node.child_by_field_name("body");
                out.push(symbol(file, node, name, "method", body, visible(file, node, parent)));
            }
            "property_declaration" | "indexer_declaration" | "event_declaration" => {
                let name = if k == "indexer_declaration" { Some("this".to_string()) } else { name_of(node) };
                let Some(name) = name else { continue };
                // `{ get; set; }` stays in the signature, accessor bodies do not.
                let acc = node.child_by_field_name("accessors").filter(|a| {
                    a.named_children(&mut a.walk()).any(|x| x.child_by_field_name("body").is_some())
                });
                let kind = if k == "event_declaration" { "event" } else { "property" };
                let mut sym = symbol(file, node, name, kind, acc, visible(file, node, parent));
                sym.sig = hide_secret(&sym.name, std::mem::take(&mut sym.sig));
                out.push(sym);
            }
            "field_declaration" | "event_field_declaration" => {
                let kind = if k == "field_declaration" { "field" } else { "event" };
                let public = visible(file, node, parent);
                let Some(decl) = node.named_children(&mut node.walk()).find(|c| c.kind() == "variable_declaration") else { continue };
                for v in decl.named_children(&mut decl.walk()).filter(|c| c.kind() == "variable_declarator") {
                    let Some(name) = name_of(v) else { continue };
                    let mut sym = symbol(file, node, name, kind, None, public);
                    sym.sig = hide_secret(&sym.name, std::mem::take(&mut sym.sig));
                    if sym.sig.len() > 80
                        && let Some(i) = sym.sig.find(" = ") {
                            sym.sig = format!("{} = …", &sym.sig[..i]);
                        }
                    out.push(sym);
                }
            }
            "enum_member_declaration" => {
                let Some(name) = name_of(node) else { continue };
                out.push(symbol(file, node, name, "field", None, true));
            }
            _ => {}
        }
    }
}

/// Public for `--pub`: public / protected / internal members, interface and
/// enum members, explicit interface implementations, and top-level types
/// (internal by default).
fn visible(file: &Parsed, node: Node, parent: Option<&str>) -> bool {
    if matches!(parent, Some("interface" | "enum")) {
        return true;
    }
    let mut access = false;
    for c in node.named_children(&mut node.walk()) {
        match c.kind() {
            "explicit_interface_specifier" => return true,
            "modifier" => match file.text(c) {
                "public" | "protected" | "internal" => return true,
                "private" => access = true,
                _ => {}
            },
            _ => {}
        }
    }
    parent.is_none() && !access && node.kind() != "local_function_statement"
}

fn symbol(file: &Parsed, node: Node, name: String, kind: &'static str, body: Option<Node>, public: bool) -> Symbol {
    // Attributes are children of the declaration: the signature starts after them.
    let head = node
        .children(&mut node.walk())
        .find(|c| !matches!(c.kind(), "attribute_list" | "comment") && !c.kind().starts_with("preproc"))
        .unwrap_or(node);
    let end = match body {
        Some(b) if file.text(b).starts_with('{') => b.start_byte(),
        _ => node.end_byte(),
    };
    let mut sig = collapse(&file.source[head.start_byte()..end.max(head.start_byte())]);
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
        start_line: head.start_position().row + 1,
        end_line: node.end_position().row + 1,
        name_line: head.start_position().row + 1,
        full_start,
        full_end: node.end_byte(),
        children: Vec::new(),
    }
}

/// `///` (or `/** */`) comments directly above `node`: the first line of
/// text with XML tags removed, and where the comments start.
fn doc(file: &Parsed, node: Node) -> (Option<String>, usize) {
    let mut start = node.start_byte();
    let mut row = node.start_position().row;
    let mut texts = Vec::new();
    let mut prev = node.prev_sibling();
    while let Some(p) = prev {
        let t = file.text(p);
        if p.kind() != "comment" || !(t.starts_with("///") || t.starts_with("/**")) || p.end_position().row + 1 < row {
            break;
        }
        texts.push(t);
        start = p.start_byte();
        row = p.start_position().row;
        prev = p.prev_sibling();
    }
    texts.reverse();
    let first = texts
        .iter()
        .flat_map(|t| t.lines())
        .map(|l| strip_tags(l.trim().trim_start_matches('/').trim_start_matches('*').trim_end_matches("*/")))
        .find(|l| !l.is_empty())
        .map(|l| truncate(l, MAX_SIG));
    (first, start)
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.trim().to_string()
}

/* ------------------------- dependencies -------------------------- */

/// A file, its `(namespace, type)` declarations and its global usings.
type FileFacts = (PathBuf, Vec<(String, String)>, Vec<String>);

/// Namespace -> the project files declaring types in it.
#[derive(Default)]
pub struct NsIndex {
    by_ns: HashMap<String, Vec<(PathBuf, Vec<String>)>>,
    /// `global using X;` anywhere in the project applies to every file.
    global_usings: Vec<String>,
}

impl NsIndex {
    pub fn build(files: &HashSet<PathBuf>) -> NsIndex {
        let mut cs: Vec<&PathBuf> = files.iter().filter(|f| f.extension().is_some_and(|e| e == "cs")).collect();
        let mut idx = NsIndex::default();
        if cs.is_empty() {
            return idx;
        }
        cs.sort();
        let facts: Vec<FileFacts> = cs
            .par_iter()
            .filter_map(|f| {
                let p = Parsed::load(f)?;
                let mut types = Vec::new();
                declared(&p, p.root(), "", &mut types);
                let globals = usings(&p).into_iter().filter(|(g, _)| *g).map(|(_, u)| u).collect();
                Some(((*f).clone(), types, globals))
            })
            .collect();
        for (f, types, globals) in facts {
            let mut per_ns: HashMap<String, Vec<String>> = HashMap::new();
            for (ns, ty) in types {
                per_ns.entry(ns).or_default().push(ty);
            }
            for (ns, tys) in per_ns {
                idx.by_ns.entry(ns).or_default().push((f.clone(), tys));
            }
            for g in globals {
                if !idx.global_usings.contains(&g) {
                    idx.global_usings.push(g);
                }
            }
        }
        idx
    }
}

/// `(namespace, type)` for every non-nested type and delegate in the file.
fn declared(file: &Parsed, container: Node, ns: &str, out: &mut Vec<(String, String)>) {
    let mut here = ns.to_string();
    for c in container.named_children(&mut container.walk()) {
        let name = || c.child_by_field_name("name").map(|n| collapse(file.text(n)));
        match c.kind() {
            "file_scoped_namespace_declaration" => {
                if let Some(n) = name() {
                    here = join(ns, &n);
                }
            }
            "namespace_declaration" => {
                if let (Some(n), Some(body)) = (name(), c.child_by_field_name("body")) {
                    declared(file, body, &join(&here, &n), out);
                }
            }
            "class_declaration" | "struct_declaration" | "record_declaration" | "interface_declaration" | "enum_declaration"
            | "delegate_declaration" => {
                if let Some(n) = name() {
                    out.push((here.clone(), n));
                }
            }
            k if k.starts_with("preproc_if") || k.starts_with("preproc_el") => declared(file, c, &here, out),
            _ => {}
        }
    }
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() { b.to_string() } else { format!("{a}.{b}") }
}

/// `(global, dotted path)` of each `using` directive: `using static X.Y;`
/// and `using A = X.Y;` give `X.Y`.
fn usings(file: &Parsed) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    walk(file.root(), |n| {
        if n.kind() != "using_directive" {
            return;
        }
        let t = collapse(file.text(n));
        let t = t.trim_end_matches(';').trim();
        let (global, t) = match t.strip_prefix("global ") {
            Some(r) => (true, r.trim()),
            None => (false, t),
        };
        let t = t.strip_prefix("using").unwrap_or(t).trim();
        let t = t.strip_prefix("static ").unwrap_or(t).trim();
        let t = t.split_once('=').map_or(t, |(_, r)| r).trim();
        let t = t.split('<').next().unwrap_or(t).trim().trim_start_matches("global::");
        if !t.is_empty() {
            out.push((global, t.replace(' ', "")));
        }
    });
    out
}

/// Files whose types this file uses, found through its `using`s, global
/// usings, and its own namespace and the ones enclosing it.
pub fn deps(idx: &NsIndex, file: &Parsed) -> Vec<(PathBuf, Vec<String>)> {
    if idx.by_ns.is_empty() {
        return Vec::new();
    }
    let mut ids: HashSet<&str> = HashSet::new();
    walk(file.root(), |n| {
        if n.kind() == "identifier" {
            ids.insert(file.text(n));
        }
    });
    let mut spaces: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if !spaces.contains(&s) {
            spaces.push(s);
        }
    };
    let mut own = Vec::new();
    declared(file, file.root(), "", &mut own);
    for (ns, _) in own {
        let mut prefix = String::new();
        for seg in ns.split('.') {
            prefix = join(&prefix, seg);
            add(prefix.clone());
        }
    }
    add(String::new()); // the global namespace
    let mine: Vec<String> = usings(file).into_iter().map(|(_, u)| u).collect();
    let explicit: Vec<String> = mine.iter().chain(&idx.global_usings).cloned().collect();
    let mut out = Vec::new();
    for u in explicit {
        if idx.by_ns.contains_key(&u) {
            add(u);
        } else if let Some((ns, ty)) = u.rsplit_once('.')
            && let Some(files) = idx.by_ns.get(ns)
        {
            // `using static X.Y.Cls;` / `using Cls = X.Y.Cls;`
            for (f, tys) in files {
                if tys.iter().any(|t| t == ty) {
                    out.push((f.clone(), vec![ty.to_string()]));
                }
            }
        }
    }
    for ns in &spaces {
        let before = out.len();
        for (f, tys) in idx.by_ns.get(ns).into_iter().flatten() {
            let used: Vec<String> = tys.iter().filter(|t| ids.contains(t.as_str())).cloned().collect();
            if !used.is_empty() {
                out.push((f.clone(), used));
                    }
                }
                // A `using` of this file that names none of the types: extension
                // methods (or an unused using), so the whole namespace.
                if out.len() == before && mine.contains(ns) {
                    for (f, _) in idx.by_ns.get(ns).into_iter().flatten() {
                        out.push((f.clone(), vec!["*".to_string()]));
            }
        }
    }
    out
}

/* ---------------------------- projects --------------------------- */

/// The solution or project file `dotnet build` should get in `dir`, if
/// `dir` holds one: a solution first, then a project.
pub fn build_target(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "sln" || e == "slnx" || e == "csproj"))
        .collect();
    found.sort_by_key(|p| (p.extension().is_some_and(|e| e == "csproj"), p.clone()));
    found.into_iter().next()
}
