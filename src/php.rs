//! PHP: symbols, `use` / `require` dependencies (through a declaration
//! index and composer.json PSR-4 maps) and the composer.json summary.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use rayon::prelude::*;
use serde_json::Value;
use tree_sitter::Node;

use crate::lang::{Parsed, walk};
use crate::symbols::{Symbol, collapse, hide_secret, truncate};

const MAX_SIG: usize = 160;

/* ---------------------------- symbols ---------------------------- */

/// Namespaces are one-line entries followed by their declarations at the
/// same level, as in C#.
pub fn items(file: &Parsed, container: Node, out: &mut Vec<Symbol>) {
    members(file, container, false, out);
}

/// `in_type`: inside a class, interface, trait or enum body.
fn members(file: &Parsed, container: Node, in_type: bool, out: &mut Vec<Symbol>) {
    for node in container.named_children(&mut container.walk()) {
        let name_of = |n: Node| n.child_by_field_name("name").map(|n| file.text(n).to_string());
        match node.kind() {
            "namespace_definition" => {
                let body = node.child_by_field_name("body");
                if let Some(name) = node.child_by_field_name("name") {
                    let mut sym = symbol(file, node, file.text(name).to_string(), "namespace", None, true);
                    sym.sig = format!("namespace {}", file.text(name));
                    if body.is_some() {
                        sym.end_line = name.end_position().row + 1;
                        sym.full_end = name.end_byte();
                    }
                    out.push(sym);
                }
                if let Some(body) = body {
                    members(file, body, false, out);
                }
            }
            k @ ("class_declaration" | "interface_declaration" | "trait_declaration" | "enum_declaration") => {
                let Some(name) = name_of(node) else { continue };
                let kind = match k {
                    "class_declaration" => "class",
                    "interface_declaration" => "interface",
                    "trait_declaration" => "trait",
                    _ => "enum",
                };
                let body = node.child_by_field_name("body");
                let mut sym = symbol(file, node, name, kind, body, true);
                if let Some(body) = body {
                    members(file, body, true, &mut sym.children);
                }
                out.push(sym);
            }
            "function_definition" => {
                let Some(name) = name_of(node) else { continue };
                out.push(symbol(file, node, name, "fn", node.child_by_field_name("body"), true));
            }
            "method_declaration" => {
                let Some(name) = name_of(node) else { continue };
                let ctor = name.eq_ignore_ascii_case("__construct");
                let public = visible(file, node);
                out.push(symbol(file, node, name, if ctor { "ctor" } else { "method" }, node.child_by_field_name("body"), public));
                // Promoted constructor parameters are properties too.
                if ctor && let Some(ps) = node.child_by_field_name("parameters") {
                    for p in ps.named_children(&mut ps.walk()).filter(|p| p.kind() == "property_promotion_parameter") {
                        let Some(var) = p.child_by_field_name("name") else { continue };
                        let mut sym = symbol(file, p, var_name(file, var), "field", None, visible(file, p));
                        sym.doc = None;
                        sym.full_start = sym.full_start.max(p.start_byte());
                        out.push(sym);
                    }
                }
            }
            "property_declaration" => {
                let public = visible(file, node);
                for el in node.named_children(&mut node.walk()).filter(|c| c.kind() == "property_element") {
                    let Some(var) = el.child_by_field_name("name") else { continue };
                    let mut sym = symbol(file, node, var_name(file, var), "field", None, public);
                    sym.sig = short_value(hide_secret(&sym.name, std::mem::take(&mut sym.sig)));
                    out.push(sym);
                }
            }
            "const_declaration" => {
                let public = !in_type || visible(file, node);
                for el in node.named_children(&mut node.walk()).filter(|c| c.kind() == "const_element") {
                    let Some(name) = el.named_children(&mut el.walk()).find(|c| c.kind() == "name") else { continue };
                    let mut sym = symbol(file, node, file.text(name).to_string(), "const", None, public);
                    sym.sig = short_value(hide_secret(&sym.name, std::mem::take(&mut sym.sig)));
                    out.push(sym);
                }
            }
            "enum_case" => {
                let Some(name) = name_of(node) else { continue };
                out.push(symbol(file, node, name, "field", None, true));
            }
            _ => {}
        }
    }
}

/// `$name` -> `name`.
fn var_name(file: &Parsed, var: Node) -> String {
    file.text(var).trim_start_matches('$').to_string()
}

fn short_value(sig: String) -> String {
    match sig.find(" = ") {
        Some(i) if sig.len() > 80 => format!("{} = …", &sig[..i]),
        _ => sig,
    }
}

/// Public for `--pub`: anything not `private` (protected members are API for subclasses).
fn visible(file: &Parsed, node: Node) -> bool {
    !node
        .named_children(&mut node.walk())
        .any(|c| c.kind() == "visibility_modifier" && file.text(c).eq_ignore_ascii_case("private"))
}

fn symbol(file: &Parsed, node: Node, name: String, kind: &'static str, body: Option<Node>, public: bool) -> Symbol {
    // Attributes (`#[Route]`) are children of the declaration: the signature starts after them.
    let head = node
        .children(&mut node.walk())
        .find(|c| !matches!(c.kind(), "attribute_list" | "comment"))
        .unwrap_or(node);
    let end = match body {
        Some(b) if file.text(b).starts_with('{') => b.start_byte(),
        _ => node.end_byte(),
    };
    let mut sig = collapse(&file.source[head.start_byte()..end.max(head.start_byte())]);
    while let Some(s) = sig.strip_suffix(['{', ';', ' ']) {
        sig = s.to_string();
    }
    let sig = sig.replace("( ", "(").replace(", )", ")").replace(",)", ")");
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

/// A `/** ... */` comment directly above `node`: its first line of text
/// (tags like `@param` skipped), and where it starts.
fn doc(file: &Parsed, node: Node) -> (Option<String>, usize) {
    let Some(p) = node.prev_sibling() else { return (None, node.start_byte()) };
    let t = file.text(p);
    if p.kind() != "comment" || !t.starts_with("/**") || p.end_position().row + 1 < node.start_position().row {
        return (None, node.start_byte());
    }
    let first = t
        .lines()
        .map(|l| l.trim().trim_start_matches("/**").trim_end_matches("*/").trim_start_matches('*').trim())
        .find(|l| !l.is_empty() && !l.starts_with('@'))
        .map(|l| truncate(l.to_string(), MAX_SIG));
    (first, p.start_byte())
}

/* ------------------------- dependencies -------------------------- */

/// What a project's PHP files declare, and its composer PSR-4 maps.
#[derive(Default)]
pub struct PhpIndex {
    /// Lower-cased fully qualified name (no leading `\`) of every class,
    /// interface, trait, enum, function and constant -> declaring files.
    defs: HashMap<String, Vec<PathBuf>>,
    /// `(namespace prefix, directory)`, longest prefix first.
    psr4: Vec<(String, PathBuf)>,
    files: HashSet<PathBuf>,
    root: PathBuf,
}

impl PhpIndex {
    pub fn build(root: &Path, files: &HashSet<PathBuf>) -> PhpIndex {
        let php: Vec<&PathBuf> = files.iter().filter(|f| f.extension().is_some_and(|e| e == "php")).collect();
        let mut idx = PhpIndex { root: root.to_path_buf(), ..Default::default() };
        if php.is_empty() {
            return idx;
        }
        let decls: Vec<(PathBuf, Vec<String>)> = php
            .par_iter()
            .filter_map(|f| {
                let p = Parsed::load(f)?;
                let mut names = Vec::new();
                declared(&p, p.root(), "", &mut names);
                Some(((*f).clone(), names))
            })
            .collect();
        for (f, names) in decls {
            for n in names {
                let e = idx.defs.entry(n.to_lowercase()).or_default();
                if !e.contains(&f) {
                    e.push(f.clone());
                }
            }
        }
        // composer.json files in the directories holding PHP files and their parents.
        let mut dirs: HashSet<PathBuf> = HashSet::new();
        for f in &php {
            let mut d = f.parent();
            while let Some(dir) = d {
                if !dir.starts_with(root) || !dirs.insert(dir.to_path_buf()) {
                    break;
                }
                d = dir.parent();
            }
        }
        let mut dirs: Vec<PathBuf> = dirs.into_iter().filter(|d| d.join("composer.json").is_file()).collect();
        dirs.sort();
        for d in dirs {
            idx.psr4.extend(psr4(&d));
        }
        idx.psr4.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.1.cmp(&b.1)));
        idx.files = php.into_iter().cloned().collect();
        idx
    }

    /// The file declaring `fqn`: PSR-4 first for classes (what composer
    /// autoloads), then the declaration index.
    fn resolve(&self, fqn: &str, class: bool) -> Vec<PathBuf> {
        if class {
            for (prefix, dir) in &self.psr4 {
                if let Some(rest) = fqn.strip_prefix(prefix.as_str())
                    && let Some(f) = self.known(&dir.join(format!("{}.php", rest.replace('\\', "/"))))
                {
                    return vec![f];
                }
            }
        }
        self.defs.get(&fqn.to_lowercase()).cloned().unwrap_or_default()
    }

    fn known(&self, p: &Path) -> Option<PathBuf> {
        let p = normalize(p);
        if self.files.contains(&p) {
            return Some(p);
        }
        let c = p.canonicalize().ok()?;
        self.files.contains(&c).then_some(c)
    }
}

/// `(prefix, dir)` pairs from `autoload` and `autoload-dev` `psr-4` in `dir/composer.json`.
fn psr4(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(text) = std::fs::read_to_string(dir.join("composer.json")) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    let mut out = Vec::new();
    for key in ["autoload", "autoload-dev"] {
        let Some(map) = v.get(key).and_then(|a| a.get("psr-4")).and_then(Value::as_object) else { continue };
        for (prefix, paths) in map {
            let paths: Vec<&str> = match paths {
                Value::String(s) => vec![s.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => continue,
            };
            for p in paths {
                out.push((prefix.trim_start_matches('\\').to_string(), dir.join(p)));
            }
        }
    }
    out
}

/// Remove `.` and `..` components without touching the disk.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

fn join(ns: &str, name: &str) -> String {
    if ns.is_empty() { name.to_string() } else { format!("{ns}\\{name}") }
}

/// Fully qualified names of the classes, interfaces, traits, enums,
/// functions and constants declared at namespace level.
fn declared(file: &Parsed, container: Node, ns: &str, out: &mut Vec<String>) {
    let mut here = ns.to_string();
    for c in container.named_children(&mut container.walk()) {
        let name = c.child_by_field_name("name").map(|n| file.text(n).to_string());
        match c.kind() {
            "namespace_definition" => {
                let n = name.unwrap_or_default();
                match c.child_by_field_name("body") {
                    Some(body) => declared(file, body, &n, out),
                    None => here = n,
                }
            }
            "class_declaration" | "interface_declaration" | "trait_declaration" | "enum_declaration" | "function_definition" => {
                if let Some(n) = name {
                    out.push(join(&here, &n));
                }
            }
            "const_declaration" => {
                for el in c.named_children(&mut c.walk()).filter(|e| e.kind() == "const_element") {
                    if let Some(n) = el.named_children(&mut el.walk()).find(|x| x.kind() == "name") {
                        out.push(join(&here, file.text(n)));
                    }
                }
            }
            _ => {}
        }
    }
}

/// `use` clauses of one namespace: lower-cased alias -> (fully qualified name, is a class).
type Aliases = HashMap<String, (String, bool)>;

/// Where a bare name may refer to a class, interface, trait or enum.
const CLASS_PARENTS: &[&str] = &[
    "named_type", "object_creation_expression", "base_clause", "class_interface_clause", "scoped_call_expression",
    "class_constant_access_expression", "scoped_property_access_expression", "use_declaration", "attribute",
    "binary_expression", "type_list", "optional_type", "union_type", "intersection_type",
];

/// Files this file uses: `use` clauses, names resolved against its namespace
/// and `use` aliases, and `require` / `include` of literal paths.
pub fn deps(idx: &PhpIndex, file: &Parsed) -> Vec<(PathBuf, Vec<String>)> {
    let mut out = Vec::new();
    let dir = file.path.parent().unwrap_or(Path::new("")).to_path_buf();
    includes(idx, file, &dir, &mut out);
    if idx.defs.is_empty() && idx.psr4.is_empty() {
        return out;
    }
    scope(idx, file, file.root(), "", &mut Aliases::new(), &mut out);
    out
}

/// One namespace's statements (`container`), with the namespace name and its `use` aliases.
fn scope(idx: &PhpIndex, file: &Parsed, container: Node, ns: &str, aliases: &mut Aliases, out: &mut Vec<(PathBuf, Vec<String>)>) {
    let mut ns = ns.to_string();
    let add = |out: &mut Vec<(PathBuf, Vec<String>)>, fqn: &str, class: bool| {
        let short = fqn.rsplit('\\').next().unwrap_or(fqn).to_string();
        for f in idx.resolve(fqn, class) {
            out.push((f, vec![short.clone()]));
        }
    };
    for c in container.named_children(&mut container.walk()) {
        match c.kind() {
            "namespace_definition" => {
                let n = c.child_by_field_name("name").map(|n| file.text(n).to_string()).unwrap_or_default();
                match c.child_by_field_name("body") {
                    Some(body) => scope(idx, file, body, &n, &mut Aliases::new(), out),
                    None => {
                        ns = n;
                        aliases.clear();
                    }
                }
            }
            "namespace_use_declaration" => {
                for (alias, fqn, class) in use_clauses(file, c) {
                    add(out, &fqn, class);
                    aliases.insert(alias.to_lowercase(), (fqn, class));
                }
            }
            _ => {
                walk(c, |n| {
                    let (text, class) = match n.kind() {
                        "qualified_name" if n.parent().is_none_or(|p| p.kind() != "namespace_use_clause") => {
                            (file.text(n).to_string(), n.parent().is_none_or(|p| p.kind() != "function_call_expression"))
                        }
                        "name" => {
                            let Some(p) = n.parent() else { return };
                            let call = p.kind() == "function_call_expression";
                            if !(call || CLASS_PARENTS.contains(&p.kind()))
                                || (p.child_by_field_name("name") == Some(n) && p.kind() != "object_creation_expression")
                            {
                                return;
                            }
                            (file.text(n).to_string(), !call)
                        }
                        _ => return,
                    };
                    if matches!(text.to_lowercase().as_str(), "self" | "static" | "parent") {
                        return;
                    }
                    for fqn in candidates(&text, &ns, aliases, class) {
                        if !idx.resolve(&fqn, class).is_empty() {
                            add(out, &fqn, class);
                            break;
                        }
                    }
                });
            }
        }
    }
}

/// Fully qualified names `text` may mean, in PHP's lookup order.
fn candidates(text: &str, ns: &str, aliases: &Aliases, class: bool) -> Vec<String> {
    if let Some(abs) = text.strip_prefix('\\') {
        return vec![abs.to_string()];
    }
    if let Some(rest) = text.strip_prefix("namespace\\") {
        return vec![join(ns, rest)];
    }
    let (first, rest) = text.split_once('\\').map_or((text, None), |(a, b)| (a, Some(b)));
    if let Some((fqn, is_class)) = aliases.get(&first.to_lowercase())
        && (rest.is_some() || *is_class == class)
    {
        return vec![rest.map_or(fqn.clone(), |r| join(fqn, r))];
    }
    let mut out = vec![join(ns, text)];
    // Unqualified functions and constants fall back to the global namespace.
    if !class && rest.is_none() && !ns.is_empty() {
        out.push(text.to_string());
    }
    out
}

/// `(alias, fully qualified name, is a class)` of each clause of a `use`
/// declaration: `use A\B;`, `use A\B as C;`, `use function A\f;`, `use A\{B, C as D};`.
fn use_clauses(file: &Parsed, decl: Node) -> Vec<(String, String, bool)> {
    let text = collapse(file.text(decl));
    let after_use = text.trim_start_matches("use").trim_start();
    let decl_kind = |t: &str| !(t.starts_with("function ") || t.starts_with("const "));
    let class_decl = decl_kind(after_use);
    let prefix = decl
        .named_children(&mut decl.walk())
        .find(|c| c.kind() == "namespace_name")
        .map(|p| file.text(p).trim_start_matches('\\').to_string());
    let mut out = Vec::new();
    walk(decl, |n| {
        if n.kind() != "namespace_use_clause" {
            return;
        }
        let ct = collapse(file.text(n));
        let class = class_decl && decl_kind(&ct);
        let Some(target) = n.named_children(&mut n.walk()).find(|c| matches!(c.kind(), "qualified_name" | "name")) else { return };
        let path = file.text(target).trim_start_matches('\\').to_string();
        let fqn = match &prefix {
            Some(p) => join(p, &path),
            None => path,
        };
        let alias = n
            .child_by_field_name("alias")
            .map(|a| file.text(a).to_string())
            .unwrap_or_else(|| fqn.rsplit('\\').next().unwrap_or(&fqn).to_string());
        out.push((alias, fqn, class));
    });
    out
}

/// `require` / `include` (`_once`) of a literal path, `__DIR__ . '/x.php'`
/// or `dirname(__FILE__) . '/x.php'`.
fn includes(idx: &PhpIndex, file: &Parsed, dir: &Path, out: &mut Vec<(PathBuf, Vec<String>)>) {
    walk(file.root(), |n| {
        if !matches!(n.kind(), "include_expression" | "include_once_expression" | "require_expression" | "require_once_expression") {
            return;
        }
        let Some(arg) = n.named_child(0) else { return };
        let arg = if arg.kind() == "parenthesized_expression" { arg.named_child(0).unwrap_or(arg) } else { arg };
        let (base, lit) = match arg.kind() {
            "string" | "encapsed_string" => (None, literal(file, arg)),
            "binary_expression" => {
                let (Some(l), Some(r)) = (arg.child_by_field_name("left"), arg.child_by_field_name("right")) else { return };
                let l = collapse(file.text(l)).replace(' ', "");
                if !matches!(l.as_str(), "__DIR__" | "dirname(__FILE__)") {
                    return;
                }
                (Some(dir.to_path_buf()), literal(file, r))
            }
            _ => return,
        };
        let Some(lit) = lit else { return };
        let found = match base {
            Some(b) => idx.known(&b.join(lit.trim_start_matches('/'))),
            None if Path::new(&lit).is_absolute() => idx.known(Path::new(&lit)),
            // Relative to the including file, then the include_path root (the project).
            None => idx.known(&dir.join(&lit)).or_else(|| idx.known(&idx.root.join(&lit))),
        };
        if let Some(f) = found {
            out.push((f, Vec::new()));
        }
    });
}

/// The text of a string literal without interpolation.
fn literal(file: &Parsed, s: Node) -> Option<String> {
    if !matches!(s.kind(), "string" | "encapsed_string") {
        return None;
    }
    let mut text = String::new();
    for c in s.named_children(&mut s.walk()) {
        match c.kind() {
            "string_content" | "string_value" => text.push_str(file.text(c)),
            _ => return None,
        }
    }
    (!text.is_empty()).then_some(text)
}

/* ---------------------------- composer --------------------------- */

/// `composer.json`: name, type, PHP version, packages, PSR-4 roots, scripts.
pub fn composer_summary(rel: &str, text: &str, out: &mut String) {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return };
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let php = v.pointer("/require/php").and_then(Value::as_str).map(|p| format!(" (php {p})")).unwrap_or_default();
    let ty = if s("type").is_empty() { String::new() } else { format!(" [{}]", s("type")) };
    let _ = writeln!(out, "  {rel}: {}{ty}{php}", s("name"));
    for key in ["require", "require-dev"] {
        if let Some(deps) = v.get(key).and_then(Value::as_object) {
            let list: Vec<String> = deps
                .iter()
                .filter(|(d, _)| *d != "php")
                .map(|(d, ver)| format!("{d}@{}", ver.as_str().unwrap_or("?").trim_start_matches('^')))
                .collect();
            if !list.is_empty() {
                let _ = writeln!(out, "    {key} ({}): {}", list.len(), truncate(list.join(", "), 900));
            }
        }
    }
    for key in ["autoload", "autoload-dev"] {
        let Some(map) = v.get(key).and_then(|a| a.get("psr-4")).and_then(Value::as_object) else { continue };
        let list: Vec<String> = map.iter().map(|(p, d)| format!("{p} -> {}", collapse(&d.to_string()).replace('"', ""))).collect();
        let _ = writeln!(out, "    {key} psr-4: {}", truncate(list.join(", "), 400));
    }
    if let Some(scripts) = v.get("scripts").and_then(Value::as_object) {
        let _ = writeln!(out, "    scripts:");
        for (k, cmd) in scripts {
            let cmd = match cmd {
                Value::String(s) => s.clone(),
                other => collapse(&other.to_string()),
            };
            let _ = writeln!(out, "      {k}: {}", truncate(cmd, 120));
        }
    }
}
