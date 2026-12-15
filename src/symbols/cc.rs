//! C and C++ symbols: functions, prototypes, structs, unions, enums,
//! typedefs, macros, classes, namespaces, templates and methods, including
//! out-of-class `Foo::bar` definitions (named `Foo::bar`).

use tree_sitter::Node;

use super::{collapse, end_line, hide_secret, line, make, truncate, Symbol};
use crate::lang::Parsed;

/// Top-level items of a translation unit or a namespace body.
pub(super) fn items(file: &Parsed, container: Node, out: &mut Vec<Symbol>) {
    let mut cur = container.walk();
    for node in container.named_children(&mut cur) {
        item(file, node, node, Scope::File, true, out);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    File,
    Class,
}

/// `outer` carries the range (a `template_declaration`), `node` the item.
fn item(file: &Parsed, outer: Node, node: Node, scope: Scope, public: bool, out: &mut Vec<Symbol>) {
    match node.kind() {
        // Header guards and `#if` blocks hold ordinary items.
        // Unparsed macro tricks (`namespace std _GLIBCXX_VISIBILITY(default) {`)
        // leave ERROR nodes that still hold well-formed items.
        "preproc_ifdef" | "preproc_if" | "preproc_else" | "preproc_elif" | "preproc_elifdef" | "ERROR" => {
            let mut cur = node.walk();
            for c in node.named_children(&mut cur) {
                item(file, c, c, scope, public, out);
            }
        }
        "linkage_specification" => {
            let Some(body) = node.child_by_field_name("body") else { return };
            if body.kind() == "declaration_list" {
                items(file, body, out);
            } else {
                item(file, node, body, scope, public, out);
            }
        }
        "template_declaration" => {
            let mut cur = node.walk();
            let inner = node
                .named_children(&mut cur)
                .find(|c| !matches!(c.kind(), "template_parameter_list" | "comment" | "requires_clause"));
            if let Some(inner) = inner {
                item(file, outer, inner, scope, public, out);
            }
        }
        "namespace_definition" => {
            let name = node.child_by_field_name("name").map_or("(anonymous)".to_string(), |n| file.text(n).to_string());
            let body = node.child_by_field_name("body");
            let (doc, full_start) = doc(file, outer);
            let anonymous = node.child_by_field_name("name").is_none();
            let mut sym = make(file, outer, outer, name, "namespace", body, !anonymous, doc, full_start);
            if let Some(body) = body {
                items(file, body, &mut sym.children);
                if anonymous {
                    sym.children.iter_mut().for_each(|c| c.public = false);
                }
            }
            out.push(sym);
        }
        "function_definition" => {
            let Some((name, name_node)) = node.child_by_field_name("declarator").and_then(|d| declarator_name(file, d)) else {
                return;
            };
            let kind = if scope == Scope::Class || name.contains("::") { "method" } else { "fn" };
            let public = public && !is_static(file, node, scope);
            push(file, outer, name, name_node, kind, node.child_by_field_name("body"), public, out);
        }
        "declaration" | "field_declaration" => declaration(file, outer, node, scope, public, out),
        "struct_specifier" | "union_specifier" | "class_specifier" | "enum_specifier" => {
            if let Some(sym) = type_symbol(file, outer, node, public) {
                out.push(sym);
            }
        }
        "type_definition" => {
            let mut cur = node.walk();
            let Some((name, name_node)) = node
                .children_by_field_name("declarator", &mut cur)
                .find_map(|d| declarator_name(file, d))
            else {
                return;
            };
            let ty = node.child_by_field_name("type");
            let body = ty.and_then(|t| t.child_by_field_name("body"));
            let (doc, full_start) = doc(file, outer);
            let mut sym = make(file, outer, outer, name, "typedef", None, public, doc, full_start);
            sym.name_line = line(name_node);
            if let (Some(ty), Some(body)) = (ty, body) {
                // `typedef struct { … } Pair`
                sym.sig = truncate(
                    collapse(&format!(
                        "{} {{ … }} {}",
                        &file.source[outer.start_byte()..body.start_byte()],
                        &file.source[body.end_byte()..node.end_byte()]
                    ))
                    .trim_end_matches(';')
                    .trim_end()
                    .to_string(),
                    super::MAX_SIG,
                );
                members(file, ty, body, &mut sym.children);
            }
            out.push(sym);
        }
        "alias_declaration" => {
            let Some(name) = node.child_by_field_name("name") else { return };
            push(file, outer, file.text(name).to_string(), name, "type", None, public, out);
        }
        "preproc_def" | "preproc_function_def" => {
            let Some(name) = node.child_by_field_name("name") else { return };
            let text = file.text(name);
            // `#define FOO_H` of a header guard
            let guard = node.child_by_field_name("value").is_none()
                && node.parent().is_some_and(|p| {
                    p.kind() == "preproc_ifdef" && p.child_by_field_name("name").is_some_and(|n| file.text(n) == text)
                });
            if guard {
                return;
            }
            let (doc, full_start) = doc(file, node);
            let mut sym = make(file, node, node, text.to_string(), "macro", None, public, doc, full_start);
            sym.sig = hide_secret(text, truncate(sym.sig, 100));
            // The node ends after the newline.
            sym.end_line = line(name).max(end_line(node).saturating_sub(1));
            sym.full_end = node.end_byte() - usize::from(file.source[..node.end_byte()].ends_with('\n'));
            out.push(sym);
        }
        _ => {}
    }
}

/// `int f(int);`, `int x = 1;`, `struct S { … } s;`, class members.
fn declaration(file: &Parsed, outer: Node, node: Node, scope: Scope, public: bool, out: &mut Vec<Symbol>) {
    // A type defined in the declaration: `struct Inner { … };`
    if let Some(ty) = node.child_by_field_name("type")
        && ty.child_by_field_name("body").is_some()
        && let Some(sym) = type_symbol(file, outer, ty, public)
    {
        let alone = node.child_by_field_name("declarator").is_none();
        out.push(sym);
        if alone {
            if let Some(last) = out.last_mut() {
                last.full_end = node.end_byte();
                last.end_line = end_line(node);
            }
            return;
        }
    }
    let mut cur = node.walk();
    let mut decls: Vec<Node> = node.children_by_field_name("declarator", &mut cur).collect();
    // Macro-laden code (`CONSTEXPR f() NOEXCEPT : a(), b() {}`) misparses
    // into several declarators: the first is the real one.
    if node.has_error() {
        decls.truncate(1);
    }
    let mut seen = Vec::new();
    for d in decls {
        let Some((name, name_node)) = declarator_name(file, d) else { continue };
        // Macro-laden code can parse as one name declared several times.
        if seen.contains(&name) {
            continue;
        }
        seen.push(name.clone());
        if is_function(d) {
            let kind = if scope == Scope::Class || name.contains("::") { "method" } else { "fn" };
            let public = public && !is_static(file, node, scope);
            push(file, outer, name, name_node, kind, None, public, out);
        } else {
            let kind = if scope == Scope::Class { "field" } else { "var" };
            let public = public && !is_static(file, node, scope);
            let (doc, full_start) = doc(file, outer);
            let mut sym = make(file, outer, outer, name.clone(), kind, None, public, doc, full_start);
            sym.name_line = line(name_node);
            let mut sig = collapse(file.text(node)).trim_end_matches(';').to_string();
            if sig.len() > 60
                && let Some(v) = d.child_by_field_name("value")
            {
                sig = collapse(&file.source[node.start_byte()..v.start_byte()]) + " …";
            }
            sym.sig = hide_secret(&name, truncate(sig, super::MAX_SIG));
            out.push(sym);
        }
    }
}

/// A struct, union, class or enum with a body; `None` for `struct S;`.
fn type_symbol(file: &Parsed, outer: Node, node: Node, public: bool) -> Option<Symbol> {
    let body = node.child_by_field_name("body")?;
    let kind = match node.kind() {
        "struct_specifier" => "struct",
        "union_specifier" => "union",
        "class_specifier" => "class",
        _ => "enum",
    };
    // `template <> struct hash<Foo>`: named `hash`
    let name_node = node.child_by_field_name("name").map(|n| n.child_by_field_name("name").unwrap_or(n));
    let name = name_node.map_or("(anonymous)".to_string(), |n| collapse(file.text(n)));
    let (doc, full_start) = doc(file, outer);
    let mut sym = make(file, outer, outer, name, kind, Some(body), public, doc, full_start);
    if let Some(n) = name_node {
        sym.name_line = line(n);
    }
    // Take the `;` after `struct S { … }` along.
    if let Some(semi) = outer.next_sibling().filter(|s| s.kind() == ";") {
        sym.full_end = semi.end_byte();
        sym.end_line = end_line(semi);
    }
    members(file, node, body, &mut sym.children);
    Some(sym)
}

/// Fields, methods and nested types of a struct, union, class or enum body.
fn members(file: &Parsed, ty: Node, body: Node, out: &mut Vec<Symbol>) {
    let is_struct = ty.kind() != "class_specifier";
    if ty.kind() == "enum_specifier" {
        let mut cur = body.walk();
        for e in body.named_children(&mut cur).filter(|e| e.kind() == "enumerator") {
            let Some(name) = e.child_by_field_name("name") else { continue };
            push(file, e, file.text(name).to_string(), name, "field", None, true, out);
        }
        return;
    }
    let mut public = is_struct;
    let mut cur = body.walk();
    for m in body.named_children(&mut cur) {
        if m.kind() == "access_specifier" {
            public = file.text(m).trim() == "public";
            continue;
        }
        item(file, m, m, Scope::Class, public, out);
    }
}

#[allow(clippy::too_many_arguments)]
fn push(file: &Parsed, outer: Node, name: String, name_node: Node, kind: &'static str, body: Option<Node>, public: bool, out: &mut Vec<Symbol>) {
    let (doc, full_start) = doc(file, outer);
    let mut sym = make(file, outer, outer, name, kind, body, public, doc, full_start);
    sym.name_line = line(name_node);
    sym.sig = sym.sig.trim_end_matches(';').trim_end().to_string();
    out.push(sym);
}

/// The declared name: `f` in `int *f(int)`, `Foo::bar`, `~Foo`, `operator==`.
pub(crate) fn declarator_name<'t>(file: &Parsed, mut d: Node<'t>) -> Option<(String, Node<'t>)> {
    loop {
        match d.kind() {
            "identifier" | "field_identifier" | "type_identifier" | "qualified_identifier" | "destructor_name"
            | "operator_name" | "primitive_type" | "operator_cast" => return Some((collapse(file.text(d)), d)),
            "template_function" | "template_method" => {
                let name = d.child_by_field_name("name")?;
                return Some((collapse(file.text(name)), name));
            }
            _ => {
                let mut cur = d.walk();
                d = d.child_by_field_name("declarator").or_else(|| {
                    d.named_children(&mut cur)
                        .find(|c| !matches!(c.kind(), "type_qualifier" | "ms_pointer_modifier" | "attribute_specifier" | "attribute_declaration"))
                })?;
            }
        }
    }
}

/// A function declarator, not a function pointer (`int (*fp)(int)`).
pub(crate) fn is_function(mut d: Node) -> bool {
    loop {
        match d.kind() {
            "function_declarator" => {
                return d.child_by_field_name("declarator").is_some_and(|i| i.kind() != "parenthesized_declarator");
            }
            "pointer_declarator" | "reference_declarator" | "attributed_declarator" => {
                let mut cur = d.walk();
                let Some(next) = d.child_by_field_name("declarator").or_else(|| d.named_children(&mut cur).last()) else {
                    return false;
                };
                d = next;
            }
            _ => return false,
        }
    }
}

/// File-scope `static`: internal linkage, so not public.
fn is_static(file: &Parsed, node: Node, scope: Scope) -> bool {
    scope == Scope::File
        && node
            .named_children(&mut node.walk())
            .any(|c| c.kind() == "storage_class_specifier" && file.text(c) == "static")
}

/// Comments right above `node` (no blank line between): first line of
/// the doc, and where it starts.
fn doc(file: &Parsed, node: Node) -> (Option<String>, usize) {
    let mut start = node.start_byte();
    let mut row = node.start_position().row;
    let mut doc = None;
    let mut prev = node.prev_sibling();
    while let Some(p) = prev.filter(|p| p.kind() == "comment" && p.end_position().row + 1 == row) {
        // A trailing comment of the previous line belongs to that line.
        if p.prev_sibling().is_some_and(|q| q.end_position().row == p.start_position().row) {
            break;
        }
        // `/* … */` counts too: first_doc_line knows `/**`.
        let text = file.text(p);
        let text = match text.strip_prefix("/*") {
            Some(rest) if !rest.starts_with('*') => format!("/**{rest}"),
            _ if text.starts_with("//") && !text.starts_with("///") => format!("/{text}"),
            _ => text.to_string(),
        };
        doc = super::first_doc_line(&text).or(doc);
        start = p.start_byte();
        row = p.start_position().row;
        prev = p.prev_sibling();
    }
    (doc, start)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::lang::{Lang, Parsed};
    use crate::symbols::{extract, Symbol};

    fn outline(lang: Lang, src: &str) -> Vec<String> {
        fn go(syms: &[Symbol], depth: usize, out: &mut Vec<String>) {
            for s in syms {
                out.push(format!("{}{} {} {}{}", "  ".repeat(depth), s.start_line, s.kind, s.name, if s.public { "" } else { " (private)" }));
                go(&s.children, depth + 1, out);
            }
        }
        let file = Parsed::from_source(Path::new("x"), lang, src.to_string()).unwrap();
        let mut out = Vec::new();
        go(&extract(&file), 0, &mut out);
        out
    }

    #[test]
    fn c_items() {
        let src = "#ifndef X_H\n#define X_H\n#define MAX(a, b) ((a) > (b) ? (a) : (b))\n\
                   struct node { int v; struct node *next; };\ntypedef struct { int a; } Pair;\n\
                   typedef int (*cb)(int);\nunion u { int i; float f; };\nenum color { RED, GREEN };\n\
                   static int hidden(void) { return 0; }\nint *make(int n);\nint counter = 0;\n\
                   extern \"C\" { int api(int); }\n#endif\n";
        let got = outline(Lang::Cpp, src);
        assert_eq!(
            got,
            [
                "3 macro MAX", "4 struct node", "  4 field v", "  4 field next", "5 typedef Pair", "  5 field a", "6 typedef cb", "7 union u",
                "  7 field i", "  7 field f", "8 enum color", "  8 field RED", "  8 field GREEN", "9 fn hidden (private)", "10 fn make",
                "11 var counter", "12 fn api",
            ]
        );
    }

    #[test]
    fn cpp_items() {
        let src = "namespace geo {\n/// Doc.\nclass Shape : public Base {\n    int secret;\npublic:\n    Shape(int x);\n    virtual double area() const = 0;\n    \
                   int get() const { return 1; }\n    struct Inner { int a; };\n};\n\
                   template <typename T>\nT sq(T x) { return x * x; }\n\
                   double Shape::area() const { return 0; }\nusing Vec = int;\n}\nnamespace { int priv; }\n";
        let got = outline(Lang::Cpp, src);
        assert_eq!(
            got,
            [
                "1 namespace geo", "  3 class Shape", "    4 field secret (private)", "    6 method Shape", "    7 method area", "    8 method get",
                "    9 struct Inner", "      9 field a", "  11 fn sq", "  13 method Shape::area", "  14 type Vec", "16 namespace (anonymous) (private)",
                "  16 var priv (private)",
            ]
        );
        let file = Parsed::from_source(Path::new("x"), Lang::Cpp, src.to_string()).unwrap();
        let syms = extract(&file);
        assert_eq!(syms[0].children[0].doc.as_deref(), Some("Doc."));
        assert!(file.source[syms[0].children[0].full_start..].starts_with("/// Doc."), "doc comment belongs to the class");
        assert_eq!(syms[0].children[1].sig, "template <typename T> T sq(T x)");
    }
}
