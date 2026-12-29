use crate::git::{changed_files, repo_root};
use crate::links;
use crate::resolve::{print_tags, resolve_files};
use anyhow::Result;
use std::collections::BTreeSet;

pub fn run(base: Option<&str>, all: bool, verbose: bool) -> Result<bool> {
    if base.is_some() && all {
        anyhow::bail!("pass only one of --base or --all");
    }
    let repo = repo_root()?;
    let records = links::load_links(&crate::links_path(&repo))?;
    if records.is_empty() {
        return Ok(false);
    }

    // Default `himo check` (and `--all`) inspects every recorded anchor so
    // committed edits cannot hide behind a clean `git diff HEAD`. `--base`
    // still narrows the scan to files changed since that ref.
    let scan_all = base.is_none();
    let linked_files: BTreeSet<&str> = records.iter().map(|r| r.file.as_str()).collect();
    let mut scan_files: BTreeSet<String> = if scan_all {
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
    if !scan_all {
        // A committed rename or delete leaves the recorded path absent from
        // `git diff <base>`; still scan those linked files so check cannot exit 0.
        for file in &linked_files {
            if !repo.join(file).exists() {
                scan_files.insert((*file).to_string());
            }
        }
    }

    if scan_files.is_empty() {
        if verbose {
            print_clean_summary(&records);
        }
        return Ok(false);
    }

    let changed_status = resolve_files(&repo, &records, &scan_files, scan_all)?;
    let tags_needing_attention: BTreeSet<&str> = changed_status
        .iter()
        .filter(|item| item.status.needs_attention())
        .map(|item| item.record.tag.as_str())
        .collect();
    if tags_needing_attention.is_empty() {
        if verbose {
            print_clean_summary(&records);
        }
        return Ok(false);
    }

    let extra_files: BTreeSet<String> = records
        .iter()
        .filter(|r| tags_needing_attention.contains(r.tag.as_str()))
        .map(|r| r.file.clone())
        .filter(|file| !scan_files.contains(file))
        .collect();
    let mut resolved: Vec<_> = changed_status
        .into_iter()
        .filter(|item| tags_needing_attention.contains(item.record.tag.as_str()))
        .collect();
    if !extra_files.is_empty() {
        resolved.extend(resolve_files(&repo, &records, &extra_files, scan_all)?);
        resolved.retain(|item| tags_needing_attention.contains(item.record.tag.as_str()));
    }
    print_tags(
        resolved,
        Some(&tags_needing_attention),
        Some(&repo),
        verbose,
    );
    Ok(true)
}

fn print_clean_summary(records: &[links::LinkRecord]) {
    let tags: BTreeSet<&str> = records.iter().map(|record| record.tag.as_str()).collect();
    println!(
        "checked {} anchor(s) across {} tag(s): all unchanged",
        records.len(),
        tags.len()
    );
}
