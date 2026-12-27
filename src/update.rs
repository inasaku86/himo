use crate::anchor::{locate_record, AnchorStatus};
use crate::fallback;
use crate::git::{self, diff_file, map_span, parse_hunks, read_worktree, repo_root, show_head};
use crate::links::{self, LinkRecord};
use crate::parse::{all_named_hits, find_kind_hash, ParseSession};
use anyhow::Result;
use std::collections::BTreeSet;

pub fn run() -> Result<()> {
    let repo = repo_root()?;
    let path = crate::links_path(&repo);
    let records = links::load_links(&path)?;
    if records.is_empty() {
        return Ok(());
    }

    let files: BTreeSet<String> = records.iter().map(|r| r.file.clone()).collect();
    let mut next = records.clone();
    let mut manual = Vec::new();
    let mut updated = 0usize;

    for file in files {
        let recs: Vec<LinkRecord> = records.iter().filter(|r| r.file == file).cloned().collect();
        let Some(worktree) = read_worktree(&repo, &file)? else {
            for rec in recs {
                manual.push(format!(
                    "{}: file deleted; re-link `{}` manually",
                    rec.file, rec.tag
                ));
            }
            continue;
        };

        let mut session = ParseSession::new()?;
        let parsed_now = session.parse_path(&file, &worktree)?;
        let mut changed = Vec::new();
        for rec in &recs {
            match locate_record(rec, &worktree, parsed_now.as_ref())? {
                AnchorStatus::Unmodified { .. } => {}
                AnchorStatus::Changed => changed.push(rec.clone()),
            }
        }
        if changed.is_empty() {
            continue;
        }

        let Some(head_src) = show_head(&repo, &file)? else {
            for rec in changed {
                manual.push(format!(
                    "{}: no HEAD version; re-link `{}` ({}) manually",
                    rec.file, rec.tag, rec.node_kind
                ));
            }
            continue;
        };

        let hunks = parse_hunks(&diff_file(&repo, &file)?);
        let parsed_head = session.parse_path(&file, &head_src)?;

        for rec in changed {
            match refresh_record(
                &rec,
                &head_src,
                &worktree,
                parsed_head.as_ref(),
                parsed_now.as_ref(),
                &hunks,
            ) {
                Ok(new_rec) => {
                    if let Some(slot) = next.iter_mut().find(|r| *r == &rec) {
                        *slot = new_rec;
                        updated += 1;
                    }
                }
                Err(msg) => manual.push(msg),
            }
        }
    }

    // Detect moves: a CHANGED hash that disappeared from its file but the file still exists
    // is already handled above. Cross-file moves cannot be auto-mapped.

    if updated > 0 {
        links::write_links(&path, &next)?;
        println!("updated {updated} link(s)");
    } else {
        // keep links untouched when nothing could be rewritten
        let _ = records;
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

fn refresh_record(
    rec: &LinkRecord,
    head_src: &str,
    worktree: &str,
    parsed_head: Option<&crate::parse::ParsedFile>,
    parsed_now: Option<&crate::parse::ParsedFile>,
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

    let old_hits = find_kind_hash(parsed_head, &rec.node_kind, &rec.hash)
        .map_err(|e| format!("{}: {e}", rec.file))?;
    let Some(old) = old_hits.first() else {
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

    let head_hits = all_named_hits(parsed_head).map_err(|e| format!("{}: {e}", rec.file))?;
    let head_same_kind_hashes: Vec<String> = head_hits
        .iter()
        .filter(|h| h.kind == rec.node_kind)
        .map(|h| h.hash.clone())
        .collect();

    let candidates = all_named_hits(parsed_now).map_err(|e| format!("{}: {e}", rec.file))?;
    let mut same_kind: Vec<_> = candidates
        .into_iter()
        .filter(|h| h.kind == rec.node_kind)
        .collect();
    same_kind.sort_by_key(|h| {
        let overlap = overlap_lines(h.start_line, h.end_line, mapped_start, mapped_end);
        let dist = line_distance(h.start_line, mapped_start);
        (std::cmp::Reverse(overlap), dist, h.end_byte - h.start_byte)
    });
    let Some(new_hit) = same_kind.into_iter().find(|h| {
        overlap_lines(h.start_line, h.end_line, mapped_start, mapped_end) > 0
            || (h.start_line <= mapped_start && mapped_start <= h.end_line)
    }) else {
        return Err(format!(
            "{}: no updated `{}` node near lines {mapped_start}-{mapped_end}; re-link `{}` manually (moved across files?)",
            rec.file, rec.node_kind, rec.tag
        ));
    };

    // If the mapped node still has a hash that already existed on a *different*
    // HEAD node of the same kind, the original node was deleted and a sibling
    // slid into its place.
    if new_hit.hash != rec.hash && head_same_kind_hashes.iter().any(|h| h == &new_hit.hash) {
        return Err(format!(
            "{}: `{}` ({}) was deleted; re-link `{}` manually",
            rec.file, rec.node_kind, rec.tag, rec.tag
        ));
    }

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

    Ok(LinkRecord {
        tag: rec.tag.clone(),
        file: rec.file.clone(),
        node_kind: rec.node_kind.clone(),
        hash: new_hit.hash,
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
    })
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

fn line_distance(a: usize, b: usize) -> usize {
    a.abs_diff(b)
}
