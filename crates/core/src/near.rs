//! What makes a search forgiving, by plain logic: a word nobody wrote that way is taken apart
//! and matched with the words that are there. In this order: a slip of the finger or a missing
//! accent, two words written as one or one as two, another form of the word (`pembayaran` and
//! `bayar`, `notes` and `note`), the beginning of a word still being typed, and what shares most of its letters in threes. A word that
//! stands everywhere hardly counts, and a text is ranked by how much of the question it has.

use std::collections::{BTreeSet, HashMap};

/// Most spellings one word is taken for.
const SPELLINGS: usize = 4;
/// Shortest word that is taken apart: below, everything is near to everything.
const FROM: usize = 4;

/// Words that are there -> how many texts have them.
pub(crate) type Known = HashMap<String, usize>;

/// One word of a query with the spellings it may stand for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Word {
    pub text: String,
    /// What it is taken for; empty while `text` itself is found.
    pub near: Vec<String>,
    /// Other forms of it, which count for less.
    pub forms: Vec<String>,
}

impl Word {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            near: Vec::new(),
            forms: Vec::new(),
        }
    }

    pub fn spellings(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.text.as_str()).chain(self.near.iter().map(String::as_str))
    }

    /// The spelling that `text` has, if any.
    pub fn in_text(&self, text: &str) -> Option<&str> {
        self.spellings().find(|w| text.contains(w))
    }

    pub fn form_in(&self, text: &str) -> Option<&str> {
        let mut forms = self.forms.iter().map(String::as_str);
        forms.find(|w| begins_a_word(text, w))
    }
}

/// Whether `word` stands at the beginning of a word of `text`.
pub(crate) fn begins_a_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        before.is_none_or(|c| !c.is_alphanumeric())
    })
}

/// A letter without its accent.
fn plain(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'ì'..='ï' | 'ī' | 'ı' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' | 'ș' => 's',
        'ť' | 'ţ' | 'ț' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

fn letters(w: &str) -> Vec<char> {
    w.chars().map(plain).collect()
}

/// Edits to get from `a` to `b` (a letter put in, left out, changed, or two swapped), or `None`
/// beyond `max`.
fn edits(a: &[char], b: &[char], max: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        if row.iter().min().is_none_or(|m| *m > max) {
            return None;
        }
        before = std::mem::replace(&mut last, row);
    }
    last.pop().filter(|d| *d <= max)
}

fn threes(w: &[char]) -> BTreeSet<&[char]> {
    w.windows(3).collect()
}

/// How much two words share, taken apart in threes: (of the shorter one, of both), 0 to 1.
fn shared(a: &[char], b: &[char]) -> (f64, f64) {
    let (x, y) = (threes(a), threes(b));
    let less = x.len().min(y.len());
    if less == 0 {
        return (0.0, 0.0);
    }
    let both = x.intersection(&y).count() as f64;
    (both / less as f64, 2.0 * both / (x.len() + y.len()) as f64)
}

/// What a word may come from, its beginnings and endings taken off: English and Indonesian ones.
/// An Indonesian beginning can swallow the first letter of the word (`kirim`, `pengiriman`).
/// Guesses only: they count when such a word is there.
fn roots(word: &str) -> Vec<String> {
    const BEGIN: [(&str, &str); 22] = [
        ("meng", "k"),
        ("peng", "k"),
        ("meny", "s"),
        ("peny", "s"),
        ("mem", "p"),
        ("pem", "p"),
        ("men", "t"),
        ("pen", "t"),
        ("memper", ""),
        ("diper", ""),
        ("ber", ""),
        ("bel", ""),
        ("ter", ""),
        ("per", ""),
        ("pel", ""),
        ("me", ""),
        ("pe", ""),
        ("di", ""),
        ("ke", ""),
        ("se", ""),
        ("re", ""),
        ("un", ""),
    ];
    const END: [(&str, &str); 18] = [
        ("nya", ""),
        ("kan", ""),
        ("an", ""),
        ("i", ""),
        ("lah", ""),
        ("ku", ""),
        ("mu", ""),
        ("ies", "y"),
        ("es", ""),
        ("s", ""),
        ("ing", ""),
        ("ing", "e"),
        ("ed", ""),
        ("ed", "e"),
        ("er", ""),
        ("ly", ""),
        ("ment", ""),
        ("ation", "e"),
    ];
    let mut out = vec![word.to_string()];
    let long = |s: &String| s.chars().count() >= FROM;
    for (end, back) in END {
        if let Some(x) = word.strip_suffix(end) {
            out.push(format!("{x}{back}"));
        }
        // `membayarkannya`: two endings.
        if let Some(x) = word.strip_suffix("nya").and_then(|x| x.strip_suffix(end)) {
            out.push(format!("{x}{back}"));
        }
    }
    for i in 0..out.len() {
        for (begin, back) in BEGIN {
            if let Some(x) = out[i].strip_prefix(begin).map(str::to_string) {
                if !back.is_empty() {
                    out.push(format!("{back}{x}"));
                }
                out.push(x);
            }
        }
    }
    out.retain(long);
    out.sort();
    out.dedup();
    out
}

/// How surely `k` is another form of the word whose letters are `w` and whose roots are `from`:
/// the one is the root of the other, or stands inside of it, or both share their beginning or
/// most of their letters.
fn is_form(w: &[char], from: &[String], k: &str) -> Option<f64> {
    let kl = letters(k);
    let (long, short) = if w.len() >= kl.len() {
        (w, &kl[..])
    } else {
        (&kl[..], w)
    };
    if short.len() < FROM || short.len() * 5 < long.len() * 2 {
        return None;
    }
    if from.iter().any(|r| r == k) {
        return Some(2.0 + short.len() as f64 / long.len() as f64);
    }
    // The root of `k`; looked up only where it can be one.
    let tail = |x: &[char], y: &[char]| y.windows(x.len() - 1).any(|z| z == &x[1..]);
    if tail(w, &kl) {
        let word: String = w.iter().collect();
        if roots(k).contains(&word) {
            return Some(2.0);
        }
    }
    if from
        .iter()
        .any(|r| r.len() < k.len() && r.len() > FROM && k.contains(r.as_str()))
    {
        return Some(1.2);
    }
    if let Some(at) = long.windows(short.len()).position(|x| x == short) {
        // What is left over is a beginning or an ending, not another word.
        let after = long.len() - short.len() - at;
        return (at <= 4 && after <= 4).then_some(0.2 + short.len() as f64 / long.len() as f64);
    }
    let same = long.iter().zip(short).take_while(|(a, b)| a == b).count();
    if same > FROM && same * 10 >= short.len() * 8 {
        return Some(same as f64 / long.len() as f64);
    }
    let (of_less, of_both) = shared(w, &kl);
    (short.len() > 5 && of_less >= 0.7 && of_both >= 0.4).then_some(of_both)
}

fn best(mut found: Vec<(f64, usize, &String)>, most: usize) -> Vec<String> {
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(b.2)));
    found.into_iter().take(most).map(|f| f.2.clone()).collect()
}

/// Other forms of `word` among the known ones, nearest first.
pub(crate) fn forms(word: &str, known: &Known) -> Vec<String> {
    let w = letters(word);
    if w.len() < FROM || w.iter().any(char::is_ascii_digit) {
        return Vec::new();
    }
    let from = roots(word);
    let found = known
        .iter()
        .filter(|(k, _)| *k != word && !k.contains(word))
        .filter_map(|(k, n)| Some((is_form(&w, &from, k)?, *n, k)))
        .collect();
    best(found, SPELLINGS)
}

/// What a word nobody wrote is taken for, the likeliest first.
pub(crate) fn nearest(word: &str, known: &Known) -> Vec<String> {
    let w = letters(word);
    if w.len() < FROM || w.iter().any(char::is_ascii_digit) {
        return Vec::new();
    }
    let max = match w.len() {
        ..=7 => 1,
        8..=12 => 2,
        _ => 3,
    };
    let slips: Vec<(f64, usize, &String)> = known
        .iter()
        .filter_map(|(k, n)| Some((-(edits(&w, &letters(k), max)? as f64), *n, k)))
        .collect();
    if let Some(top) = slips.iter().map(|x| x.0).reduce(f64::max) {
        // The first letter is seldom the wrong one.
        let first = |k: &String| k.chars().next().map(plain) == w.first().copied();
        let slips = slips
            .into_iter()
            .filter(|x| x.0 == top)
            .map(|(d, n, k)| (d + if first(k) { 0.5 } else { 0.0 }, n, k))
            .collect();
        return best(slips, SPELLINGS);
    }
    // Two words written as one.
    let cuts = word.char_indices().map(|x| x.0).skip(3);
    for at in cuts {
        let (a, b) = word.split_at(at);
        if b.chars().count() > 2 && known.contains_key(a) && known.contains_key(b) {
            return [" ", "-", "_"]
                .iter()
                .map(|x| format!("{a}{x}{b}"))
                .collect();
        }
    }
    let other = forms(word, known);
    if !other.is_empty() {
        return other;
    }
    // Still typing: the beginning of a longer word, with one slip in it.
    let begun: Vec<(f64, usize, &String)> = known
        .iter()
        .filter_map(|(k, n)| {
            let l = letters(k);
            let start = l.get(..w.len()).filter(|s| s[0] == w[0])?;
            edits(&w, start, 1)?;
            Some((-(l.len() as f64), *n, k))
        })
        .collect();
    if !begun.is_empty() {
        // Not all that begin so: the ones that most texts have.
        let mut begun = begun;
        begun.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.total_cmp(&a.0)).then(a.2.cmp(b.2)));
        return begun
            .into_iter()
            .take(SPELLINGS)
            .map(|x| x.2.clone())
            .collect();
    }
    let alike = known
        .iter()
        .map(|(k, n)| (shared(&w, &letters(k)).1, *n, k))
        .filter(|x| x.0 >= 0.5)
        .collect();
    best(alike, 2)
}

/// Fill in what the words of a query stand for. `count` says how many texts have a word; the
/// answer is that number for each.
pub(crate) fn understand(
    asked: &mut [Word],
    known: impl FnOnce() -> std::sync::Arc<Known>,
    count: impl Fn(&Word) -> usize,
) -> Vec<usize> {
    let mut found: Vec<usize> = asked.iter().map(&count).collect();
    let long = |w: &Word| w.text.chars().count() >= FROM;
    if !asked.iter().any(long) {
        return found;
    }
    let known = known();
    // One word written as two.
    for i in 1..asked.len() {
        let one = format!("{}{}", asked[i - 1].text, asked[i].text);
        if (found[i - 1] == 0 || found[i] == 0) && known.contains_key(&one) {
            for j in [i - 1, i] {
                asked[j].near = vec![one.clone()];
                found[j] = count(&asked[j]);
            }
        }
    }
    for (w, n) in asked.iter_mut().zip(&mut found) {
        if *n == 0 {
            w.near = nearest(&w.text, &known);
            *n = count(w);
        } else if w.near.is_empty() {
            // Written with and without its accents: the same word.
            let plain = letters(&w.text);
            w.near = known
                .keys()
                .filter(|k| !k.contains(&w.text) && letters(k) == plain)
                .cloned()
                .collect();
            if !w.near.is_empty() {
                *n = count(w);
            }
            w.forms = forms(&w.text, &known);
        }
    }
    found
}

/// How much a word says when `found` of `all` texts have it: nothing much when most do.
pub(crate) fn weight(found: usize, all: usize) -> f64 {
    let (n, all) = (found as f64, all.max(1) as f64);
    (1.0 + (all - n + 0.5) / (n + 0.5)).ln().max(0.02)
}

/// Lowercase words of a text.
pub(crate) fn words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.chars().count() > 1)
        .map(str::to_string)
        .collect()
}

/// A text to rank: parts with how much a word in them counts, the one to quote last.
pub struct Ranked<'a> {
    pub parts: &'a [(f64, &'a str)],
}

/// Rank texts that are no notes (the documentation) for `query`, best first: (index, score).
pub fn rank(texts: &[Ranked], query: &str) -> Vec<(usize, f64)> {
    let lower: Vec<Vec<(f64, String)>> = texts
        .iter()
        .map(|t| {
            let parts = t.parts.iter();
            parts.map(|(w, s)| (*w, s.to_lowercase())).collect()
        })
        .collect();
    let mut asked: Vec<Word> = in_order(query).iter().map(|w| Word::new(w)).collect();
    let has = |i: usize, w: &Word| lower[i].iter().any(|(_, s)| w.in_text(s).is_some());
    let known = || {
        let mut known = Known::new();
        for t in &lower {
            let all: BTreeSet<String> = t.iter().flat_map(|(_, s)| words(s)).collect();
            all.into_iter()
                .for_each(|w| *known.entry(w).or_default() += 1);
        }
        std::sync::Arc::new(known)
    };
    let found = understand(&mut asked, known, |w| {
        (0..lower.len()).filter(|i| has(*i, w)).count()
    });
    let says: Vec<f64> = found.iter().map(|n| weight(*n, lower.len())).collect();
    let all: f64 = says.iter().sum();
    let phrase = query.trim().to_lowercase();
    let mut out: Vec<(usize, f64)> = lower
        .iter()
        .enumerate()
        .filter_map(|(i, parts)| {
            let mut score = 0.0;
            let mut covered = 0.0;
            for (w, says) in asked.iter().zip(&says) {
                let mut sum = 0.0f64;
                for (much, s) in parts {
                    if let Some(x) = w.in_text(s) {
                        let n = s.matches(x).take(8).count() as f64;
                        // `the` inside of `other` is no word of the text.
                        let whole = if begins_a_word(s, x) { 1.0 } else { 0.3 };
                        sum += much * whole * (1.0 + n.ln());
                    } else if w.form_in(s).is_some() {
                        sum += much * 0.5;
                    }
                }
                if sum > 0.0 {
                    score += says * sum;
                    covered += says;
                }
            }
            if asked.len() > 1 && parts.iter().any(|(_, s)| s.contains(&phrase)) {
                score *= 1.5;
            }
            // A text with all the words beats one that repeats a single one.
            (covered > 0.0).then(|| (i, score * (covered / all).powi(2)))
        })
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    // What only shares a word that stands everywhere is no answer.
    let floor = out.first().map_or(0.0, |x| x.1) * 0.15;
    out.retain(|x| x.1 >= floor);
    out
}

/// `query` with every word that stands in none of `texts` as the nearest one that does, or
/// `None` when that changes nothing. For what is no note: chats.
pub fn mend(query: &str, texts: &[String]) -> Option<String> {
    let lower: Vec<String> = texts.iter().map(|t| t.to_lowercase()).collect();
    let mut asked: Vec<Word> = in_order(query).iter().map(|w| Word::new(w)).collect();
    let known = || {
        let mut known = Known::new();
        for t in &lower {
            words(t)
                .into_iter()
                .for_each(|w| *known.entry(w).or_default() += 1);
        }
        std::sync::Arc::new(known)
    };
    understand(&mut asked, known, |w| {
        lower.iter().filter(|t| w.in_text(t).is_some()).count()
    });
    let wrong = |w: &Word| !lower.iter().any(|t| t.contains(&w.text));
    if !asked.iter().any(|w| wrong(w) && !w.near.is_empty()) {
        return None;
    }
    let mut out: Vec<&str> = Vec::new();
    for w in &asked {
        let word = w.near.first().filter(|_| wrong(w)).unwrap_or(&w.text);
        if !out.contains(&word.as_str()) {
            out.push(word);
        }
    }
    Some(out.join(" "))
}

/// The words of a question, each once, as they were asked.
fn in_order(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_')
    {
        if w.chars().count() > 1 && !out.iter().any(|x| x == w) {
            out.push(w.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(w: &[&str]) -> Known {
        w.iter().map(|w| (w.to_string(), 1)).collect()
    }

    #[test]
    fn a_slip_finds_the_word_that_is_there() {
        let k = known(&["resep", "webhook", "reset", "certificate", "résumé"]);
        for (typed, meant) in [
            ("resepp", "resep"),
            ("wehbook", "webhook"),
            ("certifcate", "certificate"),
            ("resume", "résumé"),
        ] {
            assert_eq!(nearest(typed, &k)[0], meant);
        }
        // Half a word, and wrong already.
        assert_eq!(nearest("cetr", &k), ["certificate"]);
        assert!(nearest("rsp", &k).is_empty() && nearest("bicycle", &k).is_empty());
        assert!(
            nearest("2026", &known(&["2025"])).is_empty(),
            "a number is that number"
        );
    }

    #[test]
    fn a_word_is_taken_apart() {
        let k = known(&[
            "bayar", "simpan", "note", "jadwal", "web", "hook", "belanja", "kirim",
        ]);
        for (typed, meant) in [
            ("pembayaran", "bayar"),
            ("penyimpanan", "simpan"),
            ("notes", "note"),
            ("penjadwalan", "jadwal"),
            ("berbelanja", "belanja"),
            ("pengiriman", "kirim"),
            ("webhook", "web hook"),
        ] {
            assert_eq!(
                nearest(typed, &k).first().map(String::as_str),
                Some(meant),
                "{typed}"
            );
        }
        assert_eq!(
            mend("wehbook secret", &["The webhook has a secret".into()]).as_deref(),
            Some("webhook secret")
        );
        assert_eq!(mend("webhook", &["The webhook".into()]), None);
        // One word written as two.
        let mut asked = [Word::new("back"), Word::new("up")];
        let k = std::sync::Arc::new(known(&["backup"]));
        let n = understand(
            &mut asked,
            || k.clone(),
            |w| usize::from(w.in_text("the backup is made").is_some()),
        );
        assert_eq!(n, [1, 1]);
        assert_eq!(
            asked[1].near,
            Vec::<String>::new(),
            "`up` is there, inside of it"
        );
        assert_eq!(
            forms("kirim", &known(&["pengiriman", "kiri"]))[0],
            "pengiriman"
        );
        assert_eq!(forms("membayar", &known(&["pembayaran"])), ["pembayaran"]);
        assert!(forms("cat", &known(&["catalogue"])).is_empty());
        assert!(forms("plan", &known(&["explanation"])).is_empty());
    }

    #[test]
    fn the_word_that_says_something_decides() {
        let t = |h: &'static str, b: &'static str| [(4.0, h), (1.0, b)];
        let (a, b, c) = (
            t("Backups", "how to make the backup and how to keep the file"),
            t("Webhooks", "how the message goes to the phone"),
            t("Install", "how to get the server and the console"),
        );
        let all = [&a, &b, &c].map(|p| Ranked { parts: p });
        assert_eq!(rank(&all, "how do the webhooks go")[0].0, 1);
        assert_eq!(rank(&all, "bakcups")[0].0, 0);
        assert!(rank(&all, "zebra").is_empty());
    }
}
