//! Zig shapes: fn arity, with the container (`const P = struct {…}`, or the
//! generic `fn List(T) type` returning one) as owner. A first parameter of
//! the container's own type (`self: *Self`) makes it a method: `p.add(q)`
//! passes it as the receiver, `Point.add(p, q)` explicitly.

use tree_sitter::Node;

use super::{ancestor, named, Args, Func, Shapes};
use crate::lang::Parsed;
use crate::zig::CONTAINERS;

impl Shapes {
    pub(super) fn zig(&mut self, file: &Parsed, n: Node) {
        if n.kind() != "function_declaration" {
            return;
        }
        let (Some(name), Some(ps)) = (n.child_by_field_name("name"), named(n).find(|c| c.kind() == "parameters")) else { return };
        let owner = n.parent().filter(|p| CONTAINERS.contains(&p.kind())).and_then(|c| owner_name(file, c));
        let mut params = Vec::new();
        let (mut variadic, mut receiver) = (false, false);
        for (i, p) in named(ps).filter(|p| p.kind() == "parameter").enumerate() {
            let Some(pname) = p.child_by_field_name("name") else {
                variadic |= file.text(p) == "...";
                continue;
            };
            if i == 0 && let Some(o) = &owner {
                let ty = p.child_by_field_name("type").map_or("", |t| file.text(t));
                let ty = ty.trim_start_matches(['*', '?']).trim_start_matches("const ").trim();
                if ty == o || ty == "Self" || ty == "@This()" {
                    receiver = true;
                    continue;
                }
            }
            params.push(file.text(pname).to_string());
        }
        let required = params.len();
        self.funcs.push(Func { name: file.text(name).into(), owner, params, required, variadic, receiver });
    }
}

/// `const Name = struct {…}` -> `Name`; `fn Name(…) type { return struct {…}; }` -> `Name`.
fn owner_name(file: &Parsed, container: Node) -> Option<String> {
    let p = container.parent()?;
    if p.kind() == "variable_declaration" {
        return named(p).find(|c| c.kind() == "identifier").map(|c| file.text(c).to_string());
    }
    let f = ancestor(container, &["function_declaration"])?;
    f.child_by_field_name("name").map(|c| file.text(c).to_string())
}

/// The arguments of `n` (a `call_expression`) if it calls `f`: `f(..)`,
/// `module.f(..)`, `x.method(..)` or `Owner.method(x, ..)`.
pub(super) fn call_args(file: &Parsed, n: Node, f: &Func) -> Option<Args> {
    let callee = n.child_by_field_name("function")?;
    let mut ufcs = false;
    let ok = match callee.kind() {
        "identifier" => file.text(callee) == f.name,
        "field_expression" => {
            let member = callee.child_by_field_name("member").map(|m| file.text(m));
            let object = callee.child_by_field_name("object").map_or("", |o| file.text(o));
            let last = object.rsplit('.').next().unwrap_or(object);
            let on_owner = f.owner.as_deref().is_some_and(|o| o == last || last == "Self" || last == "@This()");
            ufcs = on_owner && f.receiver;
            member == Some(f.name.as_str()) && (f.owner.is_none() || on_owner || f.receiver)
        }
        _ => false,
    };
    if !ok {
        return None;
    }
    let count = named(n).filter(|c| c.id() != callee.id() && c.kind() != "comment").count();
    Some(Args { count: if ufcs { count.saturating_sub(1) } else { count }, keywords: Vec::new(), unknown: false })
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;

    #[test]
    fn zig_fn_and_method_arity() {
        let def = "pub const P = struct {\n    x: i32,\n    pub fn add(self: P, o: P) P { return self; }\n};\npub fn twice(a: i32) i32 { return a * 2; }\n";
        let user = "const a = @import(\"a.zig\");\ntest \"t\" {\n    const p = a.P{ .x = 1 };\n    _ = p.add(p);\n    _ = a.P.add(p, p);\n    _ = a.twice(1);\n}\n";
        let after = "pub const P = struct {\n    x: i32,\n    pub fn add(self: P, o: P, k: i32) P { return self; }\n};\npub fn twice(a: i32, b: i32) i32 { return a * b; }\n";
        let out = run(&[("a.zig", def), ("b.zig", user)], after).expect("hint");
        assert!(out.contains("b.zig:4") && out.contains("b.zig:5") && out.contains("b.zig:6"), "{out}");
    }
}
