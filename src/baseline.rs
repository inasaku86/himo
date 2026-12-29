use crate::anchor::locate_record;
use crate::fallback;
use crate::git::{recent_commits, show_blob, show_head};
use crate::links::LinkRecord;
use crate::parse::{self, ParseSession};
use anyhow::Result;
use std::path::Path;

pub(crate) const HISTORY_LIMIT: usize = 20;

#[derive(Clone, Debug)]
pub struct Baseline {
    pub source: String,
    pub rev: Option<String>,
}

/// Find a committed blob that still contains `record`'s hash.
///
/// Prefers `HEAD`, then the most recent of the last 20 commits for that path.
pub fn find_baseline(repo: &Path, record: &LinkRecord) -> Result<Option<Baseline>> {
    let head_src = show_head(repo, &record.file)?;
    if let Some(head_src) = head_src.as_ref() {
        if source_has_hash(record, head_src)? {
            return Ok(Some(Baseline {
                source: head_src.clone(),
                rev: None,
            }));
        }
    }
    for commit in recent_commits(repo, &record.file, HISTORY_LIMIT)? {
        let Some(source) = show_blob(repo, &commit, &record.file)? else {
            continue;
        };
        if head_src.as_ref() == Some(&source) {
            continue;
        }
        if source_has_hash(record, &source)? {
            return Ok(Some(Baseline {
                source,
                rev: Some(commit),
            }));
        }
    }
    Ok(None)
}

pub fn source_has_hash(record: &LinkRecord, source: &str) -> Result<bool> {
    if let Some(n) = record.is_lines_fallback() {
        return Ok(!fallback::find_windows(source, n, &record.hash).is_empty());
    }
    let Some(parsed) = parse::parse_file(&record.file, source)? else {
        return Ok(false);
    };
    Ok(!locate_record(record, source, Some(&parsed))?.is_changed())
}

pub fn source_has_hash_in_session(
    session: &mut ParseSession,
    record: &LinkRecord,
    source: &str,
) -> Result<bool> {
    if let Some(n) = record.is_lines_fallback() {
        return Ok(!fallback::find_windows(source, n, &record.hash).is_empty());
    }
    let Some(parsed) = session.parse_path(&record.file, source)? else {
        return Ok(false);
    };
    Ok(!locate_record(record, source, Some(&parsed))?.is_changed())
}
