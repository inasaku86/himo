use crate::anchor::AnchorStatus;
use crate::git::{repo_relative, repo_root};
use crate::links::{self, LinkRecord};
use crate::resolve::resolve_files;
use anyhow::{bail, Result};
use std::collections::BTreeSet;
use std::path::Path;

pub fn run(tag: &str, target: Option<&str>) -> Result<()> {
    let repo = repo_root()?;
    let path = crate::links_path(&repo);
    let records = links::load_links(&path)?;

    let remaining: Vec<LinkRecord> = match target {
        None => records
            .iter()
            .filter(|record| record.tag != tag)
            .cloned()
            .collect(),
        Some(target) => {
            if let Some((file, line)) = parse_file_line(target) {
                unlink_file_line(&repo, &records, tag, target, &file, line)?
            } else {
                unlink_file(&repo, &records, tag, target)?
            }
        }
    };

    let removed = records.len().saturating_sub(remaining.len());
    if removed == 0 {
        match target {
            None => bail!("no links match tag '{tag}'"),
            Some(target) => bail!("no links match '{tag}' at '{target}'"),
        }
    }

    links::write_links(&path, &remaining)?;
    println!("unlinked {removed} link(s)");
    Ok(())
}

fn unlink_file(
    repo: &Path,
    records: &[LinkRecord],
    tag: &str,
    file: &str,
) -> Result<Vec<LinkRecord>> {
    let rel = normalize_path(repo, file);
    let raw = file.replace('\\', "/");
    Ok(records
        .iter()
        .filter(|record| !(record.tag == tag && (record.file == rel || record.file == raw)))
        .cloned()
        .collect())
}

fn unlink_file_line(
    repo: &Path,
    records: &[LinkRecord],
    tag: &str,
    target: &str,
    file: &str,
    line: usize,
) -> Result<Vec<LinkRecord>> {
    let rel = normalize_path(repo, file);
    let tagged_in_file: Vec<&LinkRecord> = records
        .iter()
        .filter(|record| record.tag == tag && record.file == rel)
        .collect();
    if tagged_in_file.is_empty() {
        bail!("no links match '{tag}' at '{target}'");
    }

    let files = BTreeSet::from([rel.clone()]);
    let resolved = resolve_files(repo, records, &files, false)?;
    let mut matched = BTreeSet::new();
    let mut drifted = false;
    for item in resolved {
        if item.record.tag != tag || item.record.file != rel {
            continue;
        }
        match item.status {
            AnchorStatus::Unmodified {
                start_line,
                end_line,
            } if start_line <= line && line <= end_line => {
                matched.insert(item.record.line());
            }
            AnchorStatus::Changed { .. } => drifted = true,
            AnchorStatus::Unmodified { .. } => {}
        }
    }

    if matched.is_empty() {
        if drifted {
            bail!(
                "no unmodified `{tag}` link covers {rel}:{line}; the anchor has drifted, use `himo unlink {tag} {rel}`"
            );
        }
        bail!("no links match '{tag}' at '{target}'");
    }

    Ok(records
        .iter()
        .filter(|record| !matched.contains(&record.line()))
        .cloned()
        .collect())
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
