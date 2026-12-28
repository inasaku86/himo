use crate::grammar::{language_for_path, GrammarLoader};
use crate::hash::{hash_text, unify_newlines};
use anyhow::{anyhow, Result};
use tree_sitter::{Node, Parser, Tree, WasmStore};

#[derive(Clone, Debug)]
pub struct NodeHit {
    pub kind: String,
    pub hash: String,
    pub start_line: usize,
    pub end_line: usize,
    pub start_byte: usize,
    pub end_byte: usize,
}

pub struct ParsedFile {
    pub source: String,
    pub tree: Tree,
}

pub struct ParseSession {
    loader: GrammarLoader,
    parser: Parser,
}

impl ParseSession {
    pub fn new() -> Result<Self> {
        let loader = GrammarLoader::new()?;
        let mut parser = Parser::new();
        let store = WasmStore::new(loader.engine()).map_err(|e| anyhow!("wasm store: {e:?}"))?;
        parser
            .set_wasm_store(store)
            .map_err(|e| anyhow!("set wasm store: {e}"))?;
        Ok(Self { loader, parser })
    }

    pub fn parse_path(&mut self, path: &str, source: &str) -> Result<Option<ParsedFile>> {
        let Some(language) = language_for_path(path) else {
            return Ok(None);
        };
        match self.parse_language(language, source) {
            Ok(parsed) => Ok(Some(parsed)),
            Err(_) => Ok(None),
        }
    }

    fn parse_language(&mut self, language: &str, source: &str) -> Result<ParsedFile> {
        let lang = self.loader.language(language)?;
        self.parser
            .set_language(&lang)
            .map_err(|e| anyhow!("set language {language}: {e}"))?;
        let tree = self
            .parser
            .parse(source, None)
            .ok_or_else(|| anyhow!("parse failed for {language}"))?;
        Ok(ParsedFile {
            source: source.to_string(),
            tree,
        })
    }
}

pub fn parse_file(path: &str, source: &str) -> Result<Option<ParsedFile>> {
    ParseSession::new()?.parse_path(path, source)
}

fn line_span(node: Node) -> (usize, usize) {
    let start = node.start_position().row + 1;
    let end_pos = node.end_position();
    let end = if end_pos.column == 0 && end_pos.row > node.start_position().row {
        end_pos.row
    } else {
        end_pos.row + 1
    };
    (start, end.max(start))
}

fn node_text<'a>(node: Node, source: &'a str) -> Result<&'a str> {
    node.utf8_text(source.as_bytes())
        .map_err(|e| anyhow!("node text is not utf-8: {e}"))
}

fn hit_from_node(node: Node, source: &str) -> Result<NodeHit> {
    let text = node_text(node, source)?;
    let (start_line, end_line) = line_span(node);
    let kind = node.kind();
    Ok(NodeHit {
        kind: kind.to_string(),
        hash: hash_node_text(kind, text),
        start_line,
        end_line,
        start_byte: node.start_byte(),
        end_byte: node.end_byte(),
    })
}

fn hash_node_text(kind: &str, text: &str) -> String {
    if is_markdown_table_kind(kind) {
        hash_text(&normalize_markdown_table_text(kind, text))
    } else {
        hash_text(text)
    }
}

pub fn is_markdown_table_kind(kind: &str) -> bool {
    matches!(
        kind,
        "pipe_table"
            | "pipe_table_header"
            | "pipe_table_delimiter_row"
            | "pipe_table_row"
            | "pipe_table_cell"
            | "pipe_table_delimiter_cell"
            | "pipe_table_align_left"
            | "pipe_table_align_right"
    )
}

/// Collapse Markdown table alignment padding so column spacing and delimiter
/// dash counts do not change the hash. Alignment colons are preserved.
pub fn normalize_markdown_table_text(kind: &str, text: &str) -> String {
    let unified = unify_newlines(text);
    match kind {
        "pipe_table_cell" => trim_table_padding(&unified).to_string(),
        "pipe_table_delimiter_cell" => canonicalize_delimiter_cell(trim_table_padding(&unified)),
        "pipe_table_align_left" | "pipe_table_align_right" => unified.trim().to_string(),
        "pipe_table_delimiter_row" => unified
            .lines()
            .map(|line| normalize_table_row(line, true))
            .collect::<Vec<_>>()
            .join("\n"),
        "pipe_table" => {
            let lines: Vec<&str> = unified.lines().collect();
            lines
                .iter()
                .enumerate()
                .map(|(idx, line)| {
                    normalize_table_row(line, idx == 1 && looks_like_delimiter_row(line))
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        _ => unified
            .lines()
            .map(|line| normalize_table_row(line, false))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn trim_table_padding(text: &str) -> &str {
    text.trim_matches(|c| c == ' ' || c == '\t')
}

fn looks_like_delimiter_row(line: &str) -> bool {
    let (_, _, cells) = split_pipe_cells(trim_table_padding(line));
    !cells.is_empty() && cells.iter().all(|cell| is_delimiter_cell(cell))
}

fn is_delimiter_cell(cell: &str) -> bool {
    let trimmed = trim_table_padding(cell);
    let bytes = trimmed.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut i = 0;
    if bytes[0] == b':' {
        i += 1;
    }
    let dash_start = i;
    while i < bytes.len() && bytes[i] == b'-' {
        i += 1;
    }
    if i == dash_start {
        return false;
    }
    if i < bytes.len() && bytes[i] == b':' {
        i += 1;
    }
    i == bytes.len()
}

fn canonicalize_delimiter_cell(cell: &str) -> String {
    let trimmed = trim_table_padding(cell);
    if !is_delimiter_cell(trimmed) {
        return trimmed.to_string();
    }
    let left = trimmed.starts_with(':');
    let right = trimmed.ends_with(':');
    match (left, right) {
        (true, true) => ":---:".to_string(),
        (true, false) => ":---".to_string(),
        (false, true) => "---:".to_string(),
        (false, false) => "---".to_string(),
    }
}

fn normalize_table_row(line: &str, delimiter: bool) -> String {
    let trimmed = trim_table_padding(line);
    if trimmed.is_empty() {
        return String::new();
    }
    let (leading, trailing, cells) = split_pipe_cells(trimmed);
    let cells: Vec<String> = cells
        .into_iter()
        .map(|cell| {
            if delimiter {
                canonicalize_delimiter_cell(&cell)
            } else {
                trim_table_padding(&cell).to_string()
            }
        })
        .collect();
    let inner = cells.join(" | ");
    match (leading, trailing) {
        (true, true) => format!("| {inner} |"),
        (true, false) => format!("| {inner}"),
        (false, true) => format!("{inner} |"),
        (false, false) => inner,
    }
}

fn split_pipe_cells(line: &str) -> (bool, bool, Vec<String>) {
    let leading = line.starts_with('|');
    let trailing = line.ends_with('|') && !line.ends_with("\\|");
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    if leading {
        chars.next();
    }
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            current.push(ch);
            if let Some(next) = chars.next() {
                current.push(next);
            }
            continue;
        }
        if ch == '|' {
            cells.push(current);
            current = String::new();
            continue;
        }
        current.push(ch);
    }
    if trailing {
        if !current.is_empty() || cells.is_empty() {
            // Trailing pipe closes the last cell; leftover is padding after `|`.
            if !trim_table_padding(&current).is_empty() {
                cells.push(current);
            }
        }
    } else {
        cells.push(current);
    }
    (leading, trailing, cells)
}

fn walk_named<'a>(node: Node<'a>, out: &mut Vec<Node<'a>>) {
    if node.is_named() {
        out.push(node);
    }
    for i in 0..node.named_child_count() as u32 {
        if let Some(child) = node.named_child(i) {
            walk_named(child, out);
        }
    }
}

pub fn all_named_hits(parsed: &ParsedFile) -> Result<Vec<NodeHit>> {
    let mut nodes = Vec::new();
    walk_named(parsed.tree.root_node(), &mut nodes);
    nodes
        .into_iter()
        .map(|n| hit_from_node(n, &parsed.source))
        .collect()
}

pub fn enclosing_hits(parsed: &ParsedFile, line: usize) -> Result<Vec<NodeHit>> {
    let mut hits: Vec<NodeHit> = all_named_hits(parsed)?
        .into_iter()
        .filter(|h| h.start_line <= line && line <= h.end_line)
        .collect();
    hits.sort_by_key(|h| (h.end_byte - h.start_byte, h.start_byte));
    hits.dedup_by(|a, b| {
        a.kind == b.kind && a.start_byte == b.start_byte && a.end_byte == b.end_byte
    });
    // YAML and similar grammars often emit several nodes of the same kind on
    // one line (flow_node / plain_scalar for a key and a value). Keep the
    // innermost span so candidate lists stay readable.
    let mut seen = std::collections::HashSet::new();
    hits.retain(|h| seen.insert((h.kind.clone(), h.start_line, h.end_line)));
    Ok(hits)
}

/// Count how many nodes in `parsed` share this hit's `(kind, hash)`.
pub fn kind_hash_matches(parsed: &ParsedFile, hit: &NodeHit) -> Result<usize> {
    Ok(find_kind_hash(parsed, &hit.kind, &hit.hash)?.len())
}

pub fn find_kind_hash(parsed: &ParsedFile, kind: &str, hash: &str) -> Result<Vec<NodeHit>> {
    Ok(all_named_hits(parsed)?
        .into_iter()
        .filter(|h| h.kind == kind && h.hash == hash)
        .collect())
}

/// True when `inner` sits strictly inside `outer`'s byte range.
pub fn strictly_inside(outer: &NodeHit, inner: &NodeHit) -> bool {
    outer.start_byte <= inner.start_byte
        && inner.end_byte <= outer.end_byte
        && (outer.start_byte < inner.start_byte || inner.end_byte < outer.end_byte)
}

pub fn find_kind_hash_inside(
    parsed: &ParsedFile,
    kind: &str,
    hash: &str,
    scope: &NodeHit,
) -> Result<Vec<NodeHit>> {
    Ok(find_kind_hash(parsed, kind, hash)?
        .into_iter()
        .filter(|hit| strictly_inside(scope, hit))
        .collect())
}

fn find_node_by_span<'a>(
    node: tree_sitter::Node<'a>,
    start: usize,
    end: usize,
    kind: &str,
) -> Option<tree_sitter::Node<'a>> {
    if node.start_byte() == start && node.end_byte() == end && node.kind() == kind {
        return Some(node);
    }
    for i in 0..node.named_child_count() as u32 {
        if let Some(child) = node.named_child(i) {
            if child.start_byte() <= start && end <= child.end_byte() {
                if let Some(found) = find_node_by_span(child, start, end, kind) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// Named AST ancestors of `hit`, innermost parent first. The hit itself is omitted.
pub fn enclosing_ancestors(parsed: &ParsedFile, hit: &NodeHit) -> Result<Vec<NodeHit>> {
    let Some(mut node) = find_node_by_span(
        parsed.tree.root_node(),
        hit.start_byte,
        hit.end_byte,
        &hit.kind,
    ) else {
        return Ok(Vec::new());
    };
    let mut ancestors = Vec::new();
    while let Some(parent) = node.parent() {
        if parent.is_named() {
            ancestors.push(hit_from_node(parent, &parsed.source)?);
        }
        node = parent;
    }
    Ok(ancestors)
}

/// Innermost enclosing ancestor of `kind` around `hit`, if any.
pub fn enclosing_ancestor_of_kind(
    parsed: &ParsedFile,
    hit: &NodeHit,
    kind: &str,
) -> Result<Option<NodeHit>> {
    Ok(enclosing_ancestors(parsed, hit)?
        .into_iter()
        .find(|ancestor| ancestor.kind == kind))
}

pub fn format_range(start: usize, end: usize) -> String {
    if start == end {
        format!("{start}")
    } else {
        format!("{start}-{end}")
    }
}

/// Inclusive 1-based line overlap. Returns 0 when the spans are disjoint.
pub fn overlap_lines(a0: usize, a1: usize, b0: usize, b1: usize) -> usize {
    let start = a0.max(b0);
    let end = a1.min(b1);
    if end < start {
        0
    } else {
        end - start + 1
    }
}

/// Compact single-line preview of node or snippet text.
pub fn compact_preview(text: &str) -> String {
    const CAP: usize = 72;
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() > CAP {
        let truncated: String = line.chars().take(CAP.saturating_sub(1)).collect();
        format!("{truncated}…")
    } else {
        line.to_string()
    }
}

pub fn hit_preview(parsed: &ParsedFile, hit: &NodeHit) -> String {
    compact_preview(
        parsed
            .source
            .get(hit.start_byte..hit.end_byte)
            .unwrap_or(""),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::hash_text;

    #[test]
    fn table_padding_and_delimiter_dashes_normalize_equally() {
        let compact = "\
| Name | Value |
| --- | --- |
| foo | bar |
";
        let padded = "\
| Name     | Value  |
| -------- | ------ |
| foo      | bar    |
";
        let aligned = "\
| Name | Value |
| --- | :--- |
| foo | bar |
";
        assert_eq!(
            normalize_markdown_table_text("pipe_table", compact),
            normalize_markdown_table_text("pipe_table", padded)
        );
        assert_ne!(
            normalize_markdown_table_text("pipe_table", compact),
            normalize_markdown_table_text("pipe_table", aligned)
        );
        assert_eq!(
            hash_node_text("pipe_table", compact),
            hash_node_text("pipe_table", padded)
        );
        assert_ne!(
            hash_node_text("pipe_table", compact),
            hash_node_text("pipe_table", aligned)
        );
    }

    #[test]
    fn table_cell_content_change_is_not_normalized_away() {
        let before = "| foo | bar |";
        let after = "| foo | baz |";
        assert_ne!(
            hash_node_text("pipe_table_row", before),
            hash_node_text("pipe_table_row", after)
        );
        assert_eq!(
            hash_node_text("pipe_table_cell", "  foo  "),
            hash_node_text("pipe_table_cell", "foo")
        );
        assert_ne!(
            hash_node_text("pipe_table_cell", "foo"),
            hash_node_text("pipe_table_cell", "bar")
        );
    }

    #[test]
    fn non_table_nodes_keep_existing_hash() {
        let text = "- active\n- inactive\n";
        assert_eq!(hash_node_text("list", text), hash_text(text));
        assert_eq!(
            hash_node_text("enum_declaration", "enum Status { Active }\n"),
            hash_text("enum Status { Active }\n")
        );
    }

    #[test]
    fn delimiter_dash_count_is_ignored_but_colons_remain() {
        assert_eq!(
            canonicalize_delimiter_cell("-----"),
            canonicalize_delimiter_cell("---")
        );
        assert_eq!(canonicalize_delimiter_cell(":------"), ":---");
        assert_eq!(canonicalize_delimiter_cell("------:"), "---:");
        assert_eq!(canonicalize_delimiter_cell(":------:"), ":---:");
        assert_ne!(
            canonicalize_delimiter_cell(":---"),
            canonicalize_delimiter_cell("---:")
        );
    }
}
