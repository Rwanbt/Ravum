//! Source lines of the points of a function that can panic.
//!
//! Debug data, not part of the IR: it is neither serialized nor compared, so
//! an edit that only moves a function changes no digest and recompiles nothing.

use std::sync::Arc;

/// A line of a Ravum source file, by the file's display path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLine {
    pub file: Arc<str>,
    pub line: u32,
}

impl std::fmt::Display for SourceLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

/// Position of a terminator, after every instruction of its block.
pub const TERM: u32 = u32::MAX;

/// One point: block, instruction ([`TERM`] for the terminator), file index, line.
pub(crate) type Point = (u32, u32, u32, u32);

/// The lines of one function's points.
#[derive(Debug, Clone, Default)]
pub struct Lines {
    files: Arc<[Arc<str>]>,
    /// Sorted by (block, instruction), without duplicates.
    points: Arc<[Point]>,
}

impl PartialEq for Lines {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Lines {
    /// `points` in recording order: the last one recorded for a place wins.
    pub(crate) fn new(files: Arc<[Arc<str>]>, mut points: Vec<Point>) -> Self {
        points.reverse();
        points.sort_by_key(|p| (p.0, p.1));
        points.dedup_by_key(|p| (p.0, p.1));
        Lines {
            files,
            points: points.into(),
        }
    }

    /// The source line of instruction `inst` of `block`, when it can panic.
    pub fn at(&self, block: u32, inst: u32) -> Option<SourceLine> {
        let found = self
            .points
            .binary_search_by_key(&(block, inst), |p| (p.0, p.1))
            .ok()?;
        let (_, _, file, line) = self.points[found];
        Some(SourceLine {
            file: self.files.get(file as usize)?.clone(),
            line,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_found_and_the_last_record_wins() {
        let files: Arc<[Arc<str>]> = Arc::new(["a.rv".into(), "b.rv".into()]);
        let lines = Lines::new(files, vec![(1, TERM, 0, 9), (0, 2, 1, 4), (1, TERM, 0, 7)]);
        assert_eq!(lines.at(0, 2).unwrap().to_string(), "b.rv:4");
        assert_eq!(lines.at(1, TERM).unwrap().to_string(), "a.rv:7");
        assert_eq!(lines.at(0, 1), None);
        assert_eq!(Lines::default().at(0, 0), None);
    }
}
