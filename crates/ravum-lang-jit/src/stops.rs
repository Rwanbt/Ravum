//! Stop messages of compiled code and the operation each one comes from.
//!
//! Compiled code only ever holds a stop code. A code names a message and, for
//! an operation with a known source line, that operation: the code path
//! without a panic is the same as if no line were known.

use crate::{Ctx, CODE_HEAP_PANIC, CODE_SPAWN_OUTSIDE, CODE_TRAP0, CODE_UI_PANIC, CODE_VEC_OOB};
use ravum_lang_ir::ir::Module;
use ravum_lang_ir::SourceLine;
use std::collections::BTreeMap;

/// An operation: call table slot of its function, block, instruction. It
/// survives an edit that only moves the function in its file.
pub(crate) type Site = (u32, u32, u32);

/// Interned messages; the index of one is its stop code minus [`CODE_TRAP0`].
#[derive(Debug, Default)]
pub(crate) struct Stops {
    pub texts: Vec<String>,
    sites: Vec<Option<Site>>,
    ids: BTreeMap<(Option<Site>, String), u32>,
}

/// Source line of each stop code, for one version of the program.
pub(crate) type StopLines = Box<[Option<SourceLine>]>;

impl Stops {
    pub fn intern(&mut self, text: &str, site: Option<Site>) -> u32 {
        let next = CODE_TRAP0 + self.texts.len() as u32;
        let id = *self.ids.entry((site, text.to_string())).or_insert(next);
        if id == next {
            self.texts.push(text.to_string());
            self.sites.push(site);
        }
        id
    }

    /// Forget what was interned after the first `count` messages.
    pub fn truncate(&mut self, count: usize) {
        self.texts.truncate(count);
        self.sites.truncate(count);
        self.ids
            .retain(|_, id| ((*id - CODE_TRAP0) as usize) < count);
    }

    /// The lines of `ir`, whose function `k` is in slot `slot_of[k]`.
    pub fn lines(&self, ir: &Module, slot_of: &[u32]) -> StopLines {
        let functions: BTreeMap<u32, _> = slot_of.iter().copied().zip(&ir.functions).collect();
        let line = |site: &Option<Site>| {
            let (slot, block, inst) = (*site)?;
            functions.get(&slot)?.lines.at(block, inst)
        };
        self.sites.iter().map(line).collect()
    }
}

/// Code whose line is the one of the panic that stopped `ctx`, or 0.
pub(crate) fn panic_code(ctx: &Ctx) -> u32 {
    match ctx.code {
        CODE_VEC_OOB | CODE_HEAP_PANIC | CODE_UI_PANIC | CODE_SPAWN_OUTSIDE => ctx.site,
        code => code,
    }
}

pub(crate) fn line_of(lines: &StopLines, code: u32) -> Option<SourceLine> {
    let index = code.checked_sub(CODE_TRAP0)?;
    lines.get(index as usize)?.clone()
}
