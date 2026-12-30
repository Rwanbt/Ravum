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
/// Room for the sentence saying how much of a message was cut. A diagnostic is
/// stored again when bags are merged: an already cut text must stay under the
/// threshold, or its count would be overwritten.
const CLIP_MARKER_ROOM: usize = 64;
/// Longest source line shown by [`DiagnosticBag::render`], in characters.
const LINE_BUDGET: usize = 200;

const BUDGET_CODE: &str = "E-PARSE-TOO-LARGE";
/// DIAG-1.11: this warning only takes a free place of the budget. It is dropped,
/// uncounted, rather than costing another diagnostic its place, so it never adds
/// the `E-PARSE-TOO-LARGE` error.
pub const CERTAIN_PANIC_CODE: &str = "W-TYP-CERTAIN-PANIC";
/// DIAG-1.12: yields its place like [`CERTAIN_PANIC_CODE`].
pub const DROPPED_HANDLE_CODE: &str = "W-CONC-DROPPED-HANDLE";

fn yields(code: &str) -> bool {
    code == CERTAIN_PANIC_CODE || code == DROPPED_HANDLE_CODE
}
const BUDGET_PREFIX: &str = "more than 100 diagnostics in this file; ";

/// Cuts the middle of a long text: what was expected usually comes first and
/// what was found last.
fn clip(text: &mut String) {
    let length = text.chars().count();
    if length <= MESSAGE_BUDGET + CLIP_MARKER_ROOM {
        return;
    }
    let tail = MESSAGE_BUDGET / 4;
    let byte = |n| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
    let (from, to) = (byte(MESSAGE_BUDGET - tail), byte(length - tail));
    let more = length - MESSAGE_BUDGET;
    text.replace_range(from..to, &format!("... ({more} more characters) ..."));
}

fn bound(d: &mut Diagnostic) {
    clip(&mut d.message);
    // One more than the budget: the note counting the others.
    if d.notes.len() > NOTE_BUDGET + 1 {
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
    /// Diagnostics stored per file, to enforce [`DIAGNOSTIC_BUDGET`].
    per_file: std::collections::BTreeMap<FileId, Stored>,
    /// Diagnostics not stored because their file's budget was exhausted, with
    /// the position of the first one, the errors and the others.
    omitted: std::collections::BTreeMap<FileId, Omitted>,
}

#[derive(Debug, Default, Clone, Copy)]
struct Stored {
    all: usize,
    /// Those that are not errors.
    others: usize,
    /// Those of [`CERTAIN_PANIC_CODE`], which give up their place.
    yielding: usize,
}

#[derive(Debug, Clone, Copy)]
struct Omitted {
    at: Span,
    errors: usize,
    others: usize,
    /// Where the marker of this file was last seen, so that counting one more
    /// diagnostic does not search the list.
    marker: usize,
}

impl DiagnosticBag {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies the per-file and size budgets, then stores the diagnostic.
    ///
    /// A file keeps at most 100 diagnostics. When the 101st arrives the bag
    /// stores one `E-PARSE-TOO-LARGE` for that file and only counts what is
    /// left out, never a cascade whose length depends on the input size. An
    /// error takes the place of a stored warning, so that warnings cannot hide
    /// it.
    pub fn push(&mut self, mut d: Diagnostic) {
        // A marker coming from another bag keeps its counts.
        if let Some((errors, others)) = Self::omitted_counts(&d) {
            self.add_omitted(d.span, errors, others);
            return;
        }
        let file = d.span.file;
        let error = d.severity == Severity::Error;
        let certain = yields(&d.code);
        let stored = self.per_file.entry(file).or_default();
        if stored.all >= DIAGNOSTIC_BUDGET {
            if certain {
                return;
            }
            if stored.yielding > 0 {
                let found = self
                    .diags
                    .iter()
                    .rposition(|d| d.span.file == file && yields(&d.code));
                if let Some(index) = found {
                    stored.yielding -= 1;
                    stored.others -= usize::from(error);
                    self.diags.remove(index);
                    bound(&mut d);
                    self.diags.push(d);
                    return;
                }
                // `sort` merged identical ones.
                stored.yielding = 0;
            }
            let evicted = if error && stored.others > 0 {
                self.diags
                    .iter()
                    .rposition(|d| d.span.file == file && d.severity != Severity::Error)
            } else {
                None
            };
            let Some(index) = evicted else {
                self.add_omitted(d.span, usize::from(error), usize::from(!error));
                return;
            };
            stored.others -= 1;
            let warning = self.diags.remove(index);
            self.add_omitted(warning.span, 0, 1);
        } else {
            stored.all += 1;
            stored.others += usize::from(!error);
            stored.yielding += usize::from(certain);
        }
        bound(&mut d);
        self.diags.push(d);
    }

    /// Whether an error of `file` would still be stored.
    pub fn accepts_error(&self, file: FileId) -> bool {
        self.per_file
            .get(&file)
            .is_none_or(|stored| stored.all < DIAGNOSTIC_BUDGET || stored.others > 0)
    }

    /// Records diagnostics of the file of `span` that are not stored.
    fn add_omitted(&mut self, span: Span, errors: usize, others: usize) {
        if errors + others == 0 {
            return;
        }
        let entry = self.omitted.entry(span.file).or_insert(Omitted {
            at: span,
            errors: 0,
            others: 0,
            marker: usize::MAX,
        });
        entry.errors += errors;
        entry.others += others;
        let message = format!(
            "{BUDGET_PREFIX}{} more not reported ({} errors, {} warnings)",
            entry.errors + entry.others,
            entry.errors,
            entry.others
        );
        let file = entry.at.file;
        let is_marker = |d: &Diagnostic| d.span.file == file && Self::is_budget_marker(d);
        if !self.diags.get(entry.marker).is_some_and(is_marker) {
            entry.marker = self
                .diags
                .iter()
                .rposition(is_marker)
                .unwrap_or(self.diags.len());
        }
        match self.diags.get_mut(entry.marker) {
            Some(marker) => marker.message = message,
            None => self
                .diags
                .push(Diagnostic::error(BUDGET_CODE, entry.at, message)),
        }
    }

    pub fn is_budget_marker(d: &Diagnostic) -> bool {
        Self::omitted_counts(d).is_some()
    }

    /// The errors and warnings counted by the marker of the per-file budget
    /// (the parser's own size limits share its code, not its message).
    fn omitted_counts(d: &Diagnostic) -> Option<(usize, usize)> {
        if d.code != BUDGET_CODE {
            return None;
        }
        let (_, detail) = d.message.strip_prefix(BUDGET_PREFIX)?.split_once('(')?;
        let mut numbers = detail.split(' ').filter_map(|word| word.parse().ok());
        Some((numbers.next()?, numbers.next()?))
    }

    /// Number of diagnostics received, stored or not.
    pub fn reported(&self) -> usize {
        self.diags.len()
            + self
                .omitted
                .values()
                .map(|o| o.errors + o.others)
                .sum::<usize>()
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
            .ends_with("51 more not reported (51 errors, 0 warnings)"));
    }

    #[test]
    fn warnings_over_the_budget_do_not_hide_a_later_error() {
        let mut bag = DiagnosticBag::new();
        for i in 0..120 {
            bag.warning("W-RES-UNUSED-IMPORT", Span::new(0, i, i + 1), "unused");
        }
        bag.push(at(500));
        let mut merged = DiagnosticBag::new();
        merged.extend(bag);
        assert_eq!(merged.len(), 101);
        assert!(merged.iter().any(|d| d.code == "E-RES-UNKNOWN"));
        assert_eq!(merged.warning_count(), 99);
        assert!(merged.iter().any(|d| d
            .message
            .ends_with("21 more not reported (0 errors, 21 warnings)")));
    }

    #[test]
    fn a_long_message_keeps_its_end() {
        let mut bag = DiagnosticBag::new();
        let message = format!("expected {}, found bool", "é".repeat(3000));
        bag.error("E-TYP-MISMATCH", Span::new(0, 0, 1), message);
        assert!(bag.as_slice()[0].message.starts_with("expected é"));
        assert!(bag.as_slice()[0].message.ends_with("é, found bool"));
    }

    #[test]
    fn storing_a_bounded_diagnostic_again_changes_nothing() {
        let span = Span::new(0, 0, 1);
        let mut d = Diagnostic::error("E-RES-UNKNOWN", span, "n".repeat(5000));
        for _ in 0..50 {
            d = d.with_note("m".repeat(5000), None);
        }
        let mut first = DiagnosticBag::new();
        first.push(d);
        let mut merged = DiagnosticBag::new();
        merged.extend(first.clone());
        let mut rebuilt = DiagnosticBag::new();
        merged
            .clone()
            .into_vec()
            .into_iter()
            .for_each(|d| rebuilt.push(d));
        assert_eq!(merged.as_slice(), first.as_slice());
        assert_eq!(rebuilt.as_slice(), first.as_slice());
        let stored = &rebuilt.as_slice()[0];
        assert!(stored.message.contains("(4000 more characters)"));
        assert_eq!(stored.notes[NOTE_BUDGET].message, "30 more notes not shown");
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
        assert!(stored.message.contains("... (4000 more characters) ..."));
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
