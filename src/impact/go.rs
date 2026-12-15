//! Go shapes: func and method arity (methods owned by their receiver type,
//! interface methods by the interface) and struct fields, whose keyed
//! `T{A: 1}` and positional `T{1, 2}` composite literals are checked.

use tree_sitter::Node;

use super::{field_text, named, Fields, Func, Shapes};
use crate::lang::Parsed;

impl Shapes {
    pub(super) fn go(&mut self, file: &Parsed, n: Node) {
        match n.kind() {
            "type_spec" => {
                let Some(list) = n.child_by_field_name("type").filter(|t| t.kind() == "struct_type").and_then(|t| t.named_child(0)) else { return };
                let mut fields = Vec::new();
                for f in named(list).filter(|c| c.kind() == "field_declaration") {
                    let mut cur = f.walk();
                    let names: Vec<String> = f.children_by_field_name("name", &mut cur).map(|c| file.text(c).to_string()).collect();
                    if names.is_empty() {
                        fields.push(type_base(&field_text(file, f, "type")));
                    }
                    fields.extend(names);
                }
                self.fields.push(Fields { name: field_text(file, n, "name"), required: fields.len(), fields });
            }
            "function_declaration" | "method_declaration" | "method_elem" => {
                let (Some(name), Some(ps)) = (n.child_by_field_name("name"), n.child_by_field_name("parameters")) else { return };
                let owner = match n.kind() {
                    "method_declaration" => n
                        .child_by_field_name("receiver")
                        .and_then(|r| named(r).find(|p| p.kind() == "parameter_declaration"))
                        .map(|p| type_base(&field_text(file, p, "type"))),
                    "method_elem" => n.parent().and_then(|i| i.parent()).filter(|s| s.kind() == "type_spec").map(|s| field_text(file, s, "name")),
                    _ => None,
                };
                let (mut params, mut variadic) = (Vec::new(), false);
                for p in named(ps) {
                    match p.kind() {
                        "parameter_declaration" => {
                            let mut cur = p.walk();
                            let names: Vec<String> = p.children_by_field_name("name", &mut cur).map(|c| file.text(c).to_string()).collect();
                            if names.is_empty() {
                                params.push(field_text(file, p, "type"));
                            }
                            params.extend(names);
                        }
                        "variadic_parameter_declaration" => variadic = true,
                        _ => {}
                    }
                }
                let receiver = owner.is_some();
                self.funcs.push(Func { name: file.text(name).into(), owner, required: params.len(), params, variadic, receiver });
            }
            _ => {}
        }
    }
}

/// `*pkg.Name[T]` -> `Name`.
fn type_base(t: &str) -> String {
    let t = t.trim_start_matches('*');
    let t = t.split('[').next().unwrap_or(t);
    t.rsplit('.').next().unwrap_or(t).trim().to_string()
}

/// A composite literal of the struct whose fields changed from `old` to
/// `new`: keyed ones that name a field `new` lacks, positional ones always
/// (they list every field in order).
pub(super) fn literal_outdated(file: &Parsed, n: Node, old: &Fields, new: &Fields) -> bool {
    if n.kind() != "composite_literal" {
        return false;
    }
    let Some(ty) = n.child_by_field_name("type") else { return false };
    let ty = if ty.kind() == "generic_type" { ty.child_by_field_name("type").unwrap_or(ty) } else { ty };
    let name = match ty.kind() {
        "type_identifier" => file.text(ty).to_string(),
        "qualified_type" => field_text(file, ty, "name"),
        _ => return false,
    };
    if name != new.name {
        return false;
    }
    let Some(body) = n.child_by_field_name("body") else { return false };
    let elems: Vec<Node> = named(body).filter(|c| c.kind() != "comment").collect();
    if elems.is_empty() {
        return false;
    }
    if elems.iter().any(|e| e.kind() == "keyed_element") {
        return elems
            .iter()
            .filter(|e| e.kind() == "keyed_element")
            .filter_map(|e| e.named_child(0))
            .any(|k| !new.fields.iter().any(|f| f == file.text(k).trim()));
    }
    old.fields != new.fields
}

#[cfg(test)]
mod tests {
    use crate::impact::tests::run;

    #[test]
    fn go_struct_fields_and_func_params() {
        let models = "package m\n\ntype User struct {\n\tName string\n\tAge  int\n}\n\nfunc Add(a, b int) int { return a + b }\n\nfunc (u *User) Greet(p string) string { return p }\n";
        let main = "package main\n\nfunc main() {\n\t_ = m.User{\"a\", 1}\n\t_ = &m.User{Name: \"a\"}\n\t_ = m.User{Age: 1}\n\t_ = m.User{}\n\tm.Add(1, 2)\n\tu.Greet(\"x\")\n\tm.Add(xs...)\n}\n";
        let after = models.replace("\tAge  int\n", "\tYears int\n").replace("a, b int", "a, b, c int").replace("Greet(p string)", "Greet()");
        let out = run(&[("m/user.go", models), ("main.go", main)], &after).unwrap();
        assert!(out.contains("may need updating: 2 composite literals of User (fields +Years -Age)"), "{out}");
        assert!(out.contains("main.go:4") && out.contains("main.go:6") && !out.contains("main.go:5 ") && !out.contains("main.go:7 "), "{out}");
        assert!(out.contains("2 calls of Add ((a, b) -> (a, b, c))") && out.contains("main.go:8") && out.contains("main.go:10"), "{out}");
        assert!(out.contains("1 call of User::Greet ((p) -> ())") && out.contains("main.go:9"), "{out}");
    }
}
