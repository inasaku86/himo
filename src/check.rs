use crate::anchor::{format_location, locate_record, AnchorStatus};
use crate::git::{changed_files, read_worktree, repo_root};
use crate::links::{self, LinkRecord};
use crate::parse;
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

struct Resolved<'a> {
    record: &'a LinkRecord,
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

    let linked_files: BTreeSet<&str> = records.iter().map(|r| r.file.as_str()).collect();
    let scan_files: BTreeSet<String> = if all {
        linked_files
            .iter()
            .map(|file| (*file).to_string())
            .collect()
    } else {
        changed_files(&repo, base)?
            .into_iter()
            .filter(|file| linked_files.contains(file.as_str()))
            .collect()
    };

    if scan_files.is_empty() {
        return Ok(());
    }

    let changed_status = resolve_files(&repo, &records, &scan_files, all)?;
    let tags_with_changes: BTreeSet<&str> = changed_status
        .iter()
        .filter(|item| item.status == AnchorStatus::Changed)
        .map(|item| item.record.tag.as_str())
        .collect();
    if tags_with_changes.is_empty() {
        return Ok(());
    }

    let peer_files: BTreeSet<String> = records
        .iter()
        .filter(|r| tags_with_changes.contains(r.tag.as_str()))
        .map(|r| r.file.clone())
        .collect();
    let resolved = resolve_files(&repo, &records, &peer_files, all)?;

    let mut by_tag: BTreeMap<&str, Vec<Resolved<'_>>> = BTreeMap::new();
    for item in resolved {
        if tags_with_changes.contains(item.record.tag.as_str()) {
            by_tag
                .entry(item.record.tag.as_str())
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
        println!("[{tag}]");
        let width = items
            .iter()
            .map(|i| format_location(&i.record.file, &i.status).len())
            .max()
            .unwrap_or(0);
        for item in items {
            let loc = format_location(&item.record.file, &item.status);
            let label = match item.status {
                AnchorStatus::Changed => "changed",
                AnchorStatus::Unmodified { .. } => "unchanged",
            };
            println!("  {loc:<width$}  {label}");
        }
    }
    Ok(())
}

fn resolve_files<'a>(
    repo: &Path,
    records: &'a [LinkRecord],
    files: &BTreeSet<String>,
    parallel: bool,
) -> Result<Vec<Resolved<'a>>> {
    let resolve_one = |file: &String| -> Result<Vec<Resolved<'a>>> {
        let recs: Vec<&LinkRecord> = records.iter().filter(|r| r.file == *file).collect();
        let Some(source) = read_worktree(repo, file)? else {
            return Ok(recs
                .into_iter()
                .map(|record| Resolved {
                    record,
                    status: AnchorStatus::Changed,
                })
                .collect());
        };
        let needs_ast = recs.iter().any(|r| r.is_lines_fallback().is_none());
        let parsed = if needs_ast {
            parse::parse_file(file, &source)?
        } else {
            None
        };
        recs.into_iter()
            .map(|record| {
                Ok(Resolved {
                    record,
                    status: locate_record(record, &source, parsed.as_ref())?,
                })
            })
            .collect()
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
