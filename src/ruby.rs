//! Ruby: symbols (modules, classes, `class << self`, methods, attributes,
//! constants, `Struct.new`), `end` / `start` edits of `end`-closed bodies,
//! `require` / `require_relative` dependencies, method arity for impact
//! hints and the Gemfile / gemspec summary for `overview`.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use tree_sitter::Node;

use crate::lang::{Lang, Parsed, walk};
use crate::symbols::{Symbol, collapse, hide_secret, truncate};

const MAX_SIG: usize = 160;

/// `Gemfile`, `Rakefile` and friends have no extension.
pub fn by_file_name(path: &Path) -> Option<Lang> {
    matches!(path.file_name()?.to_str()?, "Gemfile" | "Rakefile" | "Guardfile" | "Capfile").then_some(Lang::Ruby)
}

/* ---------------------------- symbols ---------------------------- */

pub fn items(file: &Parsed, container: Node, out: &mut Vec<Symbol>) {
    members(file, container, 0, out);
}

/// Definitions directly in `container` (the program or a body). `depth` 0
/// is the file level. A bare `private` / `protected` hides what follows.
fn members(file: &Parsed, container: Node, depth: usize, out: &mut Vec<Symbol>) {
    let mut public = true;
    for node in container.named_children(&mut container.walk()) {
        match node.kind() {
            "identifier" => match file.text(node) {
                "private" | "protected" => public = false,
                "public" | "module_function" => public = true,
                _ => {}
            },
            "call" => call(file, node, depth, public, out),
            _ => out.extend(definition(file, node, node, depth, public)),
        }
    }
}

/// A module, class, method or constant; `outer` is `node` itself or the
/// `private def …` call around it.
fn definition(file: &Parsed, outer: Node, node: Node, depth: usize, public: bool) -> Option<Symbol> {
    let text_of = |f: &str| node.child_by_field_name(f).map(|n| file.text(n).to_string());
    let end_of = |f: &str| node.child_by_field_name(f).map(|n| n.end_byte());
    let mut sym = match node.kind() {
        "module" | "class" => {
            let kind = if node.kind() == "module" { "module" } else { "class" };
            let head = end_of("superclass").or(end_of("name"))?;
            let mut sym = symbol(file, outer, node, text_of("name")?, kind, head, true);
            // `class Point < Struct.new(:x, :y)`
            if let Some(sup) = node.child_by_field_name("superclass").and_then(|s| s.named_child(0)) {
                struct_fields(file, sup, &mut sym.children);
            }
            if let Some(body) = node.child_by_field_name("body") {
                members(file, body, depth + 1, &mut sym.children);
            }
            sym
        }
        "singleton_class" => {
            let mut sym = symbol(file, outer, node, "self".into(), "class", end_of("value")?, true);
            sym.sig = format!("class << {}", text_of("value")?);
            if let Some(body) = node.child_by_field_name("body") {
                members(file, body, depth + 1, &mut sym.children);
            }
            sym
        }
        "method" | "singleton_method" => {
            let endless = node.children(&mut node.walk()).any(|c| c.kind() == "=");
            let head = if endless { node.end_byte() } else { end_of("parameters").or(end_of("name"))? };
            let kind = if depth == 0 && node.kind() == "method" { "fn" } else { "method" };
            symbol(file, outer, node, text_of("name")?, kind, head, public)
        }
        "assignment" => {
            let left = node.child_by_field_name("left").filter(|l| matches!(l.kind(), "constant" | "scope_resolution"))?;
            let name = file.text(left).to_string();
            let right = node.child_by_field_name("right");
            // `Point = Struct.new(:x, :y) do … end`, `Base = Class.new(X) do … end`
            let built = right.filter(|r| r.kind() == "call").and_then(|r| {
                let kind = match (r.child_by_field_name("receiver").map(|x| file.text(x)), r.child_by_field_name("method").map(|m| file.text(m))) {
                    (Some("Struct"), Some("new")) | (Some("Data"), Some("define")) => "struct",
                    (Some("Class"), Some("new")) => "class",
                    (Some("Module"), Some("new")) => "module",
                    _ => return None,
                };
                Some((r, kind))
            });
            if let Some((r, kind)) = built {
                let head = r.child_by_field_name("arguments").map_or(r.child_by_field_name("method")?.end_byte(), |a| a.end_byte());
                let mut sym = symbol(file, outer, node, name, kind, head, true);
                struct_fields(file, r, &mut sym.children);
                if let Some(body) = r.child_by_field_name("block").and_then(|b| b.child_by_field_name("body")) {
                    members(file, body, depth + 1, &mut sym.children);
                }
                sym
            } else {
                let mut sym = symbol(file, outer, node, name, "const", node.end_byte(), true);
                sym.sig = hide_secret(&sym.name, std::mem::take(&mut sym.sig));
                if sym.sig.len() > 80
                    && let Some(i) = sym.sig.find(" = ")
                {
                    sym.sig = format!("{} = …", &sym.sig[..i]);
                }
                sym
            }
        }
        _ => return None,
    };
    if outer != node {
        sym.sig = collapse(&file.source[outer.start_byte()..node.start_byte()]) + " " + &sym.sig;
    }
    Some(sym)
}

/// `attr_accessor :a, :b`, `private def x`, `define_method(:x)`.
fn call(file: &Parsed, node: Node, depth: usize, public: bool, out: &mut Vec<Symbol>) {
    if node.child_by_field_name("receiver").is_some() {
        return;
    }
    let Some(method) = node.child_by_field_name("method").map(|m| file.text(m)) else { return };
    let args: Vec<Node> = node.child_by_field_name("arguments").map(|a| a.named_children(&mut a.walk()).collect()).unwrap_or_default();
    match method {
        "attr_accessor" | "attr_reader" | "attr_writer" => {
            for a in args {
                if let Some(name) = symbol_name(file, a) {
                    let mut sym = symbol(file, node, node, name, "field", node.end_byte(), public);
                    sym.sig = truncate(collapse(file.text(node)), MAX_SIG);
                    out.push(sym);
                }
            }
        }
        "private" | "protected" | "public" | "module_function" | "private_class_method" | "public_class_method" => {
            if let Some(def) = args.first() {
                out.extend(definition(file, node, *def, depth, matches!(method, "public" | "module_function" | "public_class_method")));
            }
        }
        "define_method" => {
            if let Some(name) = args.first().and_then(|a| symbol_name(file, *a)) {
                out.push(symbol(file, node, node, name, "method", node.child_by_field_name("arguments").map_or(node.end_byte(), |a| a.end_byte()), public));
            }
        }
        _ => {}
    }
}

/// `:name` / `"name"` -> `name`.
fn symbol_name(file: &Parsed, n: Node) -> Option<String> {
    match n.kind() {
        "simple_symbol" => Some(file.text(n).trim_start_matches(':').to_string()),
        "string" => Some(file.text(n).trim_matches(['"', '\'']).to_string()),
        _ => None,
    }
}

/// The member symbols of `Struct.new(:x, :y)` / `Data.define(:x)` as fields.
fn struct_fields(file: &Parsed, call: Node, out: &mut Vec<Symbol>) {
    if call.kind() != "call" || !matches!(call.child_by_field_name("method").map(|m| file.text(m)), Some("new" | "define")) {
        return;
    }
    let Some(args) = call.child_by_field_name("arguments") else { return };
    for a in args.named_children(&mut args.walk()) {
        if a.kind() == "simple_symbol"
            && let Some(name) = symbol_name(file, a)
        {
            let mut sym = symbol(file, a, a, name, "field", a.end_byte(), true);
            sym.sig = file.text(a).to_string();
            out.push(sym);
        }
    }
}

fn symbol(file: &Parsed, outer: Node, node: Node, name: String, kind: &'static str, head_end: usize, public: bool) -> Symbol {
    let mut sig = collapse(&file.source[node.start_byte()..head_end.max(node.start_byte())]);
    while let Some(s) = sig.strip_suffix([';', ' ']) {
        sig = s.to_string();
    }
    let (doc, full_start) = doc(file, outer);
    Symbol {
        name,
        kind,
        sig: truncate(sig, MAX_SIG),
        doc,
        public,
        start_line: outer.start_position().row + 1,
        end_line: outer.end_position().row + 1,
        name_line: node.start_position().row + 1,
        full_start,
        full_end: outer.end_byte(),
        children: Vec::new(),
    }
}

/// `#` comments on the lines directly above `node`: the first line of text
/// (YARD tags and magic comments skipped), and where the comments start.
fn doc(file: &Parsed, node: Node) -> (Option<String>, usize) {
    let mut start = node.start_byte();
    let mut row = node.start_position().row;
    let mut texts = Vec::new();
    // The first statement of a body: comments above it sit before the body node.
    let mut prev = node.prev_sibling();
    if prev.is_none() && node.parent().is_some_and(|p| p.kind() == "body_statement") {
        prev = node.parent().and_then(|p| p.prev_sibling());
    }
    while let Some(p) = prev {
        let t = file.text(p);
        let own_line = file.source[..p.start_byte()].rsplit('\n').next().is_some_and(|l| l.trim().is_empty());
        let magic = ["frozen_string_literal:", "encoding:", "rubocop:", "!"].iter().any(|m| t.trim_start_matches('#').trim_start().starts_with(m));
        if p.kind() != "comment" || !own_line || magic || p.end_position().row + 1 < row {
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
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty() && !l.starts_with('@') && !l.starts_with("=begin"))
        .map(|l| truncate(l.to_string(), MAX_SIG));
    (first, start)
}

/* ---------------------------- edits ---------------------------- */

/// Where `end` (before the closing `end`, or before `rescue` / `ensure`)
/// or `start` (after the header line) of the body of `def` inserts, and
/// the indent to use: `(byte offset of a line start, indent)`.
pub fn body_edge(file: &Parsed, def: Node, end: bool, unit: &str) -> anyhow::Result<(usize, String)> {
    let src = &file.source;
    let mut n = def;
    // `Point = Struct.new(…) do … end`, `private def x … end`
    while !n.children(&mut n.walk()).any(|c| c.kind() == "end") {
        n = match n.kind() {
            // The body around a last statement ends where the statement does.
            "body_statement" => n.named_child(n.named_child_count().saturating_sub(1)),
            "assignment" => n.child_by_field_name("right"),
            "call" => n.child_by_field_name("block").or_else(|| n.child_by_field_name("arguments").and_then(|a| a.named_child(0))),
            _ => None,
        }
        .context("body has no closing `end`; use after/before \"marker\" instead")?;
    }
    let kids: Vec<Node> = n.children(&mut n.walk()).collect();
    let end_kw = kids.iter().rev().find(|c| c.kind() == "end").context("no `end`")?;
    let body = n.child_by_field_name("body");
    let header_row = kids
        .iter()
        .filter(|c| !matches!(c.kind(), "comment" | "body_statement" | "end") && Some(**c) != body)
        .map(|c| c.end_position().row)
        .max()
        .unwrap_or(n.start_position().row);
    let line_start = |byte: usize| src[..byte].rfind('\n').map_or(0, |i| i + 1);
    let indent_at = |byte: usize| {
        let ls = line_start(byte);
        src[ls..].chars().take_while(|c| *c == ' ' || *c == '\t').collect::<String>()
    };
    let end_ls = line_start(end_kw.start_byte());
    if header_row >= end_kw.start_position().row || !src[end_ls..end_kw.start_byte()].trim().is_empty() {
        bail!("one-line body; use replace instead");
    }
    // Statements before any `rescue` / `else` / `ensure` clause.
    let mut stmts = Vec::new();
    let mut clause = None;
    if let Some(b) = body {
        for c in b.named_children(&mut b.walk()) {
            if matches!(c.kind(), "rescue" | "else" | "ensure") {
                clause = Some(c);
                break;
            }
            stmts.push(c);
        }
    }
    let default = format!("{}{unit}", indent_at(n.start_byte()));
    if end {
        let ind = stmts.last().map_or(default, |s| indent_at(s.start_byte()));
        let at = clause.map_or(end_ls, |c| line_start(c.start_byte()));
        Ok((at, ind))
    } else {
        let ind = stmts.first().map_or(default, |s| indent_at(s.start_byte()));
        let at = src.match_indices('\n').nth(header_row).map_or(src.len(), |(i, _)| i + 1);
        Ok((at, ind))
    }
}

/* ---------------------------- deps ---------------------------- */

/// `require_relative "x"` from the file's directory; `require "a/b"`,
/// `load` and `autoload` against the `lib/` directories above the file
/// (the load path of a gem), the project root and the file's directory.
pub fn deps(root: &Path, files: &HashSet<PathBuf>, file: &Parsed) -> Vec<(PathBuf, Vec<String>)> {
    let known = |p: &Path| -> Option<PathBuf> {
        if files.contains(p) {
            return Some(p.to_path_buf());
        }
        let c = p.canonicalize().ok()?;
        files.contains(&c).then_some(c)
    };
    let dir = file.path.parent().unwrap_or(Path::new("."));
    let mut out = Vec::new();
    walk(file.root(), |n| {
        if n.kind() != "call" || n.child_by_field_name("receiver").is_some() {
            return;
        }
        let Some(m) = n.child_by_field_name("method").map(|m| file.text(m)) else { return };
        let nth = match m {
            "require" | "require_relative" | "load" => 0,
            "autoload" => 1,
            _ => return,
        };
        let Some(arg) = n.child_by_field_name("arguments").and_then(|a| a.named_child(nth)) else { return };
        // A plain string: no interpolation.
        let Some(content) = arg.named_child(0).filter(|c| arg.kind() == "string" && arg.named_child_count() == 1 && c.kind() == "string_content") else {
            return;
        };
        let spec = file.text(content);
        let with_ext = |p: PathBuf| if p.extension().is_some_and(|e| e == "rb") { p } else { PathBuf::from(format!("{}.rb", p.display())) };
        let found = if m == "require_relative" {
            known(&with_ext(dir.join(spec)))
        } else {
            let mut bases: Vec<PathBuf> = dir.ancestors().take_while(|d| d.starts_with(root)).map(|d| d.join("lib")).collect();
            bases.push(root.to_path_buf());
            bases.push(dir.to_path_buf());
            bases.iter().find_map(|b| known(&with_ext(b.join(spec))))
        };
        if let Some(f) = found {
            out.push((f, vec!["*".to_string()]));
        }
    });
    out
}

/* ---------------------------- impact ---------------------------- */

/// `(name, owner, params, required, variadic, receiver)` of a method
/// definition: positional and keyword parameter names, how many have no
/// default, whether `*rest` / `**opts` / `...` take any more, and whether it
/// is an instance method (called on an object).
pub type Shape = (String, Option<String>, Vec<String>, usize, bool, bool);

pub fn method_shape(file: &Parsed, n: Node) -> Option<Shape> {
    if !matches!(n.kind(), "method" | "singleton_method") {
        return None;
    }
    let name = file.text(n.child_by_field_name("name")?).to_string();
    let mut singleton = n.kind() == "singleton_method";
    let mut owner = None;
    let mut up = n.parent();
    while let Some(p) = up {
        match p.kind() {
            "singleton_class" => singleton = true,
            "class" | "module" => {
                let full = p.child_by_field_name("name").map(|c| file.text(c))?;
                owner = full.rsplit("::").next().map(str::to_string);
                break;
            }
            "method" | "singleton_method" | "block" | "do_block" => return None,
            _ => {}
        }
        up = p.parent();
    }
    let (mut params, mut required, mut variadic) = (Vec::new(), 0, false);
    if let Some(ps) = n.child_by_field_name("parameters") {
        for p in ps.named_children(&mut ps.walk()) {
            let pname = |p: Node| p.child_by_field_name("name").map_or(String::new(), |c| file.text(c).to_string());
            match p.kind() {
                "identifier" | "destructured_parameter" => {
                    params.push(file.text(p).to_string());
                    required += 1;
                }
                "optional_parameter" => params.push(pname(p)),
                "keyword_parameter" => {
                    if p.child_by_field_name("value").is_none() {
                        required += 1;
                    }
                    params.push(pname(p));
                }
                "splat_parameter" | "hash_splat_parameter" | "forward_parameter" => variadic = true,
                _ => {}
            }
        }
    }
    let receiver = owner.is_some() && !singleton && name != "initialize";
    Some((name, owner, params, required, variadic, receiver))
}

/// The argument count, keyword names and whether a splat hides the count,
/// if `n` (a `call`) calls `want`: `Owner.new(…)` for constructors
/// (`initialize`), `x.want(…)` for instance methods, `Owner.want(…)` /
/// `self.want(…)` for singleton methods, `want(…)` for either.
pub fn call_args(file: &Parsed, n: Node, want: &str, ctor: bool, owner: Option<&str>, receiver: bool) -> Option<(usize, Vec<String>, bool)> {
    let method = file.text(n.child_by_field_name("method")?);
    let recv = n.child_by_field_name("receiver").map(|r| file.text(r));
    let last = |r: &str| r.rsplit("::").next().unwrap_or(r).to_string();
    let ok = if ctor {
        method == "new" && recv.is_some_and(|r| last(r) == want)
    } else {
        method == want
            && match recv {
                None | Some("self") => true,
                Some(r) => receiver || owner.is_none_or(|o| last(r) == o),
            }
    };
    if !ok {
        return None;
    }
    let (mut count, mut keywords, mut unknown) = (0, Vec::new(), false);
    if let Some(args) = n.child_by_field_name("arguments") {
        for a in args.named_children(&mut args.walk()) {
            match a.kind() {
                "comment" | "block_argument" => continue,
                "splat_argument" | "hash_splat_argument" | "forward_argument" => unknown = true,
                "pair" => match a.child_by_field_name("key") {
                    Some(k) if k.kind() == "hash_key_symbol" => keywords.push(file.text(k).to_string()),
                    _ => unknown = true,
                },
                _ => {}
            }
            count += 1;
        }
    }
    Some((count, keywords, unknown))
}

/* ---------------------------- overview ---------------------------- */

pub fn is_manifest(name: &str) -> bool {
    name == "Gemfile" || name.ends_with(".gemspec")
}

/// `Gemfile`: Ruby version and gems by group; `*.gemspec`: name, version,
/// required Ruby and dependencies.
pub fn manifest(rel: &str, text: &str, out: &mut String) {
    // First quoted string of a line.
    let quoted = |l: &str| -> Option<String> {
        let i = l.find(['"', '\''])?;
        let q = &l[i..i + 1];
        Some(l[i + 1..].split(q).next()?.to_string())
    };
    // `"x", "~> 1.0", require: false` -> `x ~> 1.0`
    let gem = |l: &str| -> Option<String> {
        let mut parts = l.split(',').map(str::trim).filter(|p| !p.contains(": ") && !p.contains("=>")).filter_map(&quoted);
        let name = parts.next()?;
        let ver: Vec<String> = parts.collect();
        Some(if ver.is_empty() { name } else { format!("{name} {}", ver.join(" ")) })
    };
    let lines = text.lines().map(str::trim).filter(|l| !l.starts_with('#'));
    if rel.ends_with(".gemspec") {
        let (mut head, mut deps, mut dev) = (Vec::new(), Vec::new(), Vec::new());
        for l in lines {
            let attr = l.split_once(" = ").map(|(k, v)| (k.trim().rsplit('.').next().unwrap_or(""), v.trim()));
            let value = |v: &str| quoted(v).unwrap_or_else(|| v.to_string());
            match attr {
                Some(("name", v)) => head.insert(0, value(v)),
                Some(("version", v)) => head.push(value(v)),
                Some(("required_ruby_version", v)) => head.push(format!("ruby {}", value(v))),
                _ if l.contains("add_development_dependency") => dev.extend(gem(l)),
                _ if l.contains("add_dependency") || l.contains("add_runtime_dependency") => deps.extend(gem(l)),
                _ => {}
            }
        }
        let _ = writeln!(out, "  {rel}: {}", head.join(" "));
        for (label, list) in [("deps", deps), ("dev", dev)] {
            if !list.is_empty() {
                let _ = writeln!(out, "    {label} ({}): {}", list.len(), truncate(list.join(", "), 600));
            }
        }
        return;
    }
    let mut head = Vec::new();
    // (group names, gems); the first entry holds the gems outside groups.
    let mut groups: Vec<(String, Vec<String>)> = vec![(String::new(), Vec::new())];
    let mut depth = 0usize;
    for l in lines {
        if let Some(v) = l.strip_prefix("ruby ") {
            head.push(format!("ruby {}", quoted(v).unwrap_or_else(|| v.to_string())));
        } else if l == "gemspec" || l.starts_with("gemspec ") {
            head.push("gemspec".into());
        } else if let Some(g) = l.strip_prefix("group ").and_then(|g| g.strip_suffix(" do")) {
            let names: Vec<&str> = g.split(',').map(|g| g.trim().trim_start_matches(':')).filter(|g| !g.contains(':')).collect();
            groups.push((names.join(", "), Vec::new()));
            depth = 1;
        } else if l.ends_with(" do") || l.contains(" do |") {
            depth += usize::from(depth > 0);
        } else if l == "end" && depth > 0 {
            depth -= 1;
        } else if let Some(g) = l.strip_prefix("gem ").or_else(|| l.strip_prefix("gem(")).and_then(&gem) {
            let at = if depth > 0 { groups.len() - 1 } else { 0 };
            groups[at].1.push(g);
        }
    }
    let total: usize = groups.iter().map(|g| g.1.len()).sum();
    let extra = if head.is_empty() { String::new() } else { format!(", {}", head.join(", ")) };
    let _ = writeln!(out, "  {rel}: {total} gems{extra}");
    for (name, gems) in groups.iter().filter(|g| !g.1.is_empty()) {
        let label = if name.is_empty() { "default" } else { name };
        let _ = writeln!(out, "    [{label}] {}", truncate(gems.join(", "), 600));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Parsed {
        Parsed::from_source(Path::new("t.rb"), Lang::Ruby, src.to_string()).unwrap()
    }

    #[test]
    fn file_names() {
        assert_eq!(Lang::from_path(Path::new("a/Gemfile")), Some(Lang::Ruby));
        assert_eq!(Lang::from_path(Path::new("x.rake")), Some(Lang::Ruby));
        assert_eq!(Lang::from_path(Path::new("Makefile")), None);
    }

    #[test]
    fn shapes_and_calls() {
        let f = parse("class A\n  def initialize(a, b = 1, *r, k:, j: 2, &blk); end\n  def self.s(x) = x\n  class << self\n    def t(**o); end\n  end\nend\nA.new(1, k: 2)\nA.s(*xs)\n");
        let mut shapes = Vec::new();
        walk(f.root(), |n| shapes.extend(method_shape(&f, n)));
        let init: Shape = ("initialize".into(), Some("A".into()), vec!["a".into(), "b".into(), "k".into(), "j".into()], 2, true, false);
        assert_eq!(shapes[0], init);
        assert_eq!((shapes[1].0.as_str(), shapes[1].3, shapes[1].5), ("s", 1, false));
        assert_eq!((shapes[2].0.as_str(), shapes[2].4, shapes[2].5), ("t", true, false));
        let mut calls = Vec::new();
        walk(f.root(), |n| {
            if n.kind() == "call" {
                calls.extend(call_args(&f, n, "A", true, Some("A"), false));
                calls.extend(call_args(&f, n, "s", false, Some("A"), false));
            }
        });
        assert_eq!(calls, vec![(2, vec!["k".to_string()], false), (1, vec![], true)]);
    }

    #[test]
    fn gemfile_and_gemspec() {
        let mut out = String::new();
        let gemfile = "source \"https://rubygems.org\"\nruby \"3.3.0\"\ngemspec\ngem \"rails\", \"~> 7.1\"\ngem 'pg'\n\ngroup :development, :test do\n  gem \"rubocop\", require: false\nend\n";
        manifest("Gemfile", gemfile, &mut out);
        assert_eq!(out, "  Gemfile: 3 gems, ruby 3.3.0, gemspec\n    [default] rails ~> 7.1, pg\n    [development, test] rubocop\n");
        let mut out = String::new();
        let spec = "Gem::Specification.new do |spec|\n  spec.name = \"x\"\n  spec.version = X::VERSION\n  spec.required_ruby_version = \">= 3.0\"\n  spec.add_dependency \"zeitwerk\", \"~> 2.6\"\n  spec.add_development_dependency \"rspec\"\nend\n";
        manifest("x.gemspec", spec, &mut out);
        assert_eq!(out, "  x.gemspec: x X::VERSION ruby >= 3.0\n    deps (1): zeitwerk ~> 2.6\n    dev (1): rspec\n");
    }
}
