//! The order the early list is kept in (`library`'s `early-pipelines.txt`):
//! the title pipelines a frame first asked for this run, in the order frames
//! asked for them, then those of earlier runs this run has not asked for yet,
//! in the order they were kept. Read as a set by the runs before this order
//! (`library::wanted_early`), and in order by the prewarming (`prewarm`): the
//! menu's pipelines first, then the world's first frames', so that what a
//! frame needs first is made first.

use std::collections::HashSet;

/// `this_run` (first uses, oldest first), then `before` (the file's order),
/// then whatever else `all` holds (sorted, so that a list is always written
/// the same way): every key of `all` once, and no other key.
pub(crate) fn first_use_order(this_run: &[String], before: &[String], all: &HashSet<String>) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::with_capacity(all.len());
    let mut out: Vec<String> = Vec::with_capacity(all.len());
    for key in this_run.iter().chain(before) {
        if all.contains(key) && seen.insert(key.as_str()) {
            out.push(key.clone());
        }
    }
    if out.len() < all.len() {
        let mut rest: Vec<&String> = all.iter().filter(|k| !seen.contains(k.as_str())).collect();
        rest.sort();
        out.extend(rest.into_iter().cloned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::first_use_order;
    use std::collections::HashSet;

    fn keys(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn this_runs_first_uses_lead_and_every_key_is_there_once() {
        let all: HashSet<String> = keys(&["a", "b", "c", "d", "e"]).into_iter().collect();
        let this_run = keys(&["d", "b", "d"]);
        let before = keys(&["a", "b", "c", "x"]);
        // "x" is no longer listed; "e" is new to the set but not used yet.
        assert_eq!(first_use_order(&this_run, &before, &all), keys(&["d", "b", "a", "c", "e"]));
    }

    #[test]
    fn with_no_first_uses_the_file_order_stays() {
        let before = keys(&["c", "a", "b"]);
        let all: HashSet<String> = before.iter().cloned().collect();
        assert_eq!(first_use_order(&[], &before, &all), before);
        assert!(first_use_order(&[], &[], &HashSet::new()).is_empty());
    }

    #[test]
    fn keys_outside_the_set_are_never_written() {
        let all: HashSet<String> = keys(&["k"]).into_iter().collect();
        assert_eq!(first_use_order(&keys(&["z", "k"]), &keys(&["y"]), &all), keys(&["k"]));
    }
}
