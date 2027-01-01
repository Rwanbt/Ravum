//! The function bodies of a program, checked on several threads.
//!
//! One function never reads what another one decided: each chunk of
//! consecutive functions fills its own facts and diagnostics, merged in the
//! order of the functions. That gives what one thread gives:
//! * diagnostics are pushed into the shared bag in the same order, so its
//!   budgets apply alike (a function alone never reaches them:
//!   [`MAX_DIAGS_PER_FN`](super::MAX_DIAGS_PER_FN));
//! * binding identities are numbered by first use, so numbering them again
//!   chunk by chunk yields the same numbers.

use super::{BindingId, Facts, FnItem, Item, NodeId, OwnChecker, OwnFacts};
use crate::threads::STACK_BYTES;
use ravum_lang_syntax::diag::{Diagnostic, DiagnosticBag};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Chunks per worker, so that one slow chunk does not leave the others idle.
const CHUNKS_PER_WORKER: usize = 8;

struct Chunk {
    index: usize,
    own: OwnFacts,
    diags: Vec<Diagnostic>,
}

pub(super) fn check(
    facts: &Facts,
    fns: &[(&Item, &FnItem)],
    user_clones: &Arc<BTreeSet<NodeId>>,
    workers: usize,
    diags: &mut DiagnosticBag,
    own: &mut OwnFacts,
) {
    let size = fns.len().div_ceil(workers * CHUNKS_PER_WORKER).max(1);
    let chunks: Vec<_> = fns.chunks(size).collect();
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(fns) = chunks.get(index) else {
                return done;
            };
            let mut chunk = Chunk {
                index,
                own: OwnFacts::default(),
                diags: Vec::new(),
            };
            for (item, f) in *fns {
                let mut found = DiagnosticBag::new();
                let mut checker = OwnChecker::new(facts, &mut found, &mut chunk.own);
                checker.user_clones = user_clones.clone();
                checker.check_fn(item, f);
                chunk.diags.extend(found.into_vec());
            }
            done.push(chunk);
        }
    };
    let mut done: Vec<Chunk> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers.min(chunks.len()))
            .map_while(|_| {
                std::thread::Builder::new()
                    .stack_size(STACK_BYTES)
                    .spawn_scoped(scope, work)
                    .ok()
            })
            .collect();
        // No thread could start: this one does everything.
        if handles.is_empty() {
            return work();
        }
        handles
            .into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    done.sort_by_key(|chunk| chunk.index);
    merge(done, diags, own);
}

/// Append the chunks, in order, to `own`, whose tables written by the function
/// checker are empty. The tables are built in one go from sorted entries.
fn merge(chunks: Vec<Chunk>, diags: &mut DiagnosticBag, own: &mut OwnFacts) {
    let mut use_kind = Vec::new();
    let mut place = Vec::new();
    let mut element_reinit = Vec::new();
    let mut owned_position = Vec::new();
    let mut consumed = Vec::new();
    let mut binding_identity = Vec::new();
    for chunk in chunks {
        for diag in chunk.diags {
            diags.push(diag);
        }
        // No `..`: a new table must be merged here before this compiles.
        let OwnFacts {
            use_kind: part_use_kind,
            place: part_place,
            element_reinit: part_element_reinit,
            copy_type: _, // published once for the whole program, not by a chunk
            owned_position: part_owned_position,
            consumed: part_consumed,
            binding_identity: part_binding_identity,
            bindings: part_bindings,
        } = chunk.own;
        let mut bindings: Vec<_> = part_bindings.into_iter().collect();
        bindings.sort_unstable_by_key(|(_, id)| *id);
        let ids: Vec<BindingId> = bindings
            .into_iter()
            .map(|((decl, name), _)| own.intern_binding(decl, &name))
            .collect();
        binding_identity.extend(
            part_binding_identity
                .into_iter()
                .map(|(node, id)| (node, ids[id.0 as usize])),
        );
        use_kind.extend(part_use_kind);
        place.extend(part_place);
        element_reinit.extend(part_element_reinit);
        owned_position.extend(part_owned_position);
        consumed.extend(part_consumed);
    }
    own.use_kind = use_kind.into_iter().collect();
    own.place = place.into_iter().collect();
    own.element_reinit = element_reinit.into_iter().collect();
    own.owned_position = owned_position.into_iter().collect();
    own.consumed = consumed.into_iter().collect();
    own.binding_identity = binding_identity.into_iter().collect();
}
