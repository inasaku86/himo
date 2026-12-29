use crate::grammar::{language_for_path, load_wasm_bytes};
use crate::hash::{hash_text, unify_newlines};
use anyhow::{anyhow, Result};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tree_sitter::wasmtime::Engine;
use tree_sitter::{Language, Node, Parser, Tree, WasmStore};

#[derive(Clone, Debug)]
pub struct NodeHit {
    pub kind: String,
    pub hash: String,
    /// Hash of the node's structural header, used when this node is a parent scope.
    pub scope_hash: String,
    pub start_line: usize,
    pub end_line: usize,
    pub start_byte: usize,
    pub end_byte: usize,
}

pub struct ParsedFile {
    pub source: String,
    pub tree: Tree,
    hits: OnceLock<Vec<NodeHit>>,
    index: OnceLock<HitIndex>,
    kind_hits: Mutex<HashMap<String, Vec<NodeHit>>>,
    scope_hits: Mutex<HashMap<String, Vec<NodeHit>>>,
}

struct HitIndex {
    by_kind_hash: HashMap<String, HashMap<String, Vec<usize>>>,
    by_kind_scope: HashMap<String, HashMap<String, Vec<usize>>>,
}

impl HitIndex {
    fn build(hits: &[NodeHit]) -> Self {
        let mut by_kind_hash: HashMap<String, HashMap<String, Vec<usize>>> = HashMap::new();
        let mut by_kind_scope: HashMap<String, HashMap<String, Vec<usize>>> = HashMap::new();
        for (idx, hit) in hits.iter().enumerate() {
            by_kind_hash
                .entry(hit.kind.clone())
                .or_default()
                .entry(hit.hash.clone())
                .or_default()
                .push(idx);
            by_kind_scope
                .entry(hit.kind.clone())
                .or_default()
                .entry(hit.scope_hash.clone())
                .or_default()
                .push(idx);
        }
        Self {
            by_kind_hash,
            by_kind_scope,
        }
    }

    fn lookup<'a>(
        map: &'a HashMap<String, HashMap<String, Vec<usize>>>,
        kind: &str,
        hash: &str,
    ) -> &'a [usize] {
        map.get(kind)
            .and_then(|by_hash| by_hash.get(hash))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

pub struct ParseSession {
    parser: Parser,
    languages: HashMap<String, Language>,
    _engine: Engine,
}

impl ParseSession {
    pub fn new() -> Result<Self> {
        let engine = Engine::default();
        let mut parser = Parser::new();
        let store = WasmStore::new(&engine).map_err(|e| anyhow!("wasm store: {e:?}"))?;
        parser
            .set_wasm_store(store)
            .map_err(|e| anyhow!("set wasm store: {e}"))?;
        Ok(Self {
            parser,
            languages: HashMap::new(),
            _engine: engine,
        })
    }

    fn language(&mut self, name: &str) -> Result<Language> {
        if let Some(lang) = self.languages.get(name) {
            return Ok(lang.clone());
        }
        let bytes = load_wasm_bytes(name)?;
        let mut store = self
            .parser
            .take_wasm_store()
            .ok_or_else(|| anyhow!("parser missing wasm store"))?;
        let loaded = store.load_language(name, &bytes);
        self.parser
            .set_wasm_store(store)
            .map_err(|e| anyhow!("set wasm store: {e}"))?;
        let lang = loaded
            .map_err(|e| anyhow!("load wasm grammar `{name}`: {} ({:?})", e.message, e.kind))?;
        self.languages.insert(name.to_string(), lang.clone());
        Ok(lang)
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
        let lang = self.language(language)?;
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
            hits: OnceLock::new(),
            index: OnceLock::new(),
            kind_hits: Mutex::new(HashMap::new()),
            scope_hits: Mutex::new(HashMap::new()),
        })
    }
}

thread_local! {
    static PARSE_SESSION: RefCell<Option<ParseSession>> = const { RefCell::new(None) };
}

pub fn parse_file(path: &str, source: &str) -> Result<Option<ParsedFile>> {
    PARSE_SESSION.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(ParseSession::new()?);
        }
        slot.as_mut()
            .expect("parse session initialized")
            .parse_path(path, source)
    })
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
    hit_from_node_opts(node, source, true, true)
}

fn hit_from_node_opts(
    node: Node,
    source: &str,
    hash_body: bool,
    hash_scope: bool,
) -> Result<NodeHit> {
    let (start_line, end_line) = line_span(node);
    let kind = node.kind();
    let hash = if hash_body {
        hash_node_text(kind, node_text(node, source)?)
    } else {
        String::new()
    };
    let scope_hash = if hash_scope {
        hash_text(&scope_header_from_node(node, source))
    } else {
        String::new()
    };
    Ok(NodeHit {
        kind: kind.to_string(),
        hash,
        scope_hash,
        start_line,
        end_line,
        start_byte: node.start_byte(),
        end_byte: node.end_byte(),
    })
}

/// Anonymous or body-only wrappers that should not be auto-selected as parent scopes.
/// Terraform/HCL `block` is intentionally omitted: it is the named parent (`module "backend"`).
pub fn is_scope_body_kind(kind: &str) -> bool {
    matches!(
        kind,
        "body"
            | "interface_body"
            | "class_body"
            | "statement_block"
            | "declaration_list"
            | "field_declaration_list"
            | "enum_body"
            | "block_node"
            | "object_type"
            | "block_mapping"
            | "compound_statement"
            | "suite"
            | "function_body"
    )
}

fn body_child(node: Node) -> Option<Node> {
    for i in 0..node.named_child_count() as u32 {
        if let Some(child) = node.named_child(i) {
            if is_scope_body_kind(child.kind()) {
                return Some(child);
            }
        }
    }
    None
}

fn normalize_scope_header(text: &str) -> String {
    unify_newlines(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn cut_header_delimiter(text: &str) -> &str {
    if let Some(idx) = text.find('{') {
        &text[..idx]
    } else {
        text
    }
}

/// Structural header of a scope node: text before the body child, `{`, or the first line.
pub fn scope_header_from_node(node: Node, source: &str) -> String {
    let full = node.utf8_text(source.as_bytes()).unwrap_or("");
    let prefix = if let Some(body) = body_child(node) {
        source
            .get(node.start_byte()..body.start_byte())
            .unwrap_or("")
    } else if full.contains('{') {
        cut_header_delimiter(full)
    } else if full.contains('\n') {
        full.lines().next().unwrap_or("")
    } else {
        full
    };
    let header = normalize_scope_header(cut_header_delimiter(prefix));
    if header.is_empty() {
        normalize_scope_header(full.lines().next().unwrap_or(full))
    } else {
        header
    }
}

pub fn scope_header_for_hit(parsed: &ParsedFile, hit: &NodeHit) -> String {
    find_node_by_span(
        parsed.tree.root_node(),
        hit.start_byte,
        hit.end_byte,
        &hit.kind,
    )
    .map(|node| scope_header_from_node(node, &parsed.source))
    .unwrap_or_else(|| {
        parsed
            .source
            .get(hit.start_byte..hit.end_byte)
            .map(|text| normalize_scope_header(text.lines().next().unwrap_or(text)))
            .unwrap_or_default()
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

/// True when `node`'s immediate parent has the same `kind()`.
///
/// Left/right-recursive chains (`union_type` > `union_type`,
/// `binary_expression` > `binary_expression`) form a contiguous same-kind
/// parent chain. Container nesting (`array_element_initializer` >
/// `array_creation_expression` > `array_element_initializer`) does not.
fn is_direct_parent_same_kind(node: Node) -> bool {
    node.parent()
        .is_some_and(|parent| parent.kind() == node.kind())
}

fn walk_named<'a>(node: Node<'a>, out: &mut Vec<Node<'a>>) {
    walk_named_filter(node, None, out);
}

fn walk_named_filter<'a>(node: Node<'a>, kind: Option<&str>, out: &mut Vec<Node<'a>>) {
    if node.is_named()
        && !is_direct_parent_same_kind(node)
        && kind.is_none_or(|want| node.kind() == want)
    {
        out.push(node);
    }
    for i in 0..node.named_child_count() as u32 {
        if let Some(child) = node.named_child(i) {
            walk_named_filter(child, kind, out);
        }
    }
}

fn collect_kind_hits(
    parsed: &ParsedFile,
    kind: &str,
    hash_body: bool,
    hash_scope: bool,
) -> Result<Vec<NodeHit>> {
    let mut nodes = Vec::new();
    walk_named_filter(parsed.tree.root_node(), Some(kind), &mut nodes);
    nodes
        .into_iter()
        .map(|n| hit_from_node_opts(n, &parsed.source, hash_body, hash_scope))
        .collect()
}

fn compute_named_hits(parsed: &ParsedFile) -> Result<Vec<NodeHit>> {
    let mut nodes = Vec::new();
    walk_named(parsed.tree.root_node(), &mut nodes);
    nodes
        .into_iter()
        .map(|n| hit_from_node(n, &parsed.source))
        .collect()
}

fn cached_hits(parsed: &ParsedFile) -> Result<&[NodeHit]> {
    if parsed.hits.get().is_none() {
        let hits = compute_named_hits(parsed)?;
        let _ = parsed.hits.set(hits);
    }
    Ok(parsed.hits.get().expect("named hits cached").as_slice())
}

fn cached_index(parsed: &ParsedFile) -> Result<&HitIndex> {
    let hits = cached_hits(parsed)?;
    if parsed.index.get().is_none() {
        let _ = parsed.index.set(HitIndex::build(hits));
    }
    Ok(parsed.index.get().expect("hit index cached"))
}

fn hits_at(parsed: &ParsedFile, indexes: &[usize]) -> Result<Vec<NodeHit>> {
    let hits = cached_hits(parsed)?;
    Ok(indexes.iter().map(|&idx| hits[idx].clone()).collect())
}

pub fn all_named_hits(parsed: &ParsedFile) -> Result<Vec<NodeHit>> {
    Ok(cached_hits(parsed)?.to_vec())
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
    // Direct-parent same-kind chains are already collapsed to the outermost
    // node in `all_named_hits`. Remaining same-kind hits on this line are
    // either siblings or container-nested (PHP arrays, JSON pairs, Markdown
    // list items). Keep the innermost remaining span so `himo link --kind`
    // binds the targeted inner node, and so YAML sibling nodes stay readable.
    let mut seen = std::collections::HashSet::new();
    hits.retain(|h| seen.insert((h.kind.clone(), h.start_line, h.end_line)));
    Ok(hits)
}

/// Count how many nodes in `parsed` share this hit's `(kind, hash)`.
pub fn kind_hash_matches(parsed: &ParsedFile, hit: &NodeHit) -> Result<usize> {
    Ok(find_kind_hash(parsed, &hit.kind, &hit.hash)?.len())
}

pub fn find_kind_hash(parsed: &ParsedFile, kind: &str, hash: &str) -> Result<Vec<NodeHit>> {
    if parsed.hits.get().is_some() {
        let index = cached_index(parsed)?;
        return hits_at(parsed, HitIndex::lookup(&index.by_kind_hash, kind, hash));
    }
    let mut cache = parsed
        .kind_hits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !cache.contains_key(kind) {
        cache.insert(
            kind.to_string(),
            collect_kind_hits(parsed, kind, true, false)?,
        );
    }
    Ok(cache
        .get(kind)
        .expect("kind hits cached")
        .iter()
        .filter(|hit| hit.hash == hash)
        .cloned()
        .collect())
}

/// Find nodes of `kind` whose structural header hash matches `scope_hash`.
pub fn find_kind_scope_hash(
    parsed: &ParsedFile,
    kind: &str,
    scope_hash: &str,
) -> Result<Vec<NodeHit>> {
    if parsed.hits.get().is_some() {
        let index = cached_index(parsed)?;
        return hits_at(
            parsed,
            HitIndex::lookup(&index.by_kind_scope, kind, scope_hash),
        );
    }
    let mut cache = parsed
        .scope_hits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !cache.contains_key(kind) {
        cache.insert(
            kind.to_string(),
            collect_kind_hits(parsed, kind, false, true)?,
        );
    }
    Ok(cache
        .get(kind)
        .expect("scope hits cached")
        .iter()
        .filter(|hit| hit.scope_hash == scope_hash)
        .cloned()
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

    fn init_test_grammars() {
        if std::env::var_os("HIMO_GRAMMAR_DIR").is_none() {
            std::env::set_var(
                "HIMO_GRAMMAR_DIR",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/grammars"),
            );
        }
        if std::env::var_os("HIMO_OFFLINE").is_none() {
            std::env::set_var("HIMO_OFFLINE", "1");
        }
    }

    #[test]
    fn enclosing_hits_keep_outermost_nested_union_type() {
        init_test_grammars();
        let source = "type Status = 'waiting' | 'starting' | 'in_game';\n";
        let parsed = parse_file("status.ts", source).unwrap().unwrap();
        let hits = enclosing_hits(&parsed, 1).unwrap();
        let union = hits
            .iter()
            .find(|hit| hit.kind == "union_type")
            .expect("union_type");
        assert_eq!(
            parsed.source.get(union.start_byte..union.end_byte),
            Some("'waiting' | 'starting' | 'in_game'")
        );
        assert_eq!(
            hits.iter().filter(|hit| hit.kind == "union_type").count(),
            1
        );

        let appended = "type Status = 'waiting' | 'starting' | 'in_game' | 'zzz';\n";
        let parsed_appended = parse_file("status.ts", appended).unwrap().unwrap();
        assert!(
            find_kind_hash(&parsed_appended, "union_type", &union.hash)
                .unwrap()
                .is_empty(),
            "the old full union surviving as an inner fragment must not count as a match"
        );
    }

    const PHP_NESTED_ARRAY: &str = "\
<?php
return [
    'glamo' => [
        'control' => [
            'max_reset_attempts' => 3,
            'other' => 1,
        ],
    ],
];
";

    #[test]
    fn php_nested_array_keeps_inner_and_outer_elements_distinct() {
        init_test_grammars();
        let parsed = parse_file("config.php", PHP_NESTED_ARRAY).unwrap().unwrap();
        let inner = enclosing_hits(&parsed, 5)
            .unwrap()
            .into_iter()
            .find(|hit| hit.kind == "array_element_initializer")
            .expect("inner array_element_initializer");
        assert_eq!(
            parsed.source.get(inner.start_byte..inner.end_byte),
            Some("'max_reset_attempts' => 3")
        );
        let other = enclosing_hits(&parsed, 6)
            .unwrap()
            .into_iter()
            .find(|hit| hit.kind == "array_element_initializer")
            .expect("sibling array_element_initializer");
        assert_eq!(
            parsed.source.get(other.start_byte..other.end_byte),
            Some("'other' => 1")
        );
        assert_ne!(inner.hash, other.hash);

        let outer = all_named_hits(&parsed)
            .unwrap()
            .into_iter()
            .find(|hit| {
                hit.kind == "array_element_initializer"
                    && parsed
                        .source
                        .get(hit.start_byte..hit.end_byte)
                        .is_some_and(|text| text.starts_with("'glamo'"))
            })
            .expect("outer glamo element");
        assert_ne!(inner.hash, outer.hash);
        assert_eq!(
            find_kind_hash(&parsed, "array_element_initializer", &inner.hash)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn json_nested_pair_and_markdown_nested_list_item_bind_inner_node() {
        init_test_grammars();
        let json = "{\n  \"glamo\": {\n    \"control\": {\n      \"max_reset_attempts\": 3\n    }\n  }\n}\n";
        let parsed = parse_file("config.json", json).unwrap().unwrap();
        let pair = enclosing_hits(&parsed, 4)
            .unwrap()
            .into_iter()
            .find(|hit| hit.kind == "pair")
            .expect("pair");
        assert_eq!(
            parsed.source.get(pair.start_byte..pair.end_byte),
            Some("\"max_reset_attempts\": 3")
        );

        let md = "- outer\n  - inner a\n  - inner b\n";
        let parsed = parse_file("list.md", md).unwrap().unwrap();
        let item = enclosing_hits(&parsed, 2)
            .unwrap()
            .into_iter()
            .find(|hit| hit.kind == "list_item")
            .expect("list_item");
        let text = parsed
            .source
            .get(item.start_byte..item.end_byte)
            .unwrap_or("");
        assert!(
            text.contains("inner a") && !text.contains("outer"),
            "inner list_item must not bind the outer item, got {text:?}"
        );
    }

    #[test]
    fn scope_header_ignores_unrelated_block_body_edits() {
        init_test_grammars();
        let before = "\
module \"backend\" {
  timeout = \"3600s\"
}
";
        let after = "\
module \"backend\" {
  timeout = \"3600s\"
  cpu_idle = true
}
";
        let parsed_before = parse_file("main.tf", before).unwrap().unwrap();
        let parsed_after = parse_file("main.tf", after).unwrap().unwrap();
        let block_before = all_named_hits(&parsed_before)
            .unwrap()
            .into_iter()
            .find(|hit| hit.kind == "block")
            .unwrap();
        let block_after = all_named_hits(&parsed_after)
            .unwrap()
            .into_iter()
            .find(|hit| hit.kind == "block")
            .unwrap();
        assert_eq!(
            scope_header_for_hit(&parsed_before, &block_before),
            "module \"backend\""
        );
        assert_eq!(block_before.scope_hash, block_after.scope_hash);
        assert_ne!(block_before.hash, block_after.hash);
    }

    #[test]
    fn interface_scope_header_uses_declaration_name() {
        init_test_grammars();
        let source = "\
export interface ScheduledGame {
  status: string;
}
";
        let parsed = parse_file("admin.ts", source).unwrap().unwrap();
        let decl = all_named_hits(&parsed)
            .unwrap()
            .into_iter()
            .find(|hit| hit.kind == "interface_declaration")
            .unwrap();
        assert_eq!(
            scope_header_for_hit(&parsed, &decl),
            "interface ScheduledGame"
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
