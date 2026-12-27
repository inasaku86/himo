use crate::grammar::{language_for_path, GrammarLoader};
use crate::hash::hash_text;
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

    pub fn parse_language(&mut self, language: &str, source: &str) -> Result<ParsedFile> {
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

pub fn line_span(node: Node) -> (usize, usize) {
    let start = node.start_position().row + 1;
    let end_pos = node.end_position();
    let end = if end_pos.column == 0 && end_pos.row > node.start_position().row {
        end_pos.row
    } else {
        end_pos.row + 1
    };
    (start, end.max(start))
}

pub fn node_covers_line(node: Node, line: usize) -> bool {
    let (start, end) = line_span(node);
    start <= line && line <= end
}

pub fn node_text<'a>(node: Node, source: &'a str) -> Result<&'a str> {
    node.utf8_text(source.as_bytes())
        .map_err(|e| anyhow!("node text is not utf-8: {e}"))
}

pub fn hit_from_node(node: Node, source: &str) -> Result<NodeHit> {
    let text = node_text(node, source)?;
    let (start_line, end_line) = line_span(node);
    Ok(NodeHit {
        kind: node.kind().to_string(),
        hash: hash_text(text),
        start_line,
        end_line,
        start_byte: node.start_byte(),
        end_byte: node.end_byte(),
    })
}

pub fn walk_named<'a>(node: Node<'a>, out: &mut Vec<Node<'a>>) {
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
    Ok(hits)
}

pub fn find_kind_hash(parsed: &ParsedFile, kind: &str, hash: &str) -> Result<Vec<NodeHit>> {
    Ok(all_named_hits(parsed)?
        .into_iter()
        .filter(|h| h.kind == kind && h.hash == hash)
        .collect())
}

pub fn format_range(start: usize, end: usize) -> String {
    if start == end {
        format!("{start}")
    } else {
        format!("{start}-{end}")
    }
}
