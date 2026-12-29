use crate::anchor::{format_location, locate_record, locate_unique_hit, AnchorStatus};
use crate::baseline::{find_baseline, source_has_hash_in_session, Baseline, HISTORY_LIMIT};
use crate::claim::{hit_matches_claimed_span, unique_unmodified_hits};
use crate::fallback;
use crate::git::{
    diff_from, map_span, parse_hunks, read_worktree, recent_commits, rename_map, resolve_rename,
    show_blob, show_head, Hunk,
};
use crate::links::{self, LinkRecord};
use crate::parse::{
    self, enclosing_ancestor_of_kind, find_kind_scope_hash, format_range, hit_preview,
    overlap_lines, scope_header_for_hit, ParseSession, ParsedFile,
};
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

const SNIPPET_LINE_CAP: usize = 12;

pub struct Resolved<'a> {
    pub record: &'a LinkRecord,
    pub status: AnchorStatus,
    pub renamed_to: Option<String>,
}

pub fn resolve_files<'a>(
    repo: &Path,
    records: &'a [LinkRecord],
    files: &BTreeSet<String>,
    parallel: bool,
) -> Result<Vec<Resolved<'a>>> {
    let renames = rename_map(repo, None).unwrap_or_default();
    let resolve_one = |file: &String| resolve_one_file(repo, records, file, &renames);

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

fn resolve_one_file<'a>(
    repo: &Path,
    records: &'a [LinkRecord],
    file: &str,
    renames: &std::collections::HashMap<String, String>,
) -> Result<Vec<Resolved<'a>>> {
    let recs: Vec<&LinkRecord> = records.iter().filter(|r| r.file == file).collect();
    let Some(source) = read_worktree(repo, file)? else {
        let renamed_to = resolve_rename(renames, file).map(str::to_string);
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
}

fn map_changed_file(
    repo: &Path,
    file: &str,
    records: &[&LinkRecord],
    statuses: &[AnchorStatus],
) -> Result<Vec<Option<(usize, usize)>>> {
    let mut mapper = ChangeMapper::new(repo, file)?;
    let mut mapped = Vec::with_capacity(records.len());
    for (record, status) in records.iter().zip(statuses) {
        if !status.is_changed() {
            mapped.push(None);
            continue;
        }
        mapped.push(mapper.map_record(record)?);
    }
    Ok(mapped)
}

struct ChangeMapper<'a> {
    repo: &'a Path,
    file: &'a str,
    session: ParseSession,
    head: Option<Option<String>>,
    commits: Option<Vec<String>>,
    blobs: HashMap<String, Option<String>>,
    parsed: HashMap<String, Option<ParsedFile>>,
    hunks: HashMap<String, Option<Vec<Hunk>>>,
}

impl<'a> ChangeMapper<'a> {
    fn new(repo: &'a Path, file: &'a str) -> Result<Self> {
        Ok(Self {
            repo,
            file,
            session: ParseSession::new()?,
            head: None,
            commits: None,
            blobs: HashMap::new(),
            parsed: HashMap::new(),
            hunks: HashMap::new(),
        })
    }

    fn map_record(&mut self, record: &LinkRecord) -> Result<Option<(usize, usize)>> {
        let Some(baseline) = self.find_baseline(record)? else {
            return Ok(None);
        };
        let Some(hunks) = self.hunks_for(baseline.rev.as_deref())? else {
            return Ok(None);
        };
        self.map_span(record, &baseline, &hunks)
    }

    fn head_source(&mut self) -> Result<Option<String>> {
        if self.head.is_none() {
            self.head = Some(show_head(self.repo, self.file)?);
        }
        Ok(self.head.clone().flatten())
    }

    fn blob(&mut self, rev: &str) -> Result<Option<String>> {
        if let Some(cached) = self.blobs.get(rev) {
            return Ok(cached.clone());
        }
        let source = show_blob(self.repo, rev, self.file)?;
        self.blobs.insert(rev.to_string(), source.clone());
        Ok(source)
    }

    fn commits(&mut self) -> Result<Vec<String>> {
        if self.commits.is_none() {
            self.commits = Some(recent_commits(self.repo, self.file, HISTORY_LIMIT)?);
        }
        Ok(self.commits.clone().unwrap_or_default())
    }

    fn find_baseline(&mut self, record: &LinkRecord) -> Result<Option<Baseline>> {
        let head_src = self.head_source()?;
        if let Some(head_src) = head_src.as_ref() {
            if source_has_hash_in_session(&mut self.session, record, head_src)? {
                return Ok(Some(Baseline {
                    source: head_src.clone(),
                    rev: None,
                }));
            }
        }
        for commit in self.commits()? {
            let Some(source) = self.blob(&commit)? else {
                continue;
            };
            if head_src.as_ref() == Some(&source) {
                continue;
            }
            if source_has_hash_in_session(&mut self.session, record, &source)? {
                return Ok(Some(Baseline {
                    source,
                    rev: Some(commit),
                }));
            }
        }
        Ok(None)
    }

    fn hunks_for(&mut self, rev: Option<&str>) -> Result<Option<Vec<Hunk>>> {
        let key = rev.unwrap_or("HEAD").to_string();
        if let Some(cached) = self.hunks.get(&key) {
            return Ok(cached.clone());
        }
        let hunks = match diff_from(self.repo, rev, self.file) {
            Ok(diff) => Some(parse_hunks(&diff)),
            Err(_) => None,
        };
        self.hunks.insert(key, hunks.clone());
        Ok(hunks)
    }

    fn parsed_baseline(&mut self, key: &str, source: &str) -> Result<Option<&ParsedFile>> {
        if !self.parsed.contains_key(key) {
            let parsed = self.session.parse_path(self.file, source)?;
            self.parsed.insert(key.to_string(), parsed);
        }
        Ok(self.parsed.get(key).and_then(|parsed| parsed.as_ref()))
    }

    fn map_span(
        &mut self,
        record: &LinkRecord,
        baseline: &Baseline,
        hunks: &[Hunk],
    ) -> Result<Option<(usize, usize)>> {
        if let Some(n) = record.is_lines_fallback() {
            let hits = fallback::find_windows(&baseline.source, n, &record.hash);
            let Some(&(start, end)) = hits.first() else {
                return Ok(None);
            };
            return Ok(map_span(start, end, hunks));
        }
        let key = baseline.rev.clone().unwrap_or_else(|| "HEAD".to_string());
        let Some(parsed) = self.parsed_baseline(&key, &baseline.source)? else {
            return Ok(None);
        };
        let Some(old) = locate_unique_hit(record, parsed)? else {
            return Ok(None);
        };
        Ok(map_span(old.start_line, old.end_line, hunks))
    }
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
    if record.scope.is_some()
        && before
            .as_ref()
            .zip(after.as_ref())
            .is_some_and(|(left, right)| left == right)
    {
        println!("    scope changed");
        if let Some((scope_before, scope_after)) =
            scope_headers(repo, record, status).ok().flatten()
        {
            println!("    before:");
            print_indented_snippet(&scope_before);
            println!("    after:");
            print_indented_snippet(&scope_after);
        }
    } else {
        if let Some(text) = before {
            println!("    before:");
            print_indented_snippet(&text);
        }
        if let Some(text) = after {
            println!("    after:");
            print_indented_snippet(&text);
        }
    }
    if crate::git::show_head(repo, &record.file)
        .ok()
        .flatten()
        .is_none()
    {
        print_unclaimed_candidates(repo, record);
    }
}

fn scope_headers(
    repo: &Path,
    record: &LinkRecord,
    status: &AnchorStatus,
) -> Result<Option<(String, String)>> {
    let Some(scope) = &record.scope else {
        return Ok(None);
    };
    let Some(baseline) = find_baseline(repo, record)? else {
        return Ok(None);
    };
    let Some(parsed_before) = parse::parse_file(&record.file, &baseline.source)? else {
        return Ok(None);
    };
    let before_scopes = find_kind_scope_hash(&parsed_before, &scope.kind, &scope.hash)?;
    let Some(before_scope) = before_scopes.first() else {
        return Ok(None);
    };
    let before = scope_header_for_hit(&parsed_before, before_scope);

    let Some(source) = read_worktree(repo, &record.file)? else {
        return Ok(None);
    };
    let Some(parsed_after) = parse::parse_file(&record.file, &source)? else {
        return Ok(None);
    };
    let after = mapped_scope_header(record, status, &parsed_after, &scope.kind)
        .unwrap_or_else(|| scope.kind.clone());
    Ok(Some((before, after)))
}

fn mapped_scope_header(
    record: &LinkRecord,
    status: &AnchorStatus,
    parsed: &parse::ParsedFile,
    scope_kind: &str,
) -> Option<String> {
    let AnchorStatus::Changed {
        start_line: Some(start),
        end_line: Some(end),
    } = status
    else {
        return None;
    };
    let hits = parse::all_named_hits(parsed).ok()?;
    let leaf = hits.iter().find(|hit| {
        hit.kind == record.node_kind
            && hit.hash == record.hash
            && overlap_lines(hit.start_line, hit.end_line, *start, *end) > 0
    })?;
    let ancestor = enclosing_ancestor_of_kind(parsed, leaf, scope_kind).ok()??;
    Some(scope_header_for_hit(parsed, &ancestor))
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
    let claimed_hits = unique_unmodified_hits(&records, &record.file, &source, &parsed);
    let Ok(hits) = parse::all_named_hits(&parsed) else {
        return;
    };
    let mut candidates: Vec<_> = hits
        .into_iter()
        .filter(|hit| hit.kind == record.node_kind)
        .filter(|hit| !hit_matches_claimed_span(hit, &claimed_hits))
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
            std::cmp::Reverse(hit.end_byte - hit.start_byte),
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
