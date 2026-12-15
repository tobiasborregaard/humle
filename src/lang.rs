use std::path::{Path, PathBuf};

use tree_sitter::{Node, Parser, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Rust,
    /// `.ts`: `<T>x` casts are only valid without JSX.
    Ts,
    /// `.tsx` and all JavaScript flavours.
    Tsx,
    Python,
    C,
    Cpp,
    CSharp,
    Java,
    Go,
    Php,
    /// `.rb`, `.rake`, `.gemspec`, `Gemfile`, `Rakefile`.
    Ruby,
    Zig,
}

impl Lang {
    pub fn from_path(path: &Path) -> Option<Lang> {
        let Some(ext) = path.extension() else { return crate::ruby::by_file_name(path) };
        Some(match ext.to_str()? {
            "rs" => Lang::Rust,
            "ts" | "mts" | "cts" => Lang::Ts,
            "tsx" | "js" | "jsx" | "mjs" | "cjs" => Lang::Tsx,
            "py" | "pyi" => Lang::Python,
            "c" => Lang::C,
            "h" => return Some(header_lang(path)),
            "cc" | "cpp" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "h++" | "ipp" | "tpp" | "inl" => Lang::Cpp,
            "cs" => Lang::CSharp,
            "java" => Lang::Java,
            "go" => Lang::Go,
            "php" => Lang::Php,
            "rb" | "rake" | "gemspec" => Lang::Ruby,
            "zig" | "zon" => Lang::Zig,
            _ => return None,
        })
    }

    fn language(self) -> tree_sitter::Language {
        match self {
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Ts => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::C => tree_sitter_c::LANGUAGE.into(),
            Lang::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Lang::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Lang::Java => tree_sitter_java::LANGUAGE.into(),
            Lang::Go => tree_sitter_go::LANGUAGE.into(),
            Lang::Php => tree_sitter_php::LANGUAGE_PHP.into(),
            Lang::Ruby => tree_sitter_ruby::LANGUAGE.into(),
            Lang::Zig => tree_sitter_zig::LANGUAGE.into(),
        }
    }

    pub fn parse(self, source: &str) -> Option<Tree> {
        let mut parser = Parser::new();
        parser.set_language(&self.language()).ok()?;
        parser.parse(source, None)
    }
}


/// `.h` is C unless a same-named C++ source sits next to it or the header
/// itself uses C++ (classes, namespaces, templates, `std::`).
fn header_lang(path: &Path) -> Lang {
    let sibling = |ext: &str| path.with_extension(ext).is_file();
    if ["cpp", "cc", "cxx"].iter().any(|e| sibling(e)) {
        return Lang::Cpp;
    }
    if sibling("c") {
        return Lang::C;
    }
    let Ok(text) = std::fs::read(path) else { return Lang::C };
    let text = String::from_utf8_lossy(&text[..text.len().min(64 * 1024)]);
    let cpp = text.lines().map(str::trim_start).any(|l| {
        ["class ", "namespace ", "template<", "template <", "public:", "private:", "protected:", "using "]
            .iter()
            .any(|k| l.starts_with(k))
            || l.contains("std::")
    });
    if cpp { Lang::Cpp } else { Lang::C }
}

/// A source file read and parsed.
pub struct Parsed {
    pub path: PathBuf,
    pub lang: Lang,
    pub source: String,
    pub tree: Tree,
}

impl Parsed {
    pub fn load(path: &Path) -> Option<Parsed> {
        let lang = Lang::from_path(path)?;
        let source = std::fs::read_to_string(path).ok()?;
        Self::from_source(path, lang, source)
    }

    pub fn from_source(path: &Path, lang: Lang, source: String) -> Option<Parsed> {
        let tree = lang.parse(&source)?;
        Some(Parsed {
            path: path.to_path_buf(),
            lang,
            source,
            tree,
        })
    }

    pub fn root(&self) -> Node<'_> {
        self.tree.root_node()
    }

    pub fn text(&self, node: Node) -> &str {
        &self.source[node.byte_range()]
    }

    pub fn line_count(&self) -> usize {
        self.source.lines().count()
    }
}

/// Depth-first pre-order walk over every node.
pub fn walk<'t>(root: Node<'t>, mut f: impl FnMut(Node<'t>)) {
    let mut cursor = root.walk();
    loop {
        f(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;

    #[test]
    fn h_is_c_unless_cpp_shows() {
        let dir = std::env::temp_dir().join(format!("humle-lang-h-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let w = |n: &str, s: &str| std::fs::write(dir.join(n), s).unwrap();
        w("a.h", "int f(void);\n");
        w("b.h", "#pragma once\nnamespace x { int f(); }\n");
        w("c.h", "int g(void);\n");
        w("c.cpp", "int g() { return 0; }\n");
        let lang = |n: &str| Lang::from_path(&dir.join(n));
        assert_eq!((lang("a.h"), lang("b.h"), lang("c.h")), (Some(Lang::C), Some(Lang::Cpp), Some(Lang::Cpp)));
        assert_eq!((lang("x.c"), lang("x.hpp"), lang("x.cc")), (Some(Lang::C), Some(Lang::Cpp), Some(Lang::Cpp)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
