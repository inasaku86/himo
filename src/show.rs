use crate::anchor::AnchorStatus;
use crate::git::{repo_relative, repo_root};
use crate::links::{self, LinkRecord};
use crate::resolve::{print_tags, resolve_files};
use anyhow::{bail, Result};
use std::collections::BTreeSet;
use std::path::Path;

pub fn run(target: Option<&str>) -> Result<()> {
    let repo = repo_root()?;
    let records = links::load_links(&crate::links_path(&repo))?;

    let Some(target) = target else {
        if records.is_empty() {
            return Ok(());
        }
        print_selected_tags(&repo, &records, None)?;
        return Ok(());
    };

    if records.iter().any(|record| record.tag == target) {
        let tags = BTreeSet::from([target]);
        print_selected_tags(&repo, &records, Some(&tags))?;
        return Ok(());
    }

    if let Some((file, line)) = parse_file_line(target) {
        let rel = normalize_path(&repo, &file);
        let tags = tags_covering_line(&repo, &records, &rel, line)?;
        if tags.is_empty() {
            bail!("no links match '{target}'");
        }
        let tag_refs: BTreeSet<&str> = tags.iter().map(String::as_str).collect();
        print_selected_tags(&repo, &records, Some(&tag_refs))?;
        return Ok(());
    }

    let rel = normalize_path(&repo, target);
    let raw = target.replace('\\', "/");
    let tags: BTreeSet<&str> = records
        .iter()
        .filter(|record| record.file == rel || record.file == raw)
        .map(|record| record.tag.as_str())
        .collect();
    if tags.is_empty() {
        bail!("no links match '{target}'");
    }
    print_selected_tags(&repo, &records, Some(&tags))?;
    Ok(())
}

fn print_selected_tags(
    repo: &Path,
    records: &[LinkRecord],
    tags: Option<&BTreeSet<&str>>,
) -> Result<()> {
    let files: BTreeSet<String> = records
        .iter()
        .filter(|record| tags.is_none_or(|keep| keep.contains(record.tag.as_str())))
        .map(|record| record.file.clone())
        .collect();
    let resolved = resolve_files(repo, records, &files, true)?;
    print_tags(resolved, tags, None, false);
    Ok(())
}

fn tags_covering_line(
    repo: &Path,
    records: &[LinkRecord],
    file: &str,
    line: usize,
) -> Result<BTreeSet<String>> {
    if !records.iter().any(|record| record.file == file) {
        return Ok(BTreeSet::new());
    }
    let files = BTreeSet::from([file.to_string()]);
    let resolved = resolve_files(repo, records, &files, false)?;
    let mut tags = BTreeSet::new();
    for item in resolved {
        if let AnchorStatus::Unmodified {
            start_line,
            end_line,
        } = item.status
        {
            if start_line <= line && line <= end_line {
                tags.insert(item.record.tag.clone());
            }
        }
    }
    Ok(tags)
}

fn parse_file_line(target: &str) -> Option<(String, usize)> {
    let (file, line) = target.rsplit_once(':')?;
    if file.is_empty() {
        return None;
    }
    let line = line.parse().ok()?;
    Some((file.to_string(), line))
}

fn normalize_path(repo: &Path, file: &str) -> String {
    repo_relative(repo, file).unwrap_or_else(|_| file.replace('\\', "/"))
}
