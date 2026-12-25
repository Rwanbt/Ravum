//! Static fuel cost of real-time code (DEC-1225-10).
//!
//! Fuel is charged at function entry and on each loop back-edge, by the number
//! of IR instructions about to be run: the whole function at entry, the loop's
//! natural body on its back-edge. The lowering unrolls aggregate copies and
//! `[x; N]` into one instruction per leaf, so their size is counted; a
//! real-time module has no runtime-sized operation (no heap). For the
//! structured control flow the lowering emits, the fuel charged is therefore
//! an upper bound of the IR instructions executed.

use std::collections::BTreeMap;

use ravum_lang_ir::ir::{BinOp, Block, Function, Inst, Term};

/// A libm call costs far more than a load or an add.
const LIBM_COST: u64 = 32;

pub(crate) struct FuelCost {
    /// Charged when the function is entered.
    pub entry: u64,
    /// `(source, target)` block of each back-edge, with its charge.
    back: BTreeMap<(usize, usize), u64>,
}

impl FuelCost {
    /// Every check costs 1: the model of code that is not real-time.
    pub fn unit(f: &Function) -> Self {
        let mut back = BTreeMap::new();
        for (s, block) in f.blocks.iter().enumerate() {
            for t in successors(&block.term).filter(|t| *t <= s) {
                back.insert((s, t), 1);
            }
        }
        FuelCost { entry: 1, back }
    }

    pub fn weighted(f: &Function) -> Self {
        let cost: Vec<u64> = f.blocks.iter().map(block_cost).collect();
        let (reached, retreating) = depth_first(f);
        let mut preds = vec![Vec::new(); f.blocks.len()];
        for (s, block) in f.blocks.iter().enumerate().filter(|(s, _)| reached[*s]) {
            for t in successors(&block.term) {
                preds[t].push(s);
            }
        }
        let back = retreating
            .into_iter()
            .map(|(s, t)| ((s, t), loop_cost(&cost, &preds, s, t)))
            .collect();
        let entry = (0..cost.len())
            .filter(|b| reached[*b])
            .map(|b| cost[b])
            .sum();
        FuelCost { entry, back }
    }

    /// Charge of the terminator of block `source`: its back-edges, if any.
    pub fn at_end_of(&self, source: usize) -> Option<u64> {
        let total: u64 = self
            .back
            .range((source, 0)..=(source, usize::MAX))
            .map(|(_, cost)| *cost)
            .sum();
        (total > 0).then_some(total)
    }
}

fn block_cost(block: &Block) -> u64 {
    let insts: u64 = block.insts.iter().map(inst_cost).sum();
    insts + 1
}

fn inst_cost(inst: &Inst) -> u64 {
    match inst {
        Inst::Un { op, .. } if op.libm_code().is_some() => LIBM_COST,
        Inst::Bin { op: BinOp::Pow, .. } => LIBM_COST,
        _ => 1,
    }
}

fn successors(term: &Term) -> impl Iterator<Item = usize> {
    let (a, b) = match term {
        Term::Jump(t) => (Some(*t), None),
        Term::Branch {
            then_to, else_to, ..
        } => (Some(*then_to), (else_to != then_to).then_some(*else_to)),
        _ => (None, None),
    };
    a.into_iter().chain(b).map(|t| t as usize)
}

/// Blocks reachable from the entry, and the edges that reach a block still
/// being explored: every cycle holds at least one of them.
fn depth_first(f: &Function) -> (Vec<bool>, Vec<(usize, usize)>) {
    let n = f.blocks.len();
    let (mut seen, mut open) = (vec![false; n], vec![false; n]);
    let mut retreating = Vec::new();
    let mut stack = Vec::new();
    if n > 0 {
        seen[0] = true;
        open[0] = true;
        stack.push((0, successors(&f.blocks[0].term)));
    }
    while let Some((s, next)) = stack.last_mut() {
        let s = *s;
        let Some(t) = next.next() else {
            open[s] = false;
            stack.pop();
            continue;
        };
        if open[t] {
            retreating.push((s, t));
        } else if !seen[t] {
            seen[t] = true;
            open[t] = true;
            stack.push((t, successors(&f.blocks[t].term)));
        }
    }
    (seen, retreating)
}

/// Cost of the natural loop of the back-edge `source -> head`: `head` and
/// every block that reaches `source` without passing through `head`.
fn loop_cost(cost: &[u64], preds: &[Vec<usize>], source: usize, head: usize) -> u64 {
    let mut inside = vec![false; cost.len()];
    inside[head] = true;
    let mut total = cost[head];
    let mut work = vec![source];
    while let Some(b) = work.pop() {
        if !inside[b] {
            inside[b] = true;
            total += cost[b];
            work.extend_from_slice(&preds[b]);
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inner_back_edge_does_not_pay_for_the_outer_loop() {
        let src = "fn f(n: i64) -> i64 effects() {\n    let mut i: i64 = 0;\n    let mut s: i64 = 0;\n    while i < n {\n        let a: [i64; 64] = [s; 64];\n        let mut j: i64 = 0;\n        while j < n {\n            if j > 1 {\n                s = s + a[0];\n            }\n            j = j + 1;\n        }\n        i = i + 1;\n    }\n    return s;\n}\n";
        let ir = ravum_lang_ir::compile_source(src).unwrap();
        let cost = FuelCost::weighted(&ir.functions[0]);
        let mut back: Vec<u64> = cost.back.values().copied().collect();
        back.sort_unstable();
        // Exactly the two loops: the `if` join is not a back-edge.
        assert_eq!(back.len(), 2, "{back:?}");
        assert!(back[0] < 64 && back[1] > 64 + back[0], "{back:?}");
        assert!(back[1] < cost.entry);
    }
}
