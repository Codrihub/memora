//! Two people changed the same text: keep both changes, or say that they clash.

/// Above this many cells the middle counts as one changed block instead of being matched line
/// by line.
const CELLS_MAX: usize = 4_000_000;

/// A line without its ending, so a last line without a newline still matches.
fn key(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

/// For every line of `base`, the line of `other` it became, when it was kept.
fn kept(base: &[&str], other: &[&str]) -> Vec<Option<usize>> {
    let mut out = vec![None; base.len()];
    let same = |i: usize, j: usize| key(base[i]) == key(other[j]);
    let short = base.len().min(other.len());
    let start = (0..short).take_while(|&i| same(i, i)).count();
    let end = (0..short - start)
        .take_while(|&n| same(base.len() - 1 - n, other.len() - 1 - n))
        .count();
    for (i, slot) in out.iter_mut().enumerate().take(start) {
        *slot = Some(i);
    }
    for n in 0..end {
        out[base.len() - 1 - n] = Some(other.len() - 1 - n);
    }
    let (rows, cols) = (base.len() - end - start, other.len() - end - start);
    if rows.saturating_mul(cols) > CELLS_MAX {
        return out;
    }
    // Longest common lines, counted from the end so the walk below reads forwards.
    let w = cols + 1;
    let mut len = vec![0u32; (rows + 1) * w];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            len[i * w + j] = if same(start + i, start + j) {
                len[(i + 1) * w + j + 1] + 1
            } else {
                len[(i + 1) * w + j].max(len[i * w + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < rows && j < cols {
        if same(start + i, start + j) {
            out[start + i] = Some(start + j);
            i += 1;
            j += 1;
        } else if len[(i + 1) * w + j] >= len[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// How one text became another, line by line: `' '` kept, `'-'` gone, `'+'` new.
pub fn lines<'a>(before: &'a str, after: &'a str) -> Vec<(char, &'a str)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let (mut out, mut j) = (Vec::new(), 0);
    for (i, to) in kept(&a, &b).into_iter().enumerate() {
        match to {
            Some(at) => {
                out.extend(b[j..at].iter().map(|l| ('+', *l)));
                out.push((' ', a[i]));
                j = at + 1;
            }
            None => out.push(('-', a[i])),
        }
    }
    out.extend(b[j..].iter().map(|l| ('+', *l)));
    out
}

/// `ours` with what `theirs` changed in `base`. `None` when both changed the same place, or
/// places that touch, in different ways: only a person can say which one is right.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let split = |s| str::split_inclusive(s, '\n').collect::<Vec<&str>>();
    let (b, o, t) = (split(base), split(ours), split(theirs));
    let (in_o, in_t) = (kept(&b, &o), kept(&b, &t));
    let mut out = String::with_capacity(ours.len().max(theirs.len()));
    let mut put = |lines: &[&str]| {
        for l in lines {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(l);
        }
    };
    let same = |x: &[&str], y: &[&str]| {
        x.len() == y.len() && x.iter().zip(y).all(|(x, y)| key(x) == key(y))
    };
    let (mut i, mut j, mut k) = (0, 0, 0);
    loop {
        // The next line all three still have, and what stands before it in each.
        let stop = (i..b.len()).find(|&n| in_o[n].is_some() && in_t[n].is_some());
        let (bi, oj, tk) = match stop {
            Some(n) => (n, in_o[n]?, in_t[n]?),
            None => (b.len(), o.len(), t.len()),
        };
        let (was, mine, new) = (&b[i..bi], &o[j..oj], &t[k..tk]);
        if same(new, was) || same(mine, new) {
            put(mine);
        } else if same(mine, was) {
            put(new);
        } else {
            return None;
        }
        if stop.is_none() {
            return Some(out);
        }
        put(&o[oj..=oj]);
        (i, j, k) = (bi + 1, oj + 1, tk + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::{lines, merge};

    const BASE: &str = "# A\n\none\ntwo\nthree\nfour\n";

    #[test]
    fn lines_show_what_went_and_what_came() {
        assert_eq!(
            lines("a\nb\nc\n", "a\nB\nc\nd\n"),
            [(' ', "a"), ('-', "b"), ('+', "B"), (' ', "c"), ('+', "d")]
        );
        assert_eq!(lines("", "x\n"), [('+', "x")]);
        assert_eq!(lines("same\n", "same"), [(' ', "same")]);
    }

    #[test]
    fn changes_in_different_places_are_both_kept() {
        let ours = "# A\n\nONE\ntwo\nthree\nfour\n";
        let theirs = "# A\n\none\ntwo\nthree\nfour\nfive\n";
        let both = "# A\n\nONE\ntwo\nthree\nfour\nfive\n";
        assert_eq!(merge(BASE, ours, theirs).unwrap(), both);
        assert_eq!(merge(BASE, theirs, ours).unwrap(), both);
    }

    #[test]
    fn the_same_place_changed_twice_clashes() {
        let ours = BASE.replace("two", "mine");
        assert_eq!(merge(BASE, &ours, &BASE.replace("two", "theirs")), None);
        // Deleting what the other one rewrote is a clash too, and so are neighbours.
        assert_eq!(merge(BASE, &ours, &BASE.replace("two\n", "")), None);
        assert_eq!(merge(BASE, &ours, &BASE.replace("three", "3")), None);
        // Two different lines added at the end.
        assert_eq!(
            merge(BASE, &format!("{BASE}a\n"), &format!("{BASE}b\n")),
            None
        );
    }

    #[test]
    fn one_side_or_the_same_change_twice_is_no_clash() {
        let new = BASE.replace("two", "2");
        assert_eq!(merge(BASE, BASE, &new).unwrap(), new);
        assert_eq!(merge(BASE, &new, BASE).unwrap(), new);
        assert_eq!(merge(BASE, &new, &new).unwrap(), new);
        assert_eq!(merge("", "", "x").unwrap(), "x");
        assert_eq!(merge("", "a\n", "b\n"), None);
    }

    #[test]
    fn a_missing_last_newline_never_joins_two_lines() {
        let got = merge("a\nb\nc", "A\nb\nc", "a\nb\nc\nd").unwrap();
        assert_eq!(got, "A\nb\nc\nd");
        // Windows line ends match plain ones and stay as the note has them.
        let got = merge("a\r\nb\r\nc\r\n", "a\r\nb\r\nc\r\n", "a\nb\nC\n").unwrap();
        assert_eq!(got, "a\r\nb\r\nC\n");
    }
}
