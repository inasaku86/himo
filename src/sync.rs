use crate::anchor::{format_spans, locate_record, locate_unique_hit, AnchorStatus};
use crate::baseline::find_baseline;
use crate::claim::{claimed_unmodified, hit_is_claimed, ClaimedAnchor};
use crate::fallback;
use crate::git::{
    self, diff_file, diff_texts, map_span, parse_hunks, read_worktree, rename_map, repo_root,
    resolve_rename, show_head,
};
use crate::links::{self, LinkRecord, Scope};
use crate::parse::{
    all_named_hits, enclosing_ancestor_of_kind, find_kind_hash, find_kind_hash_inside,
    find_kind_scope_hash, format_range, hit_preview, overlap_lines, strictly_inside, NodeHit,
    ParseSession, ParsedFile,
};
use crate::prompt;
use anyhow::Result;
use std::collections::BTreeSet;
use std::path::Path;

pub fn run(tags: &[String]) -> Result<()> {
    let repo = repo_root()?;
    let path = crate::links_path(&repo);
    let records = links::load_links(&path)?;
    if records.is_empty() {
        if tags.is_empty() {
            return Ok(());
        }
        anyhow::bail!("unknown tag `{}`", tags[0]);
    }

    if !tags.is_empty() {
        for tag in tags {
            if !records.iter().any(|record| record.tag == *tag) {
                anyhow::bail!("unknown tag `{tag}`");
            }
        }
    }

    let selected: Vec<LinkRecord> = if tags.is_empty() {
        records.clone()
    } else {
        records
            .iter()
            .filter(|record| tags.iter().any(|tag| tag == &record.tag))
            .cloned()
            .collect()
    };

    let files: BTreeSet<String> = selected.iter().map(|r| r.file.clone()).collect();
    let mut next = records.clone();
    let mut manual = Vec::new();
    let mut updated = 0usize;

    for file in files {
        updated += sync_file(&repo, &file, &selected, &records, &mut next, &mut manual)?;
    }

    if updated > 0 {
        links::write_links(&path, &next)?;
        println!("synced {updated} link(s)");
    }

    if !manual.is_empty() {
        eprintln!("manual re-link required:");
        for line in &manual {
            eprintln!("  {line}");
        }
        anyhow::bail!("{} record(s) need manual re-linking", manual.len());
    }
    Ok(())
}

fn sync_file(
    repo: &Path,
    file: &str,
    selected: &[LinkRecord],
    all_records: &[LinkRecord],
    next: &mut [LinkRecord],
    manual: &mut Vec<String>,
) -> Result<usize> {
    let recs: Vec<&LinkRecord> = selected.iter().filter(|r| r.file == file).collect();
    let Some(worktree) = read_worktree(repo, file)? else {
        return sync_renamed_or_deleted(repo, file, &recs, all_records, next, manual);
    };

    let mut session = ParseSession::new()?;
    let parsed_now = session.parse_path(file, &worktree)?;
    let claimed = claimed_unmodified(all_records, file, &worktree, parsed_now.as_ref())?;
    let mut changed = Vec::new();
    for rec in recs {
        match locate_record(rec, &worktree, parsed_now.as_ref())? {
            AnchorStatus::Changed { .. } => changed.push(rec),
            AnchorStatus::Ambiguous { spans } => {
                manual.push(ambiguous_manual_message(rec, &spans));
            }
            AnchorStatus::Unmodified { .. } => {}
        }
    }
    if changed.is_empty() {
        return Ok(0);
    }

    let Some(head_src) = show_head(repo, file)? else {
        return sync_without_head(parsed_now.as_ref(), &changed, &claimed, next, manual);
    };

    let hunks = parse_hunks(&diff_file(repo, file)?);
    let parsed_head = session.parse_path(file, &head_src)?;
    let mut updated = 0usize;

    for rec in changed {
        match refresh_record(
            rec,
            &head_src,
            &worktree,
            parsed_head.as_ref(),
            parsed_now.as_ref(),
            &hunks,
        ) {
            Ok(new_rec) => {
                if replace_record(next, rec, new_rec) {
                    updated += 1;
                }
            }
            Err(msg) => match resolve_unclaimed_candidate(
                rec,
                parsed_head.as_ref(),
                parsed_now.as_ref(),
                &claimed,
                false,
            ) {
                Ok(Some(new_rec)) => {
                    if replace_record(next, rec, new_rec) {
                        updated += 1;
                    }
                }
                Ok(None) => manual.push(msg),
                Err(candidate_msg) => manual.push(candidate_msg),
            },
        }
    }
    Ok(updated)
}

fn sync_renamed_or_deleted(
    repo: &Path,
    file: &str,
    recs: &[&LinkRecord],
    all_records: &[LinkRecord],
    next: &mut [LinkRecord],
    manual: &mut Vec<String>,
) -> Result<usize> {
    let map = rename_map(repo, None).unwrap_or_default();
    let Some(new_path) = resolve_rename(&map, file).map(str::to_string) else {
        push_deleted_messages(recs, manual);
        return Ok(0);
    };
    let Some(worktree) = read_worktree(repo, &new_path)? else {
        push_deleted_messages(recs, manual);
        return Ok(0);
    };

    let mut session = ParseSession::new()?;
    let parsed_now = session.parse_path(&new_path, &worktree)?;
    let claimed = claimed_unmodified(all_records, &new_path, &worktree, parsed_now.as_ref())?;
    let mut updated = 0usize;

    for rec in recs {
        let mut relocated = (*rec).clone();
        relocated.file = new_path.clone();
        match locate_record(&relocated, &worktree, parsed_now.as_ref())? {
            AnchorStatus::Unmodified { .. } => {
                if replace_record(next, rec, relocated) {
                    updated += 1;
                }
            }
            AnchorStatus::Ambiguous { spans } => {
                manual.push(ambiguous_manual_message(rec, &spans));
            }
            AnchorStatus::Changed { .. } => {
                match remap_renamed_record(
                    repo,
                    rec,
                    &relocated,
                    &worktree,
                    parsed_now.as_ref(),
                    &claimed,
                    &mut session,
                ) {
                    Ok(new_rec) => {
                        if replace_record(next, rec, new_rec) {
                            updated += 1;
                        }
                    }
                    Err(msg) => manual.push(msg),
                }
            }
        }
    }
    Ok(updated)
}

fn push_deleted_messages(recs: &[&LinkRecord], manual: &mut Vec<String>) {
    for rec in recs {
        manual.push(format!(
            "{}: file deleted; re-link `{}` manually",
            rec.file, rec.tag
        ));
    }
}

fn remap_renamed_record(
    repo: &Path,
    original: &LinkRecord,
    relocated: &LinkRecord,
    worktree: &str,
    parsed_now: Option<&ParsedFile>,
    claimed: &[ClaimedAnchor],
    session: &mut ParseSession,
) -> Result<LinkRecord, String> {
    let Some(baseline) = find_baseline(repo, original).map_err(|e| e.to_string())? else {
        return match resolve_unclaimed_candidate(relocated, None, parsed_now, claimed, true)? {
            Some(new_rec) => Ok(new_rec),
            None => Err(format!(
                "{}: renamed to {} but `{}` ({}) could not be remapped; re-link `{}` manually",
                original.file, relocated.file, original.node_kind, original.hash, original.tag
            )),
        };
    };
    let hunks = parse_hunks(&diff_texts(&baseline.source, worktree).map_err(|e| e.to_string())?);
    let parsed_head = session
        .parse_path(&relocated.file, &baseline.source)
        .map_err(|e| e.to_string())?;
    match refresh_record(
        relocated,
        &baseline.source,
        worktree,
        parsed_head.as_ref(),
        parsed_now,
        &hunks,
    ) {
        Ok(new_rec) => Ok(new_rec),
        Err(msg) => match resolve_unclaimed_candidate(
            relocated,
            parsed_head.as_ref(),
            parsed_now,
            claimed,
            false,
        ) {
            Ok(Some(new_rec)) => Ok(new_rec),
            Ok(None) => Err(msg),
            Err(candidate_msg) => Err(candidate_msg),
        },
    }
}

fn replace_record(next: &mut [LinkRecord], old: &LinkRecord, new_rec: LinkRecord) -> bool {
    if let Some(slot) = next.iter_mut().find(|r| *r == old) {
        *slot = new_rec;
        true
    } else {
        false
    }
}

fn ambiguous_manual_message(rec: &LinkRecord, spans: &[(usize, usize)]) -> String {
    format!(
        "{}: `{}` hash `{}` matches {} locations (lines {}); re-link `{}` on a wider unique node",
        rec.file,
        rec.node_kind,
        rec.hash,
        spans.len(),
        format_spans(spans),
        rec.tag
    )
}

fn unclaimed_same_kind(
    parsed_now: &ParsedFile,
    kind: &str,
    claimed: &[ClaimedAnchor],
) -> Result<Vec<NodeHit>, String> {
    let hits = all_named_hits(parsed_now).map_err(|e| e.to_string())?;
    Ok(hits
        .into_iter()
        .filter(|hit| hit.kind == kind && !hit_is_claimed(hit, claimed))
        .collect())
}

fn refreshed_record(
    rec: &LinkRecord,
    parsed_now: &ParsedFile,
    new_hit: &NodeHit,
) -> Result<LinkRecord, String> {
    let scope = match &rec.scope {
        None => {
            let matches = find_kind_hash(parsed_now, &new_hit.kind, &new_hit.hash)
                .map_err(|e| format!("{}: {e}", rec.file))?;
            if matches.len() != 1 {
                return Err(format!(
                    "{}: updated ({}, {}) is not unique ({} matches); re-link `{}` manually",
                    rec.file,
                    new_hit.kind,
                    new_hit.hash,
                    matches.len(),
                    rec.tag
                ));
            }
            None
        }
        Some(old_scope) => Some(refresh_scope(rec, parsed_now, new_hit, old_scope)?),
    };
    Ok(LinkRecord {
        tag: rec.tag.clone(),
        file: rec.file.clone(),
        node_kind: rec.node_kind.clone(),
        hash: new_hit.hash.clone(),
        scope,
    })
}

fn refresh_scope(
    rec: &LinkRecord,
    parsed_now: &ParsedFile,
    new_hit: &NodeHit,
    old_scope: &Scope,
) -> Result<Scope, String> {
    let Some(ancestor) = enclosing_ancestor_of_kind(parsed_now, new_hit, &old_scope.kind)
        .map_err(|e| format!("{}: {e}", rec.file))?
    else {
        return Err(format!(
            "{}: updated `{}` is no longer inside a `{}` scope; re-link `{}` manually",
            rec.file, rec.node_kind, old_scope.kind, rec.tag
        ));
    };
    let scope_matches = find_kind_scope_hash(parsed_now, &ancestor.kind, &ancestor.scope_hash)
        .map_err(|e| format!("{}: {e}", rec.file))?;
    if scope_matches.len() != 1 {
        return Err(format!(
            "{}: updated scope ({}, {}) is not unique ({} matches); re-link `{}` manually",
            rec.file,
            ancestor.kind,
            ancestor.scope_hash,
            scope_matches.len(),
            rec.tag
        ));
    }
    let inside = find_kind_hash_inside(parsed_now, &new_hit.kind, &new_hit.hash, &ancestor)
        .map_err(|e| format!("{}: {e}", rec.file))?;
    if inside.len() != 1 {
        return Err(format!(
            "{}: updated ({}, {}) is not unique inside scope {}:{} ({} matches); re-link `{}` manually",
            rec.file,
            new_hit.kind,
            new_hit.hash,
            ancestor.kind,
            ancestor.scope_hash,
            inside.len(),
            rec.tag
        ));
    }
    Ok(Scope {
        kind: ancestor.kind,
        hash: ancestor.scope_hash,
    })
}

fn sync_without_head(
    parsed_now: Option<&ParsedFile>,
    changed: &[&LinkRecord],
    claimed: &[ClaimedAnchor],
    next: &mut [LinkRecord],
    manual: &mut Vec<String>,
) -> Result<usize> {
    let mut updated = 0usize;
    for rec in changed {
        match refresh_without_head(rec, parsed_now, claimed) {
            Ok(new_rec) => {
                if replace_record(next, rec, new_rec) {
                    updated += 1;
                }
            }
            Err(msg) => manual.push(msg),
        }
    }
    Ok(updated)
}

fn refresh_without_head(
    rec: &LinkRecord,
    parsed_now: Option<&ParsedFile>,
    claimed: &[ClaimedAnchor],
) -> Result<LinkRecord, String> {
    if rec.is_lines_fallback().is_some() {
        return Err(format!(
            "{}: file is not in HEAD; `{}` ({}) cannot be remapped without a committed baseline; re-link `{}` manually",
            rec.file, rec.node_kind, rec.hash, rec.tag
        ));
    }
    let Some(parsed_now) = parsed_now else {
        return Err(format!(
            "{}: file is not in HEAD and grammar is unavailable for `{}`; re-link `{}` manually",
            rec.file, rec.node_kind, rec.tag
        ));
    };
    match resolve_unclaimed_candidate(rec, None, Some(parsed_now), claimed, true)? {
        Some(new_rec) => Ok(new_rec),
        None => Err(format!(
            "{}: file is not in HEAD and no unclaimed `{}` node was found; re-link `{}` manually",
            rec.file, rec.node_kind, rec.tag
        )),
    }
}

fn resolve_unclaimed_candidate(
    rec: &LinkRecord,
    parsed_head: Option<&ParsedFile>,
    parsed_now: Option<&ParsedFile>,
    claimed: &[ClaimedAnchor],
    not_in_head: bool,
) -> Result<Option<LinkRecord>, String> {
    if rec.is_lines_fallback().is_some() {
        return Ok(None);
    }
    let Some(parsed_now) = parsed_now else {
        return Ok(None);
    };
    let mut unclaimed = unclaimed_same_kind(parsed_now, &rec.node_kind, claimed)
        .map_err(|e| format!("{}: {e}", rec.file))?;
    if let Some(scope) = &rec.scope {
        let scopes = find_kind_scope_hash(parsed_now, &scope.kind, &scope.hash)
            .map_err(|e| format!("{}: {e}", rec.file))?;
        if let [scope_hit] = scopes.as_slice() {
            unclaimed.retain(|hit| strictly_inside(scope_hit, hit));
        }
    }
    match unclaimed.as_slice() {
        [hit] => Ok(Some(refreshed_record(rec, parsed_now, hit)?)),
        [] => Ok(None),
        many => {
            if prompt::both_stdio_tty() {
                match pick_candidate_interactive(rec, parsed_head, parsed_now, many) {
                    Ok(Some(hit)) => Ok(Some(refreshed_record(rec, parsed_now, &hit)?)),
                    Ok(None) => Err(candidate_manual_message(rec, parsed_now, many, not_in_head)),
                    Err(err) => Err(format!("{}: {err}", rec.file)),
                }
            } else {
                Err(candidate_manual_message(rec, parsed_now, many, not_in_head))
            }
        }
    }
}

fn candidate_manual_message(
    rec: &LinkRecord,
    parsed_now: &ParsedFile,
    candidates: &[NodeHit],
    not_in_head: bool,
) -> String {
    let mut msg = if not_in_head {
        format!(
            "{}: file is not in HEAD and `{}` is not unique ({} unclaimed matches); re-link `{}` with `himo relink {} {}:<line>`",
            rec.file,
            rec.node_kind,
            candidates.len(),
            rec.tag,
            rec.tag,
            rec.file
        )
    } else {
        format!(
            "{}: multiple unclaimed `{}` candidates for `{}`; re-link with `himo relink {} {}:<line>`",
            rec.file, rec.node_kind, rec.tag, rec.tag, rec.file
        )
    };
    msg.push('\n');
    msg.push_str(&format_candidate_lines(&rec.file, parsed_now, candidates));
    msg
}

fn format_candidate_lines(file: &str, parsed_now: &ParsedFile, candidates: &[NodeHit]) -> String {
    candidates
        .iter()
        .enumerate()
        .map(|(idx, hit)| {
            format!(
                "    {}) {}:{}  {}",
                idx + 1,
                file,
                format_range(hit.start_line, hit.end_line),
                hit_preview(parsed_now, hit)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn pick_candidate_interactive(
    rec: &LinkRecord,
    parsed_head: Option<&ParsedFile>,
    parsed_now: &ParsedFile,
    candidates: &[NodeHit],
) -> Result<Option<NodeHit>> {
    println!(
        "{}: `{}` ({}) changed; pick a replacement for `{}`:",
        rec.file, rec.node_kind, rec.hash, rec.tag
    );
    if let Some(preview) = old_head_preview(rec, parsed_head) {
        println!("  old: {preview}");
    }
    for (idx, hit) in candidates.iter().enumerate() {
        println!(
            "  {}) {}  {}",
            idx + 1,
            format_range(hit.start_line, hit.end_line),
            hit_preview(parsed_now, hit)
        );
    }
    let trimmed = prompt::read_line("Select [0 to skip]: ")?;
    if trimmed.is_empty() || trimmed == "0" {
        return Ok(None);
    }
    let idx: usize = trimmed
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid selection `{trimmed}`"))?;
    let Some(hit) = candidates.get(idx.saturating_sub(1)).cloned() else {
        anyhow::bail!("selection {idx} is out of range");
    };
    refreshed_record(rec, parsed_now, &hit).map_err(|msg| anyhow::anyhow!(msg))?;
    Ok(Some(hit))
}

fn old_head_preview(rec: &LinkRecord, parsed_head: Option<&ParsedFile>) -> Option<String> {
    let parsed_head = parsed_head?;
    let old = locate_unique_hit(rec, parsed_head).ok()??;
    Some(hit_preview(parsed_head, &old))
}

fn refresh_record(
    rec: &LinkRecord,
    head_src: &str,
    worktree: &str,
    parsed_head: Option<&ParsedFile>,
    parsed_now: Option<&ParsedFile>,
    hunks: &[git::Hunk],
) -> Result<LinkRecord, String> {
    if let Some(n) = rec.is_lines_fallback() {
        return refresh_lines(rec, head_src, worktree, n, hunks);
    }
    let Some(parsed_head) = parsed_head else {
        return Err(format!(
            "{}: grammar unavailable for `{}`; re-link `{}` manually",
            rec.file, rec.node_kind, rec.tag
        ));
    };
    let Some(parsed_now) = parsed_now else {
        return Err(format!(
            "{}: grammar unavailable for `{}`; re-link `{}` manually",
            rec.file, rec.node_kind, rec.tag
        ));
    };

    let Some(old) =
        locate_unique_hit(rec, parsed_head).map_err(|e| format!("{}: {e}", rec.file))?
    else {
        return Err(format!(
            "{}: old ({}, {}) not found in HEAD; re-link `{}` manually",
            rec.file, rec.node_kind, rec.hash, rec.tag
        ));
    };

    let Some((mapped_start, mapped_end)) = map_span(old.start_line, old.end_line, hunks) else {
        return Err(format!(
            "{}: `{}` ({}) was deleted; re-link `{}` manually",
            rec.file, rec.node_kind, rec.tag, rec.tag
        ));
    };

    let new_hit = pick_mapped_hit(rec, parsed_head, parsed_now, mapped_start, mapped_end)?;
    refreshed_record(rec, parsed_now, &new_hit)
}

fn pick_mapped_hit(
    rec: &LinkRecord,
    parsed_head: &ParsedFile,
    parsed_now: &ParsedFile,
    mapped_start: usize,
    mapped_end: usize,
) -> Result<NodeHit, String> {
    let head_hits = all_named_hits(parsed_head).map_err(|e| format!("{}: {e}", rec.file))?;
    let candidates = all_named_hits(parsed_now).map_err(|e| format!("{}: {e}", rec.file))?;
    let overlapping: Vec<_> = candidates
        .into_iter()
        .filter(|h| h.kind == rec.node_kind)
        .filter(|h| {
            overlap_lines(h.start_line, h.end_line, mapped_start, mapped_end) > 0
                || (h.start_line <= mapped_start && mapped_start <= h.end_line)
        })
        .collect();
    if overlapping.is_empty() {
        return Err(format!(
            "{}: no updated `{}` node near lines {mapped_start}-{mapped_end}; re-link `{}` manually (moved across files?)",
            rec.file, rec.node_kind, rec.tag
        ));
    }

    let novel: Vec<_> = overlapping
        .iter()
        .filter(|hit| {
            !head_hits
                .iter()
                .any(|old| old.kind == hit.kind && old.hash == hit.hash)
        })
        .collect();
    // Nested nodes of the same kind can both overlap the mapped span. Sibling
    // items cannot be told apart, so refuse to guess and require a re-link.
    if has_sibling_overlap(&overlapping) || (novel.len() > 1 && has_sibling_overlap_refs(&novel)) {
        return Err(format!(
            "{}: multiple `{}` candidates near lines {mapped_start}-{mapped_end}; re-link `{}` manually",
            rec.file, rec.node_kind, rec.tag
        ));
    }
    // Direct-parent same-kind chain fragments are omitted from `all_named_hits`,
    // so a union_type remap still lands on the full expression. Container-nested
    // same-kind nodes stay distinct; pick the overlapping node whose span is
    // closest to the mapped HEAD range so an inner PHP array / JSON pair remaps
    // to itself rather than the enclosing container.
    let mapped_span = mapped_end.saturating_sub(mapped_start);
    let Some(new_hit) = overlapping
        .iter()
        .min_by_key(|hit| {
            let overlap = overlap_lines(hit.start_line, hit.end_line, mapped_start, mapped_end);
            let span = hit.end_line.saturating_sub(hit.start_line);
            (
                std::cmp::Reverse(overlap),
                span.abs_diff(mapped_span),
                hit.end_byte - hit.start_byte,
            )
        })
        .cloned()
    else {
        return Err(format!(
            "{}: no updated `{}` node near lines {mapped_start}-{mapped_end}; re-link `{}` manually (moved across files?)",
            rec.file, rec.node_kind, rec.tag
        ));
    };

    // If the mapped node still has a hash that already existed on a *different*
    // HEAD node of the same kind, the original node was deleted and a sibling
    // slid into its place.
    if mapped_hash_belongs_to_other_head_node(rec, parsed_head, &head_hits, &new_hit) {
        return Err(format!(
            "{}: `{}` ({}) was deleted; re-link `{}` manually",
            rec.file, rec.node_kind, rec.tag, rec.tag
        ));
    }
    Ok(new_hit)
}

fn mapped_hash_belongs_to_other_head_node(
    rec: &LinkRecord,
    parsed_head: &ParsedFile,
    head_hits: &[NodeHit],
    new_hit: &NodeHit,
) -> bool {
    new_hit.hash != rec.hash
        && head_hits.iter().any(|h| {
            h.kind == rec.node_kind
                && h.hash == new_hit.hash
                && rec.scope.as_ref().is_none_or(|scope| {
                    find_kind_scope_hash(parsed_head, &scope.kind, &scope.hash)
                        .ok()
                        .and_then(|scopes| scopes.into_iter().next())
                        .is_some_and(|scope_hit| strictly_inside(&scope_hit, h))
                })
        })
}

fn refresh_lines(
    rec: &LinkRecord,
    head_src: &str,
    worktree: &str,
    n: usize,
    hunks: &[git::Hunk],
) -> Result<LinkRecord, String> {
    let old_hits = fallback::find_windows(head_src, n, &rec.hash);
    let Some(&(old_start, old_end)) = old_hits.first() else {
        return Err(format!(
            "{}: old (lines:{n}, {}) not found in HEAD; re-link `{}` manually",
            rec.file, rec.hash, rec.tag
        ));
    };
    let Some((mapped_start, _)) = map_span(old_start, old_end, hunks) else {
        return Err(format!(
            "{}: lines:{n} window for `{}` was deleted; re-link manually",
            rec.file, rec.tag
        ));
    };
    if git::replacement_changed_line_count(old_start, old_end, hunks) {
        return Err(format!(
            "{}: lines:{n} window for `{}` overlaps an ambiguous edit; re-link manually",
            rec.file, rec.tag
        ));
    }
    let Some(new_hash) = fallback::hash_window_at(worktree, mapped_start, n) else {
        return Err(format!(
            "{}: mapped lines:{n} window at {mapped_start} is past end of file; re-link `{}` manually",
            rec.file, rec.tag
        ));
    };
    let count = fallback::count_windows(worktree, n, &new_hash);
    if count != 1 {
        return Err(format!(
            "{}: updated (lines:{n}, {new_hash}) is not unique ({count} matches); re-link `{}` manually",
            rec.file, rec.tag
        ));
    }
    Ok(LinkRecord {
        tag: rec.tag.clone(),
        file: rec.file.clone(),
        node_kind: rec.node_kind.clone(),
        hash: new_hash,
        scope: None,
    })
}

fn has_sibling_overlap(hits: &[NodeHit]) -> bool {
    has_sibling_overlap_refs(&hits.iter().collect::<Vec<_>>())
}

fn has_sibling_overlap_refs(hits: &[&NodeHit]) -> bool {
    for i in 0..hits.len() {
        for j in (i + 1)..hits.len() {
            if !strictly_inside(hits[i], hits[j]) && !strictly_inside(hits[j], hits[i]) {
                return true;
            }
        }
    }
    false
}
