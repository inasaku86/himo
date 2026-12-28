use crate::anchor::{locate_record, AnchorStatus};
use crate::git::{self, repo_relative, repo_root};
use crate::links::{self, LinkRecord};
use crate::parse::{all_named_hits, format_range, hit_preview, ParseSession, ParsedFile};
use anyhow::{anyhow, bail, Result};
use std::collections::BTreeSet;

pub fn run(file: &str, kind: Option<&str>) -> Result<()> {
    if let Some(kind) = kind {
        if kind.starts_with("lines:") {
            bail!("--kind must be a Tree-sitter node_kind, not `{kind}`");
        }
    }

    let repo = repo_root()?;
    let rel = repo_relative(&repo, file)?;
    let source =
        git::read_worktree(&repo, &rel)?.ok_or_else(|| anyhow!("file not found: {rel}"))?;
    let mut session = ParseSession::new()?;
    let Some(parsed) = session.parse_path(&rel, &source)? else {
        bail!("no Tree-sitter grammar available for {rel}; `himo unlinked` inspects AST nodes");
    };

    let records = links::load_links(&crate::links_path(&repo))?;
    let file_records: Vec<&LinkRecord> =
        records.iter().filter(|record| record.file == rel).collect();
    let kinds = select_kinds(&parsed, &file_records, kind)?;
    let covered = unmodified_spans(&file_records, &source, Some(&parsed))?;
    let hits = all_named_hits(&parsed)?;

    let mut rows = Vec::new();
    for hit in hits {
        if !kinds.contains(&hit.kind) {
            continue;
        }
        if covered
            .iter()
            .any(|(start, end)| *start <= hit.start_line && hit.end_line <= *end)
        {
            continue;
        }
        rows.push(hit);
    }
    rows.sort_by_key(|hit| {
        (
            hit.start_line,
            hit.end_line,
            hit.start_byte,
            hit.kind.clone(),
        )
    });
    rows.dedup_by(|a, b| {
        a.kind == b.kind && a.start_byte == b.start_byte && a.end_byte == b.end_byte
    });

    for hit in rows {
        println!(
            "{rel}:{}  {}  {}",
            format_range(hit.start_line, hit.end_line),
            hit.kind,
            hit_preview(&parsed, &hit)
        );
    }
    Ok(())
}

fn select_kinds(
    parsed: &ParsedFile,
    file_records: &[&LinkRecord],
    kind: Option<&str>,
) -> Result<BTreeSet<String>> {
    if let Some(kind) = kind {
        let mut kinds = BTreeSet::new();
        kinds.insert(kind.to_string());
        return Ok(kinds);
    }

    let inferred: BTreeSet<String> = file_records
        .iter()
        .filter(|record| record.is_lines_fallback().is_none())
        .map(|record| record.node_kind.clone())
        .collect();
    if !inferred.is_empty() {
        return Ok(inferred);
    }

    let found: BTreeSet<String> = all_named_hits(parsed)?
        .into_iter()
        .map(|hit| hit.kind)
        .collect();
    let listed = if found.is_empty() {
        "(none)".to_string()
    } else {
        found.into_iter().collect::<Vec<_>>().join(", ")
    };
    bail!(
        "no AST records in `links` for this file; pass --kind <node_kind>. kinds in file: {listed}"
    );
}

fn unmodified_spans(
    records: &[&LinkRecord],
    source: &str,
    parsed: Option<&ParsedFile>,
) -> Result<Vec<(usize, usize)>> {
    let mut spans = Vec::new();
    for record in records {
        if let AnchorStatus::Unmodified {
            start_line,
            end_line,
        } = locate_record(record, source, parsed)?
        {
            spans.push((start_line, end_line));
        }
    }
    Ok(spans)
}
