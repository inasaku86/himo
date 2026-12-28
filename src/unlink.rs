use crate::anchor::format_location;
use crate::git::{repo_relative, repo_root};
use crate::links::{self, LinkRecord};
use crate::resolve::resolve_files;
use anyhow::{bail, Result};
use std::collections::BTreeSet;
use std::path::Path;

pub fn run(tag: &str, target: Option<&str>, kind: Option<&str>) -> Result<()> {
    let repo = repo_root()?;
    let path = crate::links_path(&repo);
    let records = links::load_links(&path)?;

    let remaining: Vec<LinkRecord> = match target {
        None => unlink_tag(&records, tag, kind),
        Some(target) => {
            if let Some((file, line)) = parse_file_line(target) {
                unlink_file_line(&repo, &records, tag, target, &file, line, kind)?
            } else {
                unlink_file(&repo, &records, tag, target, kind)?
            }
        }
    };

    let removed = records.len().saturating_sub(remaining.len());
    if removed == 0 {
        match (target, kind) {
            (None, None) => bail!("no links match tag '{tag}'"),
            (None, Some(kind)) => bail!("no links match tag '{tag}' with kind '{kind}'"),
            (Some(target), None) => bail!("no links match '{tag}' at '{target}'"),
            (Some(target), Some(kind)) => {
                bail!("no links match '{tag}' at '{target}' with kind '{kind}'")
            }
        }
    }

    links::write_links(&path, &remaining)?;
    println!("unlinked {removed} link(s)");
    Ok(())
}

fn unlink_tag(records: &[LinkRecord], tag: &str, kind: Option<&str>) -> Vec<LinkRecord> {
    records
        .iter()
        .filter(|record| !(record.tag == tag && kind_matches(record, kind)))
        .cloned()
        .collect()
}

fn unlink_file(
    repo: &Path,
    records: &[LinkRecord],
    tag: &str,
    file: &str,
    kind: Option<&str>,
) -> Result<Vec<LinkRecord>> {
    let rel = normalize_path(repo, file);
    let raw = file.replace('\\', "/");
    Ok(records
        .iter()
        .filter(|record| {
            !(record.tag == tag
                && (record.file == rel || record.file == raw)
                && kind_matches(record, kind))
        })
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
    kind: Option<&str>,
) -> Result<Vec<LinkRecord>> {
    let rel = normalize_path(repo, file);
    let tagged_in_file: Vec<&LinkRecord> = records
        .iter()
        .filter(|record| record.tag == tag && record.file == rel && kind_matches(record, kind))
        .collect();
    if tagged_in_file.is_empty() {
        match kind {
            Some(kind) => bail!("no links match '{tag}' at '{target}' with kind '{kind}'"),
            None => bail!("no links match '{tag}' at '{target}'"),
        }
    }

    let files = BTreeSet::from([rel.clone()]);
    let resolved = resolve_files(repo, records, &files, false)?;
    let mut matched = Vec::new();
    let mut drifted = false;
    for item in resolved {
        if item.record.tag != tag || item.record.file != rel || !kind_matches(item.record, kind) {
            continue;
        }
        if item.status.covers_line(line) {
            matched.push((item.record.clone(), format_location(&rel, &item.status)));
        } else if item.status.is_changed() {
            drifted = true;
        }
    }

    if matched.is_empty() {
        if drifted {
            bail!(
                "no unmodified `{tag}` link covers {rel}:{line}; the anchor has drifted, use `himo unlink {tag} {rel}`"
            );
        }
        match kind {
            Some(kind) => bail!("no links match '{tag}' at '{target}' with kind '{kind}'"),
            None => bail!("no links match '{tag}' at '{target}'"),
        }
    }

    if kind.is_none() && matched.len() > 1 {
        let listed = matched
            .iter()
            .map(|(record, loc)| format!("  {}  {loc}", record.node_kind))
            .collect::<Vec<_>>()
            .join("\n");
        bail!(
            "multiple `{tag}` links cover {rel}:{line}:\n{listed}\nre-run with `--kind <node_kind>` to remove one anchor, or pass `{rel}` without `:line` to unlink every anchor in that file"
        );
    }

    let matched_lines: BTreeSet<String> = matched.iter().map(|(record, _)| record.line()).collect();
    Ok(records
        .iter()
        .filter(|record| !matched_lines.contains(&record.line()))
        .cloned()
        .collect())
}

fn kind_matches(record: &LinkRecord, kind: Option<&str>) -> bool {
    kind.is_none_or(|want| record.node_kind == want)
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
