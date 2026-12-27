use crate::hash::hash_normalized;

/// Split source into normalized lines (CRLF handled, trailing spaces trimmed).
pub fn normalized_lines(source: &str) -> Vec<String> {
    let unified = source.replace("\r\n", "\n").replace('\r', "\n");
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

pub fn window_text(lines: &[String], start: usize, n: usize) -> Option<String> {
    if n == 0 || start + n > lines.len() {
        return None;
    }
    Some(lines[start..start + n].join("\n"))
}

pub fn window_hash(lines: &[String], start: usize, n: usize) -> Option<String> {
    window_text(lines, start, n).map(|text| hash_normalized(&text))
}

/// Sliding-window search: O(L) windows over a file of L lines.
pub fn find_windows(source: &str, n: usize, hash: &str) -> Vec<(usize, usize)> {
    let lines = normalized_lines(source);
    if n == 0 || lines.len() < n {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for start in 0..=lines.len() - n {
        if window_hash(&lines, start, n).as_deref() == Some(hash) {
            hits.push((start + 1, start + n));
        }
    }
    hits
}

pub fn hash_window_at(source: &str, start_line: usize, n: usize) -> Option<String> {
    if start_line == 0 {
        return None;
    }
    let lines = normalized_lines(source);
    window_hash(&lines, start_line - 1, n)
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
}
