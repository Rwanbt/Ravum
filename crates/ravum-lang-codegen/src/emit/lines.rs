//! Source lines of the panics of generated code.
//!
//! `rustc` already gives every panic its place in the generated Rust. The
//! `// rv: file:line` markers say which Ravum line that place comes from; each
//! run of items of a module ends with a constant that holds them as distances
//! from the constant itself. It is therefore right wherever the module's text
//! is written, in one file with the others or alone, and costs nothing until a
//! panic reads it.

use super::*;

const MARKER: &str = "// rv: ";

impl<'a> Emitter<'a> {
    fn file_line(&self, span: Span) -> Option<(u32, u32)> {
        let file = self.checked.files.get(span.file as usize)?;
        Some((span.file, file.line_of(span.start)))
    }

    /// Record that the text written from here on comes from `span`, as the
    /// marker just written says.
    pub(super) fn set_line(&self, span: Span) {
        self.line.set(self.file_line(span));
    }

    /// The marker to write inside an expression, on a line of its own, before
    /// text that comes from `span`: empty when the line has not changed.
    pub(super) fn line_change(&self, span: Span, indent: usize) -> String {
        let line = self.file_line(span);
        if !self.options.source_comments || line.is_none() || line == self.line.get() {
            return String::new();
        }
        self.line.set(line);
        let (file, line, _) = self.location(span);
        let indent = indent_text(indent);
        format!("\n{indent}{MARKER}{file}:{line}\n{indent}")
    }

    /// Write the line table of the items written since byte `from` of `buf`,
    /// which hold no nested module.
    pub(super) fn emit_line_table(&self, buf: &mut Buf, module: &str, from: usize) {
        let markers = markers(&buf.out[from..]);
        let Some((_, file, _)) = markers.first() else {
            return;
        };
        let mut tables = self.line_tables.borrow_mut();
        let name = format!("__rv_lines_{}", tables.len());
        buf.line(&format!(
            "pub const {name}: crate::RvLines = (std::panic::Location::caller(), {}, \"{}\");",
            string_literal(file),
            distances(&markers)
        ));
        tables.push(format!("{module}::{name}"));
    }

    /// The tables of the whole program, for the panic hook.
    pub(super) fn emit_line_index(&self, buf: &mut Buf) {
        buf.line(&format!(
            "const __RV_LINES: &[crate::RvLines] = &[{}];",
            self.line_tables.borrow().join(", ")
        ));
    }
}

/// `open` + `text` + `close`, with the marker `text` may start with moved before
/// `open`: rustc places an operation written in parentheses at the opening one.
pub(super) fn enclose(open: &str, text: &str, close: &str) -> String {
    let mut at = 0;
    while text[at..].starts_with('\n') {
        let Some(end) = text[at + 1..].find('\n') else {
            break;
        };
        let after = &text[at + 1 + end + 1..];
        at = text.len() - after.trim_start_matches(' ').len();
    }
    format!("{}{open}{}{close}", &text[..at], &text[at..])
}

/// `(distance to the end of the text in lines, file, line)` of each marker.
fn markers(text: &str) -> Vec<(usize, &str, u32)> {
    let mut found = Vec::new();
    for (back, line) in text.lines().rev().enumerate() {
        let marker = line.trim_start().strip_prefix(MARKER);
        if let Some((file, line)) = marker.and_then(|m| m.rsplit_once(':')) {
            if let Ok(line) = line.parse() {
                found.push((back + 1, file, line));
            }
        }
    }
    found.reverse();
    found
}

/// The distance and line of the first marker, then for each one the generated
/// lines and the source lines since the previous one.
fn distances(markers: &[(usize, &str, u32)]) -> String {
    let mut out = String::new();
    let mut last: Option<(usize, u32)> = None;
    for (back, _, line) in markers {
        let (gap, step) = match last {
            None => (*back, i64::from(*line)),
            Some((b, l)) => (b - back, i64::from(*line) - i64::from(l)),
        };
        let space = if last.is_some() { " " } else { "" };
        out.push_str(&format!("{space}{gap} {step}"));
        last = Some((*back, *line));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leading_marker_stays_outside_the_parentheses() {
        assert_eq!(enclose("(", "a / b", ")"), "(a / b)");
        let marked = "\n  // rv: a:2\n  a / b";
        assert_eq!(enclose("(", marked, ")"), "\n  // rv: a:2\n  (a / b)");
        let twice = "\n  // rv: a:2\n  \n  // rv: a:3\n  a";
        assert_eq!(
            enclose("!(", twice, ")"),
            "\n  // rv: a:2\n  \n  // rv: a:3\n  !(a)"
        );
    }

    #[test]
    fn markers_become_distances() {
        let text =
            "    // rv: src/a.rv:3\nfn f() {\n  // rv: src/a.rv:4\n  x;\n}\n// rv: src/a.rv:2\ny\n";
        let found = markers(text);
        assert_eq!(found[0], (7, "src/a.rv", 3));
        assert_eq!(distances(&found), "7 3 2 1 3 -2");
        assert!(markers("let s = \"// rv: a:1\";\n").is_empty());
    }
}
