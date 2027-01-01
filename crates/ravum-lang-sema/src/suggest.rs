//! Nearest-name remedy for unknown names.
//!
//! The candidates are the names usable where the unknown one was written. A
//! suggestion is a hint in a note, never a claim: nothing is proposed when two
//! names are equally close, when the closest one is too far, or when the two
//! only differ by their digits (`x1`/`x2` are usually distinct things).

/// Searches per compilation: the first errors are the ones fixed first, and a
/// search reads every visible name, so a larger budget slows a failing check.
pub(crate) const MAX_SEARCHES: u32 = 20;
/// Longer names are not compared.
const MAX_NAME: usize = 64;

pub(crate) fn note(name: &str) -> String {
    format!("a similar name exists here: `{name}` (check that it is the one you meant)")
}

/// The single candidate closest to `wanted`: one edit for names of 3 to 5
/// characters, two beyond. An edit inserts, removes, replaces or swaps two
/// neighbouring characters.
pub(crate) fn closest<'a>(
    wanted: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let target: Vec<char> = wanted.chars().take(MAX_NAME + 1).collect();
    if target.len() < 3 || target.len() > MAX_NAME {
        return None;
    }
    let limit = if target.len() <= 5 { 1 } else { 2 };
    let mut best: Option<(usize, &str)> = None;
    let mut tied = false;
    for candidate in candidates {
        if candidate.len() > (target.len() + limit) * 4 {
            continue;
        }
        let chars: Vec<char> = candidate.chars().collect();
        if chars.len() < 3 || chars.len().abs_diff(target.len()) > limit {
            continue;
        }
        let Some(found) = distance(&target, &chars, limit) else {
            continue;
        };
        if found == 0 || only_digits_differ(wanted, candidate) {
            continue;
        }
        match best {
            Some((distance, _)) if found > distance => {}
            Some((distance, name)) if found == distance => tied |= name != candidate,
            _ => {
                best = Some((found, candidate));
                tied = false;
            }
        }
    }
    best.filter(|_| !tied).map(|(_, name)| name)
}

fn only_digits_differ(a: &str, b: &str) -> bool {
    let strip = |s: &str| {
        s.chars()
            .filter(|c| !c.is_ascii_digit())
            .collect::<String>()
    };
    strip(a) == strip(b)
}

/// Optimal string alignment distance, `None` beyond `limit`.
fn distance(a: &[char], b: &[char], limit: usize) -> Option<usize> {
    // What both names share at the ends costs nothing; most declarations of a
    // large module are dropped or reduced to a few characters here.
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[head..], &b[head..]);
    let tail = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y);
    let tail = tail.count();
    let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);
    let mut before = [0; MAX_NAME + 4];
    let mut previous = [0; MAX_NAME + 4];
    let mut current = [0; MAX_NAME + 4];
    for (j, cell) in previous.iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        current[0] = i;
        let mut lowest = i;
        for j in 1..=b.len() {
            let replace = previous[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            current[j] = replace.min(previous[j] + 1).min(current[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                current[j] = current[j].min(before[j - 2] + 1);
            }
            lowest = lowest.min(current[j]);
        }
        if lowest > limit {
            return None;
        }
        std::mem::swap(&mut before, &mut previous);
        std::mem::swap(&mut previous, &mut current);
    }
    Some(previous[b.len()]).filter(|found| *found <= limit)
}

#[cfg(test)]
mod tests {
    use super::closest;

    #[test]
    fn closest_name_is_unique_near_and_order_independent() {
        assert_eq!(closest("lenght", ["length", "width"]), Some("length"));
        assert_eq!(closest("totl", ["count", "total"]), Some("total"));
        for names in [["cart", "card"], ["card", "cart"]] {
            assert_eq!(closest("carb", names), None, "ambiguous");
        }
        assert_eq!(closest("abc", ["xyz", "abcdef"]), None, "too far");
        assert_eq!(closest("fo", ["for"]), None, "too short");
        assert_eq!(closest("value1", ["value2"]), None, "digits only");
        assert_eq!(closest("total", ["total"]), None, "the name itself");
        assert_eq!(closest(&"a".repeat(80), [&*"a".repeat(79)]), None);
    }
}
