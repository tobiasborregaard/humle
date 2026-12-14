//! C / C++ `#include "..."`: resolved against the including file's
//! directory, its parents up to the root, and `include/` and `src/` dirs.
//! `<system>` headers are ignored.

use std::path::{Path, PathBuf};

use super::Project;
use crate::lang::{walk, Parsed};

impl Project {
    pub(super) fn cc_deps(&self, file: &Parsed) -> Vec<(PathBuf, Vec<String>)> {
        let mut out = Vec::new();
        walk(file.root(), |node| {
            if node.kind() != "preproc_include" {
                return;
            }
            let Some(path) = node.child_by_field_name("path").filter(|p| p.kind() == "string_literal") else { return };
            let spec = file.text(path).trim_matches('"');
            if let Some(found) = self.resolve_include(&file.path, spec) {
                out.push((found, vec!["*".to_string()]));
            }
        });
        out
    }

    fn resolve_include(&self, from: &Path, spec: &str) -> Option<PathBuf> {
        let mut bases = Vec::new();
        let mut dir = from.parent();
        while let Some(d) = dir {
            bases.push(d.to_path_buf());
            bases.push(d.join("include"));
            if d == self.root || !d.starts_with(&self.root) {
                break;
            }
            dir = d.parent();
        }
        bases.push(self.root.join("src"));
        bases.iter().map(|b| b.join(spec)).filter(|c| c.is_file()).find_map(|c| self.known(&c))
    }
}
