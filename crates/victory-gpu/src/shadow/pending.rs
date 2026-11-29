//! The ranges shaders of submissions not yet copied back may be writing
//! (`Shadow::pending`), with two indexes beside the list.
//!
//! The list was a plain `Vec` asked on every hot path by a linear pass:
//! `Shadow::writing` (each `GpuWrite` step of a list, thousands a frame, and
//! "dispatches declare the same ranges thousands of times") looked for its
//! range with `contains`, and every refresh asked whether any range overlaps
//! it (`nothing_new`, `update`), every merge under flights' writes collected,
//! sorted and joined the overlapping ones (`merge_under_writes`), each a pass
//! over all ranges of the copy (tens of thousands for the world's heap).
//!
//! Here a set answers `contains`, and the union of the ranges, sorted and with
//! those that overlap or touch joined (`cover`), answers the overlap questions
//! by binary search. The union holds exactly the bytes the ranges hold, so
//! every answer that depends on those bytes alone (whether a range overlaps,
//! the overlapping ranges cut to a range and joined, the gaps between them)
//! is the same as before. The list stays as it was, in the order declared,
//! for the answers that depend on the ranges one by one.
//!
//! An empty range `(a, a)` holds no bytes but did count as overlapping
//! `[from, to)` when `from < a < to` (`a < to && a > from`): while the list
//! holds one, every answer is made the old way, from the list.

use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct Pending {
    /// The ranges `(from, to)`, in the order declared, each once.
    list: Vec<(usize, usize)>,
    /// The same, for `contains`.
    set: HashSet<(usize, usize)>,
    /// The non-empty ranges, sorted, but for those added since it was last
    /// brought up to date (`tail`): the union is made again from it in one
    /// pass when ranges go, with no sort.
    sorted: Vec<(usize, usize)>,
    /// Non-empty ranges added since, in the order added.
    tail: Vec<(usize, usize)>,
    /// The union of the non-empty ranges: sorted, apart from one another (no
    /// two overlap or touch). Not current while `stale`.
    cover: Vec<(usize, usize)>,
    /// `cover` is to be made again from `sorted` before it is read.
    stale: bool,
    /// Empty ranges in `list`.
    empties: usize,
}

impl Pending {
    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.list.len()
    }

    pub(crate) fn contains(&self, range: &(usize, usize)) -> bool {
        self.set.contains(range)
    }

    /// The ranges in the order declared.
    #[allow(dead_code)]
    pub(crate) fn iter(&self) -> std::slice::Iter<'_, (usize, usize)> {
        self.list.iter()
    }

    /// Adds `range` (the caller has asked [`Pending::contains`] where it
    /// must be there once; a range already there is not added again).
    pub(crate) fn push(&mut self, range: (usize, usize)) {
        if !self.set.insert(range) {
            return;
        }
        self.list.push(range);
        if range.0 >= range.1 {
            self.empties += 1;
            return;
        }
        self.tail.push(range);
        if !self.stale {
            insert_joined(&mut self.cover, range);
        }
    }

    /// Keeps the ranges `keep` says yes to, in their order.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&(usize, usize)) -> bool) {
        let (set, empties) = (&mut self.set, &mut self.empties);
        let mut gone: Vec<(usize, usize)> = Vec::new();
        self.list.retain(|r| {
            let kept = keep(r);
            if !kept {
                set.remove(r);
                if r.0 >= r.1 {
                    *empties -= 1;
                } else {
                    gone.push(*r);
                }
            }
            kept
        });
        if gone.is_empty() {
            return;
        }
        // (Each range is there once: the set keeps it so.) Both in order:
        // one pass over `sorted`.
        gone.sort_unstable();
        let mut g = 0;
        self.sorted.retain(|r| {
            while g < gone.len() && gone[g] < *r {
                g += 1;
            }
            gone.get(g) != Some(r)
        });
        if !self.tail.is_empty() {
            self.tail.retain(|r| gone.binary_search(r).is_err());
        }
        self.stale = true;
    }

    /// `cover`, current.
    fn cover(&mut self) -> &[(usize, usize)] {
        if self.stale {
            self.settle_tail();
            self.cover.clear();
            self.cover.extend_from_slice(&self.sorted);
            join_sorted(&mut self.cover);
            self.stale = false;
        } else if self.tail.len() > 4096 {
            // (Kept from growing between copy-backs: the union is current.)
            self.settle_tail();
        }
        &self.cover
    }

    /// `tail` into `sorted`.
    fn settle_tail(&mut self) {
        if self.tail.is_empty() {
            return;
        }
        self.tail.sort_unstable();
        if self.sorted.last().is_none_or(|last| *last <= self.tail[0]) {
            self.sorted.append(&mut self.tail);
            return;
        }
        let old = std::mem::take(&mut self.sorted);
        let mut merged = Vec::with_capacity(old.len() + self.tail.len());
        let (mut i, mut j) = (0, 0);
        while i < old.len() && j < self.tail.len() {
            if old[i] <= self.tail[j] {
                merged.push(old[i]);
                i += 1;
            } else {
                merged.push(self.tail[j]);
                j += 1;
            }
        }
        merged.extend_from_slice(&old[i..]);
        merged.extend_from_slice(&self.tail[j..]);
        self.tail.clear();
        self.sorted = merged;
    }

    /// Whether a range overlaps `[from, to)` (`a < to && e > from`).
    pub(crate) fn any_overlap(&mut self, from: usize, to: usize) -> bool {
        if self.empties > 0 {
            return self.list.iter().any(|&(a, e)| a < to && e > from);
        }
        let cover = self.cover();
        let i = cover.partition_point(|c| c.1 <= from);
        cover.get(i).is_some_and(|c| c.0 < to)
    }

    /// The ranges that overlap `[from, to)`, uncut: for answers about the
    /// bytes of `[from, to)` outside them (`Shadow::update`'s gaps,
    /// `outside`). With no empty range, the ranges of the union that overlap
    /// it, in order.
    pub(crate) fn overlapping(&mut self, from: usize, to: usize) -> Vec<(usize, usize)> {
        if self.empties > 0 {
            return self.list.iter().copied().filter(|&(a, e)| a < to && e > from).collect();
        }
        let cover = self.cover();
        let i = cover.partition_point(|c| c.1 <= from);
        cover[i..].iter().take_while(|c| c.0 < to).copied().collect()
    }

    /// The ranges that overlap `[from, to)`, each cut to it, in the order
    /// declared (as many as overlap, uncombined).
    pub(crate) fn cut_each(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        self.list.iter().filter(|&&(a, e)| a < to && e > from).map(|&(a, e)| (a.max(from), e.min(to))).collect()
    }

    /// The ranges that overlap `[from, to)`, each cut to it, then sorted and
    /// those that overlap or touch joined: what `cut_each` then `joined` gave.
    pub(crate) fn cut_joined(&mut self, from: usize, to: usize) -> Vec<(usize, usize)> {
        if self.empties > 0 {
            let mut cut = self.cut_each(from, to);
            cut.sort();
            join_sorted(&mut cut);
            return cut;
        }
        let cover = self.cover();
        let i = cover.partition_point(|c| c.1 <= from);
        cover[i..].iter().take_while(|c| c.0 < to).map(|&(a, e)| (a.max(from), e.min(to))).collect()
    }

    /// `part`, offsets of the copy, without the ranges (each mapped to the
    /// copy's offsets by `inside`, which takes an address and a length and
    /// cuts to the copy): the pieces left, in order. The ranges are title
    /// addresses of the copy at `start`; `inside` must be monotone (it is
    /// `Shadow::inside`).
    pub(crate) fn without(
        &mut self, part: (usize, usize), start: usize, inside: impl Fn(usize, usize) -> (usize, usize),
    ) -> Vec<(usize, usize)> {
        let mut parts = vec![part];
        let subtract = |parts: Vec<(usize, usize)>, (a, e): (usize, usize)| {
            let mut rest = Vec::with_capacity(parts.len() + 1);
            for (from, to) in parts {
                if e <= from || a >= to {
                    rest.push((from, to));
                    continue;
                }
                if from < a {
                    rest.push((from, a));
                }
                if e < to {
                    rest.push((e, to));
                }
            }
            rest
        };
        // An empty part is taken out only by a range that holds it strictly
        // inside, which no range cut to the copy does ([`Shadow::inside`]
        // gives offsets in `[0, len]`, and an empty part lies at 0 or len,
        // or comes of an empty range, which makes `empties` count).
        if self.empties > 0 || part.0 >= part.1 {
            for &(a, e) in self.list.iter() {
                parts = subtract(parts, inside(a, e - a));
            }
            return parts;
        }
        let (lo, hi) = (start + part.0, start + part.1);
        let cover = self.cover();
        let i = cover.partition_point(|c| c.1 <= lo);
        for &(a, e) in cover[i..].iter().take_while(|c| c.0 < hi) {
            parts = subtract(parts, inside(a, e - a));
        }
        parts
    }
}

/// Joins, in place, the ranges of sorted `ranges` that overlap or touch.
fn join_sorted(ranges: &mut Vec<(usize, usize)>) {
    if ranges.len() < 2 {
        return;
    }
    let mut last = 0;
    for i in 1..ranges.len() {
        let (from, to) = ranges[i];
        if from <= ranges[last].1 {
            ranges[last].1 = ranges[last].1.max(to);
        } else {
            last += 1;
            ranges[last] = (from, to);
        }
    }
    ranges.truncate(last + 1);
}

/// Puts the non-empty `range` into `cover` (sorted, no two overlap or touch),
/// joined with those it overlaps or touches.
fn insert_joined(cover: &mut Vec<(usize, usize)>, (a, e): (usize, usize)) {
    // The first that ends at or after `a`, and the first that begins after `e`.
    let i = cover.partition_point(|c| c.1 < a);
    let j = cover.partition_point(|c| c.0 <= e);
    if i == j {
        cover.insert(i, (a, e));
        return;
    }
    let joined = (cover[i].0.min(a), cover[j - 1].1.max(e));
    cover[i] = joined;
    cover.drain(i + 1..j);
}

#[cfg(test)]
mod tests {
    use super::Pending;

    /// The old answers, from a plain list (`shadow.rs` before the index).
    mod old {
        pub fn any(list: &[(usize, usize)], from: usize, to: usize) -> bool {
            list.iter().any(|&(a, e)| a < to && e > from)
        }
        pub fn overlapping(list: &[(usize, usize)], from: usize, to: usize) -> Vec<(usize, usize)> {
            list.iter().copied().filter(|&(a, e)| a < to && e > from).collect()
        }
        pub fn cut(list: &[(usize, usize)], from: usize, to: usize) -> Vec<(usize, usize)> {
            list.iter().filter(|&&(a, e)| a < to && e > from).map(|&(a, e)| (a.max(from), e.min(to))).collect()
        }
        /// `shadow::joined`.
        pub fn joined(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
            if ranges.len() < 2 {
                return ranges;
            }
            ranges.sort();
            let mut last = 0;
            for i in 1..ranges.len() {
                let (from, to) = ranges[i];
                if from <= ranges[last].1 {
                    ranges[last].1 = ranges[last].1.max(to);
                } else {
                    last += 1;
                    ranges[last] = (from, to);
                }
            }
            ranges.truncate(last + 1);
            ranges
        }
        /// `Shadow::update`'s gaps of `[from, to)` around `busy`.
        pub fn gaps(from: usize, to: usize, mut busy: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
            busy.sort_unstable();
            let (mut at, mut out) = (from, Vec::new());
            for (a, e) in busy {
                if a > at {
                    out.push((at, a));
                }
                at = at.max(e);
            }
            if at < to {
                out.push((at, to));
            }
            out
        }
        /// `shadow::outside`.
        pub fn outside(from: usize, to: usize, mut skip: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
            skip.sort_unstable();
            let mut out = Vec::new();
            let mut at = from;
            for (a, b) in skip {
                if b <= at {
                    continue;
                }
                if a >= to {
                    break;
                }
                if a > at {
                    out.push((at, a));
                }
                at = at.max(b);
            }
            if at < to {
                out.push((at, to));
            }
            out
        }
        /// `Shadow::writing`'s parts: `part` without each range, as the
        /// copy's offsets.
        pub fn without(
            list: &[(usize, usize)], part: (usize, usize), inside: impl Fn(usize, usize) -> (usize, usize),
        ) -> Vec<(usize, usize)> {
            let mut parts = vec![part];
            for &(a, e) in list {
                let (a, e) = inside(a, e - a);
                let mut rest = Vec::with_capacity(parts.len() + 1);
                for (from, to) in parts {
                    if e <= from || a >= to {
                        rest.push((from, to));
                        continue;
                    }
                    if from < a {
                        rest.push((from, a));
                    }
                    if e < to {
                        rest.push((e, to));
                    }
                }
                parts = rest;
            }
            parts
        }
    }

    /// A small generator, so that the test needs no crate.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> usize {
            (self.next() % n.max(1)) as usize
        }
    }

    /// `Shadow::inside` of a copy of `[start, end)`.
    fn inside_of(start: usize, end: usize) -> impl Fn(usize, usize) -> (usize, usize) {
        move |address, len| {
            let from = address.clamp(start, end);
            (from - start, (address + len).clamp(from, end) - start)
        }
    }

    fn check(rounds: usize, seed: u64, with_empties: bool) {
        let mut rng = Rng(seed);
        let (start, end) = (0x10_000usize, 0x90_000usize);
        let inside = inside_of(start, end);
        let mut p = Pending::default();
        let mut list: Vec<(usize, usize)> = Vec::new();
        for round in 0..rounds {
            match rng.below(10) {
                // Declared: mostly new ranges, some again, some outside the copy.
                0..=4 => {
                    let range = if !list.is_empty() && rng.below(3) == 0 {
                        list[rng.below(list.len() as u64)]
                    } else {
                        let a = start - 0x2000 + rng.below((end - start + 0x4000) as u64);
                        let n = if with_empties && rng.below(20) == 0 { 0 } else { 1 + rng.below(0x3000) };
                        (a, a + n)
                    };
                    assert_eq!(p.contains(&range), list.contains(&range), "round {round}");
                    if !list.contains(&range) {
                        list.push(range);
                    }
                    p.push(range);
                }
                // Copied back: some ranges let go.
                5 => {
                    let free: Vec<(usize, usize)> = list.iter().copied().filter(|_| rng.below(3) == 0).collect();
                    list.retain(|r| !free.contains(r));
                    p.retain(|r| !free.contains(r));
                }
                _ => {}
            }
            assert_eq!(p.iter().copied().collect::<Vec<_>>(), list, "round {round}");
            assert_eq!(p.is_empty(), list.is_empty());
            for _ in 0..4 {
                let from = start - 0x1000 + rng.below((end - start + 0x2000) as u64);
                let to = from + rng.below(0x8000);
                assert_eq!(p.any_overlap(from, to), old::any(&list, from, to), "round {round} [{from:#x}, {to:#x})");
                assert_eq!(p.cut_each(from, to), old::cut(&list, from, to));
                assert_eq!(p.cut_joined(from, to), old::joined(old::cut(&list, from, to)), "round {round}");
                assert_eq!(
                    old::gaps(from, to, p.overlapping(from, to)),
                    old::gaps(from, to, old::overlapping(&list, from, to)),
                    "round {round}"
                );
                assert_eq!(
                    old::outside(from, to, p.overlapping(from, to)),
                    old::outside(from, to, old::overlapping(&list, from, to)),
                    "round {round}"
                );
                let part = inside(from, to - from);
                assert_eq!(p.without(part, start, &inside), old::without(&list, part, &inside), "round {round}");
            }
        }
    }

    #[test]
    fn answers_are_the_lists() {
        for seed in 1..=24 {
            check(1500, seed * 0x9e37_79b9_7f4a_7c15, false);
        }
    }

    #[test]
    fn answers_are_the_lists_with_empty_ranges() {
        for seed in 1..=24 {
            check(1500, seed * 0x2545_f491_4f6c_dd1d, true);
        }
    }

    #[test]
    fn answers_are_the_lists_over_long_runs() {
        // Past the tail's 4,096 ranges between copy-backs.
        check(20_000, 0x5851_f42d_4c95_7f2d, false);
    }

    #[test]
    fn touching_ranges_join_in_the_union() {
        let mut p = Pending::default();
        p.push((10, 20));
        p.push((30, 40));
        p.push((20, 30));
        assert_eq!(p.cut_joined(0, 100), vec![(10, 40)]);
        assert!(!p.any_overlap(40, 50));
        assert!(!p.any_overlap(0, 10));
        assert!(p.any_overlap(39, 40));
        p.retain(|r| *r != (20, 30));
        assert_eq!(p.cut_joined(0, 100), vec![(10, 20), (30, 40)]);
        assert!(!p.any_overlap(20, 30));
    }
}
