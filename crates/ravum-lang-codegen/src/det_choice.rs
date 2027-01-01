// DET-4: runnable threads are ordered by ID before choosing a turn.
// An empty queue does not advance the seed.
fn det_choice(ready: &std::collections::BTreeSet<u64>, rng: &mut u64) -> Option<u64> {
    if ready.is_empty() {
        return None;
    }
    let index = (splitmix64(rng) % ready.len() as u64) as usize;
    ready.iter().copied().nth(index)
}

/// SplitMix64. Its arithmetic is modulo 2^64 by definition: it is done in
/// `u128`, where it cannot overflow, then truncated explicitly — the
/// overflow checks of the program are untouched.
fn mod64_add(a: u64, b: u64) -> u64 {
    ((a as u128 + b as u128) & 0xFFFF_FFFF_FFFF_FFFF) as u64
}

fn mod64_mul(a: u64, b: u64) -> u64 {
    ((a as u128 * b as u128) & 0xFFFF_FFFF_FFFF_FFFF) as u64
}

fn splitmix64(x: &mut u64) -> u64 {
    *x = mod64_add(*x, 0x9E37_79B9_7F4A_7C15);
    let mut z = *x;
    z = mod64_mul(z ^ (z >> 30), 0xBF58_476D_1CE4_E5B9);
    z = mod64_mul(z ^ (z >> 27), 0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
