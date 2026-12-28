use crate::anchor::AnchorStatus;
use crate::git::{changed_files, repo_root};
use crate::links;
use crate::resolve::{print_tags, resolve_files};
use anyhow::Result;
use std::collections::BTreeSet;

pub fn run(base: Option<&str>, all: bool) -> Result<bool> {
    if base.is_some() && all {
        anyhow::bail!("pass only one of --base or --all");
    }
    let repo = repo_root()?;
    let records = links::load_links(&crate::links_path(&repo))?;
    if records.is_empty() {
        return Ok(false);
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
        return Ok(false);
    }

    let changed_status = resolve_files(&repo, &records, &scan_files, all)?;
    let tags_with_changes: BTreeSet<&str> = changed_status
        .iter()
        .filter(|item| item.status == AnchorStatus::Changed)
        .map(|item| item.record.tag.as_str())
        .collect();
    if tags_with_changes.is_empty() {
        return Ok(false);
    }

    let peer_files: BTreeSet<String> = records
        .iter()
        .filter(|r| tags_with_changes.contains(r.tag.as_str()))
        .map(|r| r.file.clone())
        .collect();
    let resolved = resolve_files(&repo, &records, &peer_files, all)?;
    print_tags(resolved, Some(&tags_with_changes));
    Ok(true)
}
