use crate::anchor::{format_location, locate_record, locate_unique_hit, AnchorStatus};
use crate::fallback;
use crate::git::{
    diff_from, map_span, parse_hunks, read_worktree, recent_commits, rename_map, resolve_rename,
    show_blob, show_head,
};
use crate::links::{self, LinkRecord};
use crate::parse::{self, format_range, hit_preview};
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const SNIPPET_LINE_CAP: usize = 12;
const HISTORY_LIMIT: usize = 20;

pub struct Resolved<'a> {
    pub record: &'a LinkRecord,
    pub status: AnchorStatus,
    pub renamed_to: Option<String>,
}

struct Baseline {
    source: String,
    rev: Option<String>,
}

pub fn resolve_files<'a>(
    repo: &Path,
    records: &'a [LinkRecord],
    files: &BTreeSet<String>,
    parallel: bool,
) -> Result<Vec<Resolved<'a>>> {
    let renames = rename_map(repo, None).unwrap_or_default();
    let resolve_one = |file: &String| -> Result<Vec<Resolved<'a>>> {
        let recs: Vec<&LinkRecord> = records.iter().filter(|r| r.file == *file).collect();
        let Some(source) = read_worktree(repo, file)? else {
            let renamed_to = resolve_rename(&renames, file).map(str::to_string);
            return Ok(recs
                .into_iter()
                .map(|record| Resolved {
                    record,
                    status: AnchorStatus::changed(),
                    renamed_to: renamed_to.clone(),
                })
                .collect());
        };
        let needs_ast = recs.iter().any(|r| r.is_lines_fallback().is_none());
        let parsed = if needs_ast {
            parse::parse_file(file, &source)?
        } else {
            None
        };
        let mut statuses = Vec::new();
        let mut any_changed = false;
        for record in &recs {
            let status = locate_record(record, &source, parsed.as_ref())?;
            any_changed |= status.is_changed();
            statuses.push(status);
        }
        let mapped = if any_changed {
            map_changed_file(repo, file, &recs, &statuses)?
        } else {
            vec![None; recs.len()]
        };
        Ok(recs
            .into_iter()
            .zip(statuses)
            .zip(mapped)
            .map(|((record, mut status), span)| {
                if let (true, Some((start_line, end_line))) = (status.is_changed(), span) {
                    status = AnchorStatus::Changed {
                        start_line: Some(start_line),
                        end_line: Some(end_line),
                    };
                }
                Resolved {
                    record,
                    status,
                    renamed_to: None,
                }
            })
            .collect())
    };

    let nested: Vec<Result<Vec<Resolved<'a>>>> = if parallel {
        files.par_iter().map(resolve_one).collect()
    } else {
        files.iter().map(resolve_one).collect()
    };
    let mut all = Vec::new();
    for chunk in nested {
        all.extend(chunk?);
    }
    Ok(all)
}

fn map_changed_file(
    repo: &Path,
    file: &str,
    records: &[&LinkRecord],
    statuses: &[AnchorStatus],
) -> Result<Vec<Option<(usize, usize)>>> {
    let mut mapped = Vec::with_capacity(records.len());
    for (record, status) in records.iter().zip(statuses) {
        if !status.is_changed() {
            mapped.push(None);
            continue;
        }
        mapped.push(map_changed_record(repo, file, record)?);
    }
    Ok(mapped)
}

fn map_changed_record(
    repo: &Path,
    file: &str,
    record: &LinkRecord,
) -> Result<Option<(usize, usize)>> {
    let Some(baseline) = find_baseline(repo, record)? else {
        return Ok(None);
    };
    let hunks = match diff_from(repo, baseline.rev.as_deref(), file) {
        Ok(diff) => parse_hunks(&diff),
        Err(_) => return Ok(None),
    };
    map_changed_span(record, &baseline.source, &hunks)
}

fn map_changed_span(
    record: &LinkRecord,
    baseline_src: &str,
    hunks: &[crate::git::Hunk],
) -> Result<Option<(usize, usize)>> {
    if let Some(n) = record.is_lines_fallback() {
        let hits = fallback::find_windows(baseline_src, n, &record.hash);
        let Some(&(start, end)) = hits.first() else {
            return Ok(None);
        };
        return Ok(map_span(start, end, hunks));
    }
    let Some(parsed) = parse::parse_file(&record.file, baseline_src)? else {
        return Ok(None);
    };
    let Some(old) = locate_unique_hit(record, &parsed)? else {
        return Ok(None);
    };
    Ok(map_span(old.start_line, old.end_line, hunks))
}

fn find_baseline(repo: &Path, record: &LinkRecord) -> Result<Option<Baseline>> {
    let mut session = parse::ParseSession::new()?;
    let head_src = show_head(repo, &record.file)?;
    if let Some(head_src) = head_src.as_ref() {
        if source_has_hash(&mut session, &record.file, head_src, record)? {
            return Ok(Some(Baseline {
                source: head_src.clone(),
                rev: None,
            }));
        }
    }
    for commit in recent_commits(repo, &record.file, HISTORY_LIMIT)? {
        let Some(source) = show_blob(repo, &commit, &record.file)? else {
            continue;
        };
        if head_src.as_ref() == Some(&source) {
            continue;
        }
        if source_has_hash(&mut session, &record.file, &source, record)? {
            return Ok(Some(Baseline {
                source,
                rev: Some(commit),
            }));
        }
    }
    Ok(None)
}

fn source_has_hash(
    session: &mut parse::ParseSession,
    file: &str,
    source: &str,
    record: &LinkRecord,
) -> Result<bool> {
    if let Some(n) = record.is_lines_fallback() {
        return Ok(!fallback::find_windows(source, n, &record.hash).is_empty());
    }
    let Some(parsed) = session.parse_path(file, source)? else {
        return Ok(false);
    };
    Ok(!locate_record(record, source, Some(&parsed))?.is_changed())
}

pub fn group_by_tag<'a>(resolved: Vec<Resolved<'a>>) -> BTreeMap<&'a str, Vec<Resolved<'a>>> {
    let mut by_tag: BTreeMap<&str, Vec<Resolved<'a>>> = BTreeMap::new();
    for item in resolved {
        by_tag
            .entry(item.record.tag.as_str())
            .or_default()
            .push(item);
    }
    by_tag
}

pub fn print_tag_block(
    tag: &str,
    mut items: Vec<Resolved<'_>>,
    repo: Option<&Path>,
    verbose: bool,
) {
    items.sort_by(|a, b| {
        a.record
            .file
            .cmp(&b.record.file)
            .then(a.record.hash.cmp(&b.record.hash))
    });
    println!("[{tag}]");
    let width = items
        .iter()
        .map(|i| format_location(&i.record.file, &i.status).len())
        .max()
        .unwrap_or(0);
    for item in items {
        let loc = format_location(&item.record.file, &item.status);
        let label = item.status.label();
        if let Some(new_path) = &item.renamed_to {
            println!("  {loc:<width$}  {label} (renamed to {new_path})");
        } else {
            println!("  {loc:<width$}  {label}");
        }
        if verbose && item.status.is_changed() {
            if let Some(repo) = repo {
                print_changed_snippet(repo, item.record, &item.status);
            }
        }
    }
}

pub fn print_tags<'a>(
    resolved: Vec<Resolved<'a>>,
    tags: Option<&BTreeSet<&str>>,
    repo: Option<&Path>,
    verbose: bool,
) {
    for (tag, items) in group_by_tag(resolved) {
        if tags.is_some_and(|keep| !keep.contains(tag)) {
            continue;
        }
        print_tag_block(tag, items, repo, verbose);
    }
}

fn print_changed_snippet(repo: &Path, record: &LinkRecord, status: &AnchorStatus) {
    let before = head_anchor_text(repo, record).ok().flatten();
    let after = worktree_anchor_text(repo, record, status).ok().flatten();
    if let Some(text) = before {
        println!("    before:");
        print_indented_snippet(&text);
    }
    if let Some(text) = after {
        println!("    after:");
        print_indented_snippet(&text);
    }
    if show_head(repo, &record.file).ok().flatten().is_none() {
        print_unclaimed_candidates(repo, record);
    }
}

const CANDIDATE_CAP: usize = 5;

fn print_unclaimed_candidates(repo: &Path, record: &LinkRecord) {
    if record.is_lines_fallback().is_some() {
        return;
    }
    let Ok(Some(source)) = read_worktree(repo, &record.file) else {
        return;
    };
    let Ok(Some(parsed)) = parse::parse_file(&record.file, &source) else {
        return;
    };
    let Ok(records) = links::load_links(&crate::links_path(repo)) else {
        return;
    };
    let mut claimed = Vec::new();
    for other in records.iter().filter(|other| other.file == record.file) {
        if matches!(
            locate_record(other, &source, Some(&parsed)),
            Ok(AnchorStatus::Unmodified { .. })
        ) {
            claimed.push(other);
        }
    }
    let claimed_hits: Vec<_> = claimed
        .iter()
        .filter_map(|other| locate_unique_hit(other, &parsed).ok().flatten())
        .collect();
    let Ok(hits) = parse::all_named_hits(&parsed) else {
        return;
    };
    let mut candidates: Vec<_> = hits
        .into_iter()
        .filter(|hit| hit.kind == record.node_kind)
        .filter(|hit| {
            !claimed_hits.iter().any(|claimed_hit| {
                claimed_hit.start_byte == hit.start_byte && claimed_hit.end_byte == hit.end_byte
            })
        })
        .collect();
    if candidates.is_empty() {
        return;
    }
    candidates.sort_by_key(|hit| (hit.start_line, hit.end_line, hit.start_byte));
    println!("    candidates:");
    let shown = candidates.len().min(CANDIDATE_CAP);
    for hit in candidates.iter().take(shown) {
        println!(
            "      {}:{}  {}",
            record.file,
            format_range(hit.start_line, hit.end_line),
            hit_preview(&parsed, hit)
        );
    }
    if candidates.len() > CANDIDATE_CAP {
        println!("      ... ({} more)", candidates.len() - CANDIDATE_CAP);
    }
}

fn print_indented_snippet(text: &str) {
    let trimmed = text.trim_end_matches(['\n', '\r']);
    let lines: Vec<&str> = trimmed.lines().collect();
    let shown = lines.len().min(SNIPPET_LINE_CAP);
    for line in lines.iter().take(shown) {
        println!("      {line}");
    }
    if lines.len() > SNIPPET_LINE_CAP {
        println!(
            "      ... (truncated, {} more lines)",
            lines.len() - SNIPPET_LINE_CAP
        );
    }
}

fn head_anchor_text(repo: &Path, record: &LinkRecord) -> Result<Option<String>> {
    let Some(baseline) = find_baseline(repo, record)? else {
        return Ok(None);
    };
    let head_src = baseline.source;
    if let Some(n) = record.is_lines_fallback() {
        let hits = fallback::find_windows(&head_src, n, &record.hash);
        let Some(&(start, end)) = hits.first() else {
            return Ok(None);
        };
        return Ok(Some(slice_lines(&head_src, start, end)));
    }
    let Some(parsed) = parse::parse_file(&record.file, &head_src)? else {
        return Ok(None);
    };
    let Some(old) = locate_unique_hit(record, &parsed)? else {
        return Ok(None);
    };
    Ok(Some(slice_bytes(&head_src, old.start_byte, old.end_byte)))
}

fn worktree_anchor_text(
    repo: &Path,
    record: &LinkRecord,
    status: &AnchorStatus,
) -> Result<Option<String>> {
    let Some(source) = read_worktree(repo, &record.file)? else {
        return Ok(None);
    };
    let AnchorStatus::Changed {
        start_line: Some(start),
        end_line: Some(end),
    } = status
    else {
        return Ok(None);
    };
    if record.is_lines_fallback().is_some() {
        return Ok(Some(slice_lines(&source, *start, *end)));
    }
    let Some(parsed) = parse::parse_file(&record.file, &source)? else {
        return Ok(Some(slice_lines(&source, *start, *end)));
    };
    let hits = parse::all_named_hits(&parsed)?;
    let mut same_kind: Vec<_> = hits
        .into_iter()
        .filter(|hit| hit.kind == record.node_kind)
        .filter(|hit| overlap_lines(hit.start_line, hit.end_line, *start, *end) > 0)
        .collect();
    same_kind.sort_by_key(|hit| {
        let overlap = overlap_lines(hit.start_line, hit.end_line, *start, *end);
        let span = hit.end_line.saturating_sub(hit.start_line);
        let mapped = end.saturating_sub(*start);
        (
            std::cmp::Reverse(overlap),
            span.abs_diff(mapped),
            hit.end_byte - hit.start_byte,
        )
    });
    if let Some(hit) = same_kind.first() {
        return Ok(Some(slice_bytes(&source, hit.start_byte, hit.end_byte)));
    }
    Ok(Some(slice_lines(&source, *start, *end)))
}

fn slice_lines(source: &str, start: usize, end: usize) -> String {
    let lines: Vec<&str> = source.lines().collect();
    if start == 0 || start > lines.len() {
        return String::new();
    }
    let end = end.min(lines.len()).max(start);
    lines[start - 1..end].join("\n")
}

fn slice_bytes(source: &str, start: usize, end: usize) -> String {
    source.get(start..end).unwrap_or("").to_string()
}

fn overlap_lines(a0: usize, a1: usize, b0: usize, b1: usize) -> usize {
    let start = a0.max(b0);
    let end = a1.min(b1);
    if end < start {
        0
    } else {
        end - start + 1
    }
}
