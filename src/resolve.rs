use crate::anchor::{format_location, locate_record, AnchorStatus};
use crate::git::read_worktree;
use crate::links::LinkRecord;
use crate::parse;
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub struct Resolved<'a> {
    pub record: &'a LinkRecord,
    pub status: AnchorStatus,
}

pub fn resolve_files<'a>(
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

pub fn print_tag_block(tag: &str, mut items: Vec<Resolved<'_>>) {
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

pub fn print_tags<'a>(resolved: Vec<Resolved<'a>>, tags: Option<&BTreeSet<&str>>) {
    for (tag, items) in group_by_tag(resolved) {
        if tags.is_some_and(|keep| !keep.contains(tag)) {
            continue;
        }
        print_tag_block(tag, items);
    }
}
