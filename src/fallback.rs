use crate::hash::{hash_normalized, unify_newlines};
use std::cell::RefCell;
use std::collections::HashMap;

/// Split source into normalized lines (CRLF handled, trailing spaces trimmed).
pub fn normalized_lines(source: &str) -> Vec<String> {
    let unified = unify_newlines(source);
    let mut lines: Vec<String> = unified
        .split('\n')
        .map(|line| line.trim_end_matches(' ').to_string())
        .collect();
    if source.ends_with('\n') || source.ends_with('\r') {
        // split keeps a trailing empty line for a final newline; drop it so
        // line counts match typical 1-based file line numbers.
        if lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
    }
    lines
}

fn window_text(lines: &[String], start: usize, n: usize) -> Option<String> {
    if n == 0 || start + n > lines.len() {
        return None;
    }
    Some(lines[start..start + n].join("\n"))
}

fn window_hash(lines: &[String], start: usize, n: usize) -> Option<String> {
    window_text(lines, start, n).map(|text| hash_normalized(&text))
}

struct WindowCache {
    source: String,
    lines: Vec<String>,
    maps: HashMap<usize, HashMap<String, Vec<(usize, usize)>>>,
}

impl WindowCache {
    fn new(source: &str) -> Self {
        Self {
            source: source.to_string(),
            lines: normalized_lines(source),
            maps: HashMap::new(),
        }
    }

    fn windows_for(&mut self, n: usize) -> &HashMap<String, Vec<(usize, usize)>> {
        self.maps.entry(n).or_insert_with(|| {
            let mut map: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
            if n == 0 || self.lines.len() < n {
                return map;
            }
            for start in 0..=self.lines.len() - n {
                if let Some(hash) = window_hash(&self.lines, start, n) {
                    map.entry(hash).or_default().push((start + 1, start + n));
                }
            }
            map
        })
    }
}

thread_local! {
    static WINDOW_CACHE: RefCell<Option<WindowCache>> = const { RefCell::new(None) };
}

fn with_cache<T>(source: &str, f: impl FnOnce(&mut WindowCache) -> T) -> T {
    WINDOW_CACHE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let needs_rebuild = slot.as_ref().is_none_or(|cache| cache.source != source);
        if needs_rebuild {
            *slot = Some(WindowCache::new(source));
        }
        f(slot.as_mut().expect("window cache"))
    })
}

/// Sliding-window search: O(L) windows over a file of L lines.
pub fn find_windows(source: &str, n: usize, hash: &str) -> Vec<(usize, usize)> {
    with_cache(source, |cache| {
        cache.windows_for(n).get(hash).cloned().unwrap_or_default()
    })
}

pub fn hash_window_at(source: &str, start_line: usize, n: usize) -> Option<String> {
    if start_line == 0 {
        return None;
    }
    with_cache(source, |cache| window_hash(&cache.lines, start_line - 1, n))
}

pub fn count_windows(source: &str, n: usize, hash: &str) -> usize {
    find_windows(source, n, hash).len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::hash_text;

    #[test]
    fn sliding_window_finds_unique_block() {
        let src = "alpha\nbravo\ncharlie\nbravo\ncharlie\n";
        let h = hash_text("bravo\ncharlie");
        let hits = find_windows(src, 2, &h);
        assert_eq!(hits, vec![(2, 3), (4, 5)]);
    }

    #[test]
    fn hash_window_matches_hash_text() {
        let src = "one  \r\ntwo\nthree\n";
        let h = hash_window_at(src, 1, 2).unwrap();
        assert_eq!(h, hash_text("one\ntwo"));
    }

    #[test]
    fn repeated_window_lookups_reuse_cached_scan() {
        let src = "alpha\nbravo\ncharlie\nbravo\n";
        let h = hash_text("bravo");
        assert_eq!(find_windows(src, 1, &h), vec![(2, 2), (4, 4)]);
        assert_eq!(find_windows(src, 1, &h), vec![(2, 2), (4, 4)]);
        assert_eq!(count_windows(src, 1, &h), 2);
    }
}
