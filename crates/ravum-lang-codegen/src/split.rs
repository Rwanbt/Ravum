//! One Rust file per Ravum module, for the compiler only.
//!
//! `rustc` needs more than linear time on one very large file. The files are
//! cut out of the single generated text, never emitted separately: each `mod`
//! body is moved unchanged behind a `#[path]` declaration, so both forms are
//! the same program.

/// Directory of the module files, next to the crate root: `rustc` resolves
/// `#[path]` inside the inline `mod rvm_root` from there.
pub const MODULE_DIR: &str = "rvm_root";

/// Byte offsets of one emitted module in the single text.
#[derive(Debug, Clone)]
pub(crate) struct ModuleSpan {
    pub name: String,
    /// Start of the `pub mod` line.
    pub open: usize,
    /// Start and end of the body, between the lines of its braces.
    pub body: usize,
    pub close: usize,
    /// After the line of the closing brace.
    pub end: usize,
}

/// Generated Rust: the self-contained text and where its modules are.
#[derive(Debug, Clone)]
pub struct GeneratedRust {
    /// Complete program in one file (prelude included), the audited form.
    pub text: String,
    /// Every module below the root, in the order they open.
    pub(crate) modules: Vec<ModuleSpan>,
}

/// The same program as [`GeneratedRust::text`], one file per module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitRust {
    pub root: String,
    /// `(file name, text)`, to be written under [`MODULE_DIR`].
    pub modules: Vec<(String, String)>,
}

impl GeneratedRust {
    pub fn split(&self) -> SplitRust {
        let mut modules = Vec::with_capacity(self.modules.len());
        let mut next = 0;
        let root = self.cut(0, self.text.len(), &mut next, &mut modules);
        SplitRust { root, modules }
    }

    /// Text of `start..end` with its modules replaced by declarations.
    fn cut(
        &self,
        start: usize,
        end: usize,
        next: &mut usize,
        files: &mut Vec<(String, String)>,
    ) -> String {
        let mut out = String::new();
        let mut position = start;
        while let Some(module) = self.modules.get(*next).filter(|m| m.open < end) {
            // A number, not the module name: names that differ only by case
            // would be one file on Windows and macOS.
            let file = format!("m{next}.rs");
            *next += 1;
            out.push_str(&self.text[position..module.open]);
            // An explicit path also leaves a planted `<name>/mod.rs` unread.
            out.push_str(&format!("#[path = \"{file}\"]\npub mod {};\n", module.name));
            let body = self.cut(module.body, module.close, next, files);
            files.push((file, body));
            position = module.end;
        }
        out.push_str(&self.text[position..end]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, name: &str) -> ModuleSpan {
        let open = text.find(&format!("pub mod {name} {{")).expect("open");
        let body = open + text[open..].find('\n').expect("line") + 1;
        let close = body + text[body..].find(&format!("}} // {name}")).expect("close");
        let end = close + text[close..].find('\n').expect("line") + 1;
        ModuleSpan {
            name: name.to_string(),
            open,
            body,
            close,
            end,
        }
    }

    #[test]
    fn nested_modules_move_to_their_own_files_unchanged() {
        let text = "pub mod rvm_root {\npub mod a {\nfn f() {}\npub mod b {\nfn g() {}\n} // b\n\
                    fn h() {}\n} // a\nfn i() {}\npub mod c {\n} // c\n}\n"
            .to_string();
        let modules = ["a", "b", "c"].map(|name| span(&text, name)).to_vec();
        let split = GeneratedRust { text, modules }.split();
        assert_eq!(
            split.root,
            "pub mod rvm_root {\n#[path = \"m0.rs\"]\npub mod a;\nfn i() {}\n\
             #[path = \"m2.rs\"]\npub mod c;\n}\n"
        );
        let files: Vec<_> = split
            .modules
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
            .collect();
        assert_eq!(
            files,
            [
                ("m1.rs", "fn g() {}\n"),
                (
                    "m0.rs",
                    "fn f() {}\n#[path = \"m1.rs\"]\npub mod b;\nfn h() {}\n"
                ),
                ("m2.rs", ""),
            ]
        );
    }

    #[test]
    fn a_program_without_modules_is_one_unchanged_file() {
        let text = "pub mod rvm_root {\n}\n".to_string();
        let split = GeneratedRust {
            text: text.clone(),
            modules: Vec::new(),
        }
        .split();
        assert_eq!((split.root, split.modules), (text, Vec::new()));
    }
}
