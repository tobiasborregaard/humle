//! PHP shapes: function, method and constructor arity (promoted constructor
//! parameters included), and the calls that no longer fit.

use tree_sitter::Node;

use super::{Args, Func, Shapes, ancestor, field_text, named};
use crate::lang::Parsed;

const TYPES: &[&str] = &["class_declaration", "interface_declaration", "trait_declaration", "enum_declaration"];

impl Shapes {
    pub(super) fn php(&mut self, file: &Parsed, n: Node) {
        let method = match n.kind() {
            "function_definition" => false,
            "method_declaration" => true,
            _ => return,
        };
        let (Some(name), Some(ps)) = (n.child_by_field_name("name"), n.child_by_field_name("parameters")) else { return };
        let owner = if method { ancestor(n, TYPES).map(|t| field_text(file, t, "name")) } else { None };
        let mut name = file.text(name).to_string();
        if method && name.eq_ignore_ascii_case("__construct") {
            name = "constructor".into();
        }
        let (mut params, mut required, mut variadic) = (Vec::new(), 0, false);
        for p in named(ps) {
            match p.kind() {
                "variadic_parameter" => variadic = true,
                "simple_parameter" | "property_promotion_parameter" => {
                    if p.child_by_field_name("default_value").is_none() {
                        required += 1;
                    }
                    params.push(field_text(file, p, "name").trim_start_matches('$').to_string());
                }
                _ => {}
            }
        }
        self.funcs.push(Func { name, owner, params, required, variadic, receiver: method });
    }
}

/// The arguments of `n` if it is a call of `f`: `f(..)`, `\ns\f(..)`,
/// `$x->m(..)`, `$x?->m(..)`, `Cls::m(..)`, `new Cls(..)`. Names are case-insensitive.
pub(super) fn call_args(file: &Parsed, n: Node, f: &Func) -> Option<Args> {
    let ctor = f.name == "constructor" && f.owner.is_some();
    let last = |t: &str| t.rsplit('\\').next().unwrap_or(t).to_lowercase();
    let ok = match n.kind() {
        "function_call_expression" => f.owner.is_none() && last(&field_text(file, n, "function")) == f.name.to_lowercase(),
        "member_call_expression" | "nullsafe_member_call_expression" | "scoped_call_expression" => {
            !ctor && f.owner.is_some() && field_text(file, n, "name").eq_ignore_ascii_case(&f.name)
        }
        "object_creation_expression" => {
            let owner = f.owner.as_deref().unwrap_or("").to_lowercase();
            ctor && named(n).find(|c| matches!(c.kind(), "name" | "qualified_name")).is_some_and(|c| last(file.text(c)) == owner)
        }
        _ => false,
    };
    if !ok {
        return None;
    }
    let args = n.child_by_field_name("arguments").or_else(|| named(n).find(|c| c.kind() == "arguments"))?;
    let mut a = Args { count: 0, keywords: Vec::new(), unknown: false };
    for c in named(args).filter(|c| c.kind() == "argument") {
        if named(c).any(|x| x.kind() == "variadic_unpacking") {
            a.unknown = true;
        }
        if let Some(name) = c.child_by_field_name("name") {
            a.keywords.push(file.text(name).to_string());
        }
        a.count += 1;
    }
    Some(a)
}
