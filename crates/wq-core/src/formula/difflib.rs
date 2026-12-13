//! difflib.get_close_matches(word, possibilities, n=1, cutoff) as Python's difflib computes it: the formula compiler
//! suggests the name an unknown one is closest to, and the suggestion is part of the message.

use std::collections::HashMap;

/// The possibility most like word with a ratio of at least cutoff; of equal ratios the greatest string, as max() of
/// (ratio, possibility) picks it.
pub fn close_match<'a>(word: &str, possibilities: impl IntoIterator<Item = &'a str>, cutoff: f64) -> Option<&'a str> {
    let matcher = Matcher::new(word);
    let mut best: Option<(f64, &str)> = None;
    for x in possibilities {
        let a: Vec<char> = x.chars().collect();
        let length = a.len() + matcher.b.len();
        if ratio(a.len().min(matcher.b.len()), length) >= cutoff
            && ratio(matcher.quick_matches(&a), length) >= cutoff
            && ratio(matcher.matches(&a), length) >= cutoff
        {
            let score = ratio(matcher.matches(&a), length);
            if best.is_none_or(|(top, name)| score > top || (score == top && x > name)) {
                best = Some((score, x));
            }
        }
    }
    best.map(|(_, x)| x)
}

/// _calculate_ratio: 2 × matches / length, 1 for two empty sequences.
fn ratio(matches: usize, length: usize) -> f64 {
    if length == 0 {
        return 1.0;
    }
    #[allow(clippy::cast_precision_loss)] // names are far shorter than 2^52
    let (matches, length) = (matches as f64, length as f64);
    2.0 * matches / length
}

/// SequenceMatcher with word as its second sequence (isjunk None, autojunk on).
struct Matcher {
    b: Vec<char>,
    /// b2j: each element's indices in b, the popular ones of a b of 200 or more left out.
    b2j: HashMap<char, Vec<usize>>,
    /// fullbcount: each element's count in b.
    counts: HashMap<char, usize>,
}

impl Matcher {
    fn new(word: &str) -> Matcher {
        let b: Vec<char> = word.chars().collect();
        let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
        for (j, &c) in b.iter().enumerate() {
            b2j.entry(c).or_default().push(j);
        }
        let counts = b2j.iter().map(|(&c, at)| (c, at.len())).collect();
        if b.len() >= 200 {
            let most = b.len() / 100 + 1;
            b2j.retain(|_, at| at.len() <= most);
        }
        Matcher { b, b2j, counts }
    }

    /// quick_ratio's matches: elements a and b share, counted with their multiplicity.
    fn quick_matches(&self, a: &[char]) -> usize {
        let mut avail: HashMap<char, isize> = HashMap::new();
        let mut matches = 0;
        for &c in a {
            let left = *avail
                .entry(c)
                .or_insert_with(|| isize::try_from(self.counts.get(&c).copied().unwrap_or(0)).unwrap_or(isize::MAX));
            avail.insert(c, left - 1);
            if left > 0 {
                matches += 1;
            }
        }
        matches
    }

    /// ratio's matches: the sizes of get_matching_blocks, found longest first.
    fn matches(&self, a: &[char]) -> usize {
        let mut queue = vec![(0, a.len(), 0, self.b.len())];
        let mut total = 0;
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.longest(a, alo, ahi, blo, bhi);
            if k > 0 {
                total += k;
                if alo < i && blo < j {
                    queue.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    queue.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        total
    }

    /// find_longest_match: the longest block of a[alo..ahi] equal to one of b[blo..bhi], the earliest in a, then in b;
    /// grown over equal elements on each side (bjunk is empty without isjunk, so its junk loops never run).
    fn longest(&self, a: &[char], alo: usize, ahi: usize, blo: usize, bhi: usize) -> (usize, usize, usize) {
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for (i, c) in a.iter().enumerate().take(ahi).skip(alo) {
            let mut next: HashMap<usize, usize> = HashMap::new();
            for &j in self.b2j.get(c).map_or(&[][..], Vec::as_slice) {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let k = j
                    .checked_sub(1)
                    .and_then(|before| j2len.get(&before))
                    .copied()
                    .unwrap_or(0)
                    + 1;
                next.insert(j, k);
                if k > bestsize {
                    (besti, bestj, bestsize) = (i + 1 - k, j + 1 - k, k);
                }
            }
            j2len = next;
        }
        while besti > alo && bestj > blo && a[besti - 1] == self.b[bestj - 1] {
            (besti, bestj, bestsize) = (besti - 1, bestj - 1, bestsize + 1);
        }
        while besti + bestsize < ahi && bestj + bestsize < bhi && a[besti + bestsize] == self.b[bestj + bestsize] {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    }
}
