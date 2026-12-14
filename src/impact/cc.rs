//! C / C++ shapes: function arity (definitions and prototypes, methods
//! with their class as owner) and plain struct fields, whose positional
//! `{1, 2}` and designated `{.x = 1}` initializers are checked.

use tree_sitter::Node;

use super::{ancestor, base_name, named, Fields, Func, Shapes};
use crate::lang::Parsed;
use crate::symbols::{declarator_name, is_function};

impl Shapes {
    pub(super) fn cc(&mut self, file: &Parsed, n: Node) {
        match n.kind() {
            "struct_specifier" => {
                let (Some(name), Some(body)) = (n.child_by_field_name("name"), n.child_by_field_name("body")) else { return };
                if let Some(fields) = plain_fields(file, body) {
                    self.fields.push(Fields { name: file.text(name).into(), required: fields.len(), fields });
                }
            }
            // `typedef struct { … } Name;`
            "type_definition" => {
                let Some(body) = n.child_by_field_name("type").filter(|t| t.kind() == "struct_specifier" && t.child_by_field_name("name").is_none()).and_then(|t| t.child_by_field_name("body")) else {
                    return;
                };
                let Some((name, _)) = n.child_by_field_name("declarator").and_then(|d| declarator_name(file, d)) else { return };
                if let Some(fields) = plain_fields(file, body) {
                    self.fields.push(Fields { name, required: fields.len(), fields });
                }
            }
            "function_definition" | "declaration" | "field_declaration" => {
                let Some(d) = n.child_by_field_name("declarator").filter(|d| is_function(*d)) else { return };
                let Some((full, _)) = declarator_name(file, d) else { return };
                let Some(ps) = function_declarator(d).and_then(|f| f.child_by_field_name("parameters")) else { return };
                let (scope, name) = match full.rsplit_once("::") {
                    Some((s, name)) => (Some(base_name(s)), name.to_string()),
                    None => (None, full),
                };
                let class = ancestor(n, &["class_specifier", "struct_specifier"])
                    .and_then(|c| c.child_by_field_name("name"))
                    .map(|c| base_name(file.text(c)));
                let owner = class.or(scope);
                // Constructors and destructors are not called by name.
                if name.starts_with('~') || owner.as_deref() == Some(name.as_str()) {
                    return;
                }
                let is_static = named(n).any(|c| c.kind() == "storage_class_specifier" && file.text(c) == "static");
                let (mut params, mut required, mut variadic) = (Vec::new(), 0, false);
                for p in named(ps) {
                    match p.kind() {
                        "parameter_declaration" | "optional_parameter_declaration" => {
                            let pname = p.child_by_field_name("declarator").and_then(|d| declarator_name(file, d)).map(|x| x.0);
                            let ty = p.child_by_field_name("type").map(|t| file.text(t)).unwrap_or("");
                            if pname.is_none() && ty == "void" {
                                continue; // `f(void)`
                            }
                            if p.kind() == "parameter_declaration" {
                                required += 1;
                            }
                            params.push(pname.unwrap_or_else(|| ty.to_string()));
                        }
                        "variadic_parameter" | "variadic_parameter_declaration" => variadic = true,
                        _ => {}
                    }
                }
                // `f(...)` puts `...` straight in the list.
                variadic |= (0..ps.child_count()).filter_map(|i| ps.child(i)).any(|c| c.kind() == "...");
                let receiver = owner.is_some() && !is_static;
                self.funcs.push(Func { name, owner, params, required, variadic, receiver });
            }
            _ => {}
        }
    }

    /// A prototype and its definition are one function: keep the first.
    /// Real C++ overloads (other arity) stay, and are then skipped as such.
    pub(super) fn dedup_declarations(&mut self) {
        let mut kept: Vec<Func> = Vec::new();
        for f in std::mem::take(&mut self.funcs) {
            let same = |g: &Func| g.key() == f.key() && (g.params.len(), g.required, g.variadic) == (f.params.len(), f.required, f.variadic);
            if !kept.iter().any(same) {
                kept.push(f);
            }
        }
        self.funcs = kept;
    }
}

fn function_declarator(mut d: Node) -> Option<Node> {
    while d.kind() != "function_declarator" {
        let mut cur = d.walk();
        d = d.child_by_field_name("declarator").or_else(|| d.named_children(&mut cur).last())?;
    }
    Some(d)
}

/// Field names of a body with data members only (no methods, so brace
/// initialization is aggregate initialization).
fn plain_fields(file: &Parsed, body: Node) -> Option<Vec<String>> {
    let mut fields = Vec::new();
    for m in named(body) {
        match m.kind() {
            "field_declaration" => {
                let mut cur = m.walk();
                for d in m.children_by_field_name("declarator", &mut cur) {
                    if is_function(d) {
                        return None;
                    }
                    fields.push(declarator_name(file, d)?.0);
                }
            }
            "comment" => {}
            _ => return None,
        }
    }
    (!fields.is_empty()).then_some(fields)
}

/// `n` is an initializer list of struct `new` that no longer fits: a
/// designator that is gone, or positional values whose fields moved.
pub(super) fn initializer_outdated(file: &Parsed, n: Node, old: &Fields, new: &Fields) -> bool {
    if n.kind() != "initializer_list" {
        return false;
    }
    let Some(parent) = n.parent() else { return false };
    let ty = match parent.kind() {
        "init_declarator" => {
            let plain = parent.child_by_field_name("declarator").is_some_and(|d| d.kind() == "identifier");
            match parent.parent().filter(|d| d.kind() == "declaration" && plain).and_then(|d| d.child_by_field_name("type")) {
                Some(t) => t,
                None => return false,
            }
        }
        "compound_literal_expression" => match parent.child_by_field_name("type") {
            Some(t) => t,
            None => return false,
        },
        _ => return false,
    };
    let ty = file.text(ty).trim_start_matches("struct ").trim();
    if base_name(ty) != new.name {
        return false;
    }
    let items: Vec<Node> = named(n).filter(|c| c.kind() != "comment").collect();
    let designated: Vec<String> = items
        .iter()
        .filter(|c| c.kind() == "initializer_pair")
        .filter_map(|c| c.child_by_field_name("designator").or_else(|| c.named_child(0)))
        .filter(|d| d.kind() == "field_designator")
        .map(|d| file.text(d).trim_start_matches('.').trim().to_string())
        .collect();
    if !designated.is_empty() {
        return designated.iter().any(|d| !new.fields.contains(d));
    }
    let count = items.len();
    count > 1 && (count > new.fields.len() || old.fields.get(..count) != new.fields.get(..count))
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;

    #[test]
    fn c_struct_fields_and_arity() {
        let def = "struct P {\n    int x;\n    int y;\n};\nint area(int w, int h);\n";
        let user = "#include \"p.h\"\nvoid f(void) {\n    struct P a = {1, 2};\n    struct P b = {0};\n    struct P c = {.x = 1, .y = 2};\n    struct P d = {.y = 2};\n    area(1, 2);\n}\n";
        let after = "struct P {\n    int x;\n    int z;\n};\nint area(int w, int h, int d);\n";
        let out = run(&[("p.h", def), ("u.c", user)], after).expect("hint");
        // `{0}` still fits, `.y` is gone
        assert!(out.contains("may need updating: 3 initializers of P (fields +z -y)"), "{out}");
        assert!(out.contains("u.c:3") && out.contains("u.c:5") && out.contains("u.c:6") && !out.contains("u.c:4"), "{out}");
        assert!(out.contains("1 call of area ((w, h) -> (w, h, d))") && out.contains("u.c:7"), "{out}");
    }

    #[test]
    fn cpp_methods_by_owner_and_overloads_skipped() {
        let def = "class A {\npublic:\n    A(int x);\n    int get(int i);\n    void put(int v);\n    void put(int v, int w);\n};\n";
        let user = "void f(A &a, A *p) {\n    a.get(1);\n    p->get(2);\n    a.put(1);\n    A b(1);\n}\n";
        let after = "class A {\npublic:\n    A(int x, int y);\n    int get(int i, int j);\n    void put(int v);\n    void put(int v, int w, int u);\n};\n";
        let out = run(&[("a.hpp", def), ("u.cpp", user)], after).expect("hint");
        assert!(out.contains("2 calls of A::get") && out.contains("u.cpp:2") && out.contains("u.cpp:3"), "{out}");
        assert!(!out.contains("put") && !out.contains("u.cpp:5"), "{out}");
    }
}
