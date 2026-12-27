use crate::anchor::{format_location, locate_record, AnchorStatus};
use crate::git::{changed_files, read_worktree, repo_root};
use crate::links::{self, LinkRecord};
use crate::parse::ParseSession;
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Clone, Debug)]
struct Resolved {
    record: LinkRecord,
    status: AnchorStatus,
}

pub fn run(base: Option<&str>, all: bool) -> Result<()> {
    if base.is_some() && all {
        anyhow::bail!("pass only one of --base or --all");
    }
    let repo = repo_root()?;
    let records = links::load_links(&crate::links_path(&repo))?;
    if records.is_empty() {
        return Ok(());
    }

    let scan_files: BTreeSet<String> = if all {
        records.iter().map(|r| r.file.clone()).collect()
    } else {
        let changed = changed_files(&repo, base, false)?;
        let changed: BTreeSet<_> = changed.into_iter().collect();
        records
            .iter()
            .filter(|r| changed.contains(&r.file))
            .map(|r| r.file.clone())
            .collect()
    };

    if scan_files.is_empty() {
        return Ok(());
    }

    let changed_status = resolve_files(&repo, &records, &scan_files, all)?;
    let mut tags_with_changes: BTreeSet<String> = BTreeSet::new();
    for item in &changed_status {
        if item.status == AnchorStatus::Changed {
            tags_with_changes.insert(item.record.tag.clone());
        }
    }
    if tags_with_changes.is_empty() {
        return Ok(());
    }

    let peer_files: BTreeSet<String> = records
        .iter()
        .filter(|r| tags_with_changes.contains(&r.tag))
        .map(|r| r.file.clone())
        .collect();
    let resolved = resolve_files(&repo, &records, &peer_files, all)?;

    let mut by_tag: BTreeMap<String, Vec<Resolved>> = BTreeMap::new();
    for item in resolved {
        if tags_with_changes.contains(&item.record.tag) {
            by_tag
                .entry(item.record.tag.clone())
                .or_default()
                .push(item);
        }
    }

    for (tag, mut items) in by_tag {
        items.sort_by(|a, b| {
            a.record
                .file
                .cmp(&b.record.file)
                .then(a.record.hash.cmp(&b.record.hash))
        });
        let review = items
            .iter()
            .filter(|i| i.status != AnchorStatus::Changed)
            .count();
        println!("[{tag}] 要確認 {review}件");
        let width = items
            .iter()
            .map(|i| format_location(&i.record.file, &i.status).len())
            .max()
            .unwrap_or(0);
        for item in items {
            let loc = format_location(&item.record.file, &item.status);
            match item.status {
                AnchorStatus::Changed => {
                    println!("  ✓ {loc:<width$}  (変更あり)");
                }
                AnchorStatus::Unmodified { .. } => {
                    println!("  □ {loc:<width$}  (未変更・要確認)");
                }
            }
        }
    }
    Ok(())
}

fn resolve_files(
    repo: &Path,
    records: &[LinkRecord],
    files: &BTreeSet<String>,
    parallel: bool,
) -> Result<Vec<Resolved>> {
    let file_list: Vec<String> = files.iter().cloned().collect();
    let resolve_one = |file: &String| -> Result<Vec<Resolved>> {
        let recs: Vec<&LinkRecord> = records.iter().filter(|r| r.file == *file).collect();
        let source = read_worktree(repo, file)?;
        let Some(source) = source else {
            return Ok(recs
                .into_iter()
                .map(|r| Resolved {
                    record: r.clone(),
                    status: AnchorStatus::Changed,
                })
                .collect());
        };
        let needs_ast = recs.iter().any(|r| r.is_lines_fallback().is_none());
        let parsed = if needs_ast {
            let mut session = ParseSession::new()?;
            session.parse_path(file, &source)?
        } else {
            None
        };
        let mut out = Vec::new();
        for rec in recs {
            let status = locate_record(rec, &source, parsed.as_ref())?;
            out.push(Resolved {
                record: rec.clone(),
                status,
            });
        }
        Ok(out)
    };

    let nested: Vec<Result<Vec<Resolved>>> = if parallel {
        file_list.par_iter().map(resolve_one).collect()
    } else {
        file_list.iter().map(resolve_one).collect()
    };
    let mut all = Vec::new();
    for chunk in nested {
        all.extend(chunk?);
    }
    Ok(all)
}
