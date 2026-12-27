//! Structured diagnostics with stable codes.
//!
//! Codes are part of the machine-readable contract (`spec/language/diagnostics.md`).
//! A code is never reused for a different meaning and never silently removed.

use crate::source::SourceMap;
use crate::span::{FileId, Span};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub message: String,
    pub span: Option<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub message: String,
    pub span: Span,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
}

impl Diagnostic {
    pub fn error(code: impl Into<String>, span: Span, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Error,
            message: message.into(),
            span,
            notes: Vec::new(),
        }
    }

    pub fn warning(code: impl Into<String>, span: Span, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Warning,
            message: message.into(),
            span,
            notes: Vec::new(),
        }
    }

    pub fn with_note(mut self, message: impl Into<String>, span: Option<Span>) -> Self {
        self.notes.push(Note {
            message: message.into(),
            span,
        });
        self
    }
}

/// DIAG-1.7 / DIAG-4.3 (MUST): the per-file diagnostic budget is 100. Beyond it
/// exactly one `E-PARSE-TOO-LARGE` is reported for that file and every later
/// diagnostic for the same file is only counted (the marker says how many),
/// so a pathological input cannot turn one mistake into thousands of lines of
/// output.
pub const DIAGNOSTIC_BUDGET: usize = 100;
/// Longest message or note kept, in characters.
pub const MESSAGE_BUDGET: usize = 1000;
/// Most notes kept on one diagnostic.
pub const NOTE_BUDGET: usize = 20;
/// Longest source line shown by [`DiagnosticBag::render`], in characters.
const LINE_BUDGET: usize = 200;

const BUDGET_CODE: &str = "E-PARSE-TOO-LARGE";
const BUDGET_PREFIX: &str = "more than 100 diagnostics in this file; ";

fn clip(text: &mut String) {
    let Some((cut, _)) = text.char_indices().nth(MESSAGE_BUDGET) else {
        return;
    };
    let more = text[cut..].chars().count();
    text.truncate(cut);
    let _ = write!(text, "... ({more} more characters)");
}

fn bound(d: &mut Diagnostic) {
    clip(&mut d.message);
    if d.notes.len() > NOTE_BUDGET {
        let more = d.notes.len() - NOTE_BUDGET;
        d.notes.truncate(NOTE_BUDGET);
        d.notes.push(Note {
            message: format!("{more} more notes not shown"),
            span: None,
        });
    }
    for note in &mut d.notes {
        clip(&mut note.message);
    }
}

/// The part of a long source line around byte offset `at`, with that offset in
/// the returned text.
fn excerpt(text: &str, at: usize) -> (String, usize) {
    if text.chars().nth(LINE_BUDGET).is_none() {
        return (text.to_string(), at);
    }
    let before = text.get(..at).unwrap_or(text);
    let skip = before.chars().count().saturating_sub(LINE_BUDGET / 4);
    let start = text.char_indices().nth(skip).map_or(text.len(), |(i, _)| i);
    let end = text[start..]
        .char_indices()
        .nth(LINE_BUDGET)
        .map_or(text.len(), |(i, _)| start + i);
    let head = if start > 0 { "..." } else { "" };
    let tail = if end < text.len() { "..." } else { "" };
    let shown = format!("{head}{}{tail}", &text[start..end]);
    (shown, head.len() + before.len().saturating_sub(start))
}

/// Accumulates diagnostics; the driver decides when a phase is fatal.
#[derive(Debug, Default, Clone)]
pub struct DiagnosticBag {
    diags: Vec<Diagnostic>,
    /// Diagnostics already accepted per file, to enforce [`DIAGNOSTIC_BUDGET`].
    per_file: std::collections::BTreeMap<FileId, usize>,
    /// Diagnostics not stored because their file's budget was exhausted, with
    /// the position of the first one.
    omitted: std::collections::BTreeMap<FileId, (Span, usize)>,
}

impl DiagnosticBag {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies the per-file and size budgets, then stores the diagnostic.
    ///
    /// The budget counts every diagnostic of a file. When the 101st arrives the
    /// bag stores one `E-PARSE-TOO-LARGE` for that file and only counts the
    /// rest, including the 101st: the observable stream is 100 diagnostics plus
    /// the marker, never a cascade whose length depends on the input size.
    pub fn push(&mut self, mut d: Diagnostic) {
        // A marker coming from another bag keeps its count.
        if let Some(count) = Self::omitted_count(&d) {
            self.add_omitted(d.span, count);
            return;
        }
        let seen = self.per_file.entry(d.span.file).or_insert(0);
        if *seen >= DIAGNOSTIC_BUDGET {
            self.add_omitted(d.span, 1);
            return;
        }
        *seen += 1;
        bound(&mut d);
        self.diags.push(d);
    }

    /// Records `count` diagnostics of the file of `span` that are not stored.
    fn add_omitted(&mut self, span: Span, count: usize) {
        if count == 0 {
            return;
        }
        let entry = self.omitted.entry(span.file).or_insert((span, 0));
        entry.1 += count;
        let (at, total) = *entry;
        let message = format!("{BUDGET_PREFIX}{total} more not reported");
        match self
            .diags
            .iter_mut()
            .rev()
            .find(|d| d.span.file == at.file && Self::is_budget_marker(d))
        {
            Some(marker) => marker.message = message,
            None => self.diags.push(Diagnostic::error(BUDGET_CODE, at, message)),
        }
    }

    fn is_budget_marker(d: &Diagnostic) -> bool {
        Self::omitted_count(d).is_some()
    }

    /// The number carried by the marker [`Self::add_omitted`] stores (the
    /// parser's own size limits share its code, not its message).
    pub fn omitted_count(d: &Diagnostic) -> Option<usize> {
        let rest = d.message.strip_prefix(BUDGET_PREFIX)?;
        (d.code == BUDGET_CODE).then(|| rest.split(' ').next()?.parse().ok())?
    }

    /// Number of diagnostics received, stored or not.
    pub fn reported(&self) -> usize {
        self.diags.len() + self.omitted.values().map(|(_, n)| n).sum::<usize>()
    }

    pub fn error(&mut self, code: impl Into<String>, span: Span, message: impl Into<String>) {
        self.push(Diagnostic::error(code, span, message));
    }

    pub fn warning(&mut self, code: impl Into<String>, span: Span, message: impl Into<String>) {
        self.push(Diagnostic::warning(code, span, message));
    }

    pub fn extend(&mut self, other: DiagnosticBag) {
        // Route through `push` so the per-file budget also applies to merged
        // bags; a phase that extends another must not double the budget.
        for diagnostic in other.diags {
            self.push(diagnostic);
        }
    }

    pub fn has_errors(&self) -> bool {
        self.diags.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.diags
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diags
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.diags.is_empty()
    }

    pub fn len(&self) -> usize {
        self.diags.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diags.iter()
    }

    /// Rewrite the text of every message and note in place (codes, spans
    /// and the per-file budget are unchanged).
    pub fn rewrite_text(&mut self, mut rewrite: impl FnMut(&str) -> String) {
        for diag in &mut self.diags {
            diag.message = rewrite(&diag.message);
            for note in &mut diag.notes {
                note.message = rewrite(&note.message);
            }
        }
    }

    pub fn into_vec(self) -> Vec<Diagnostic> {
        self.diags
    }

    pub fn as_slice(&self) -> &[Diagnostic] {
        &self.diags
    }

    /// Deterministic order: file, start offset, code, message.
    pub fn sort(&mut self) {
        self.diags.sort_by(|a, b| {
            (a.span.file, a.span.start, a.span.end, &a.code, &a.message).cmp(&(
                b.span.file,
                b.span.start,
                b.span.end,
                &b.code,
                &b.message,
            ))
        });
        self.diags.dedup();
    }

    /// Human-readable rendering with source snippets and carets.
    pub fn render(&self, sources: &SourceMap) -> String {
        let mut out = String::new();
        for d in &self.diags {
            let loc = sources.location(d.span);
            let _ = writeln!(out, "{}[{}]: {}", d.severity.as_str(), d.code, d.message);
            let _ = writeln!(out, "  --> {loc}");
            if let Some(file) = sources.file(d.span.file) {
                let (line, col) = file.line_byte_col(d.span.start);
                let (text, at) = excerpt(file.line_text(line), col.saturating_sub(1) as usize);
                let _ = writeln!(out, "   |");
                let _ = writeln!(out, "{line:>3} | {text}");
                let width = d.span.len().max(1) as usize;
                // One space per character before the span, so the caret sits
                // under it whatever the UTF-8 width of what precedes it.
                let before = text.get(..at).unwrap_or(&text);
                let pad = " ".repeat(before.chars().count());
                let caret = "^".repeat(width.min(text.len().saturating_sub(at).max(1)));
                let _ = writeln!(out, "   | {pad}{caret}");
            }
            for note in &d.notes {
                match note.span {
                    Some(span) => {
                        let _ = writeln!(
                            out,
                            "   = note: {} ({})",
                            note.message,
                            sources.location(span)
                        );
                    }
                    None => {
                        let _ = writeln!(out, "   = note: {}", note.message);
                    }
                }
            }
            let _ = writeln!(out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: u32) -> Diagnostic {
        Diagnostic::error("E-RES-UNKNOWN", Span::new(0, start, start + 1), "x")
    }

    #[test]
    fn the_marker_counts_what_is_left_out_across_merges() {
        let mut first = DiagnosticBag::new();
        (0..150).for_each(|i| first.push(at(i)));
        let mut merged = DiagnosticBag::new();
        merged.extend(first.clone());
        merged.push(at(200));
        let mut rebuilt = DiagnosticBag::new();
        merged.into_vec().into_iter().for_each(|d| rebuilt.push(d));
        assert_eq!(first.len(), 101);
        assert_eq!(rebuilt.len(), 101);
        assert_eq!(rebuilt.reported(), 101 + 51);
        assert!(rebuilt.as_slice()[100]
            .message
            .ends_with("51 more not reported"));
    }

    #[test]
    fn messages_notes_and_source_lines_are_bounded() {
        let mut sources = SourceMap::new();
        let line = "é".repeat(100_000);
        let file = sources.add("a.rv", line.as_str());
        let mut d = Diagnostic::error(
            "E-RES-UNKNOWN",
            Span::new(file, 100_000, 100_002),
            "n".repeat(5000),
        );
        for _ in 0..50 {
            d = d.with_note("note", None);
        }
        let mut bag = DiagnosticBag::new();
        bag.push(d);
        let stored = &bag.as_slice()[0];
        assert!(stored.message.ends_with("... (4000 more characters)"));
        assert_eq!(stored.notes.len(), NOTE_BUDGET + 1);
        assert_eq!(stored.notes[NOTE_BUDGET].message, "30 more notes not shown");
        let text = bag.render(&sources);
        assert!(text.len() < 3000, "{}", text.len());
        let mut lines = text.lines().skip(3);
        let (shown, caret) = (lines.next().unwrap(), lines.next().unwrap());
        assert!(shown.contains("...é") && shown.ends_with("é..."), "{shown}");
        assert_eq!(caret.chars().position(|c| c == '^'), Some(5 + 3 + 50));
    }
}
