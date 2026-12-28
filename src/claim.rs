use crate::anchor::{locate_record, locate_unique_hit, AnchorStatus};
use crate::links::LinkRecord;
use crate::parse::{NodeHit, ParsedFile};
use anyhow::Result;

#[derive(Clone)]
pub struct ClaimedAnchor {
    pub record: LinkRecord,
    pub hit: Option<NodeHit>,
}

/// Collect records in `file` that currently locate as unmodified.
///
/// `locate_record` errors are propagated. Used by `himo sync`.
pub fn claimed_unmodified(
    records: &[LinkRecord],
    file: &str,
    worktree: &str,
    parsed_now: Option<&ParsedFile>,
) -> Result<Vec<ClaimedAnchor>> {
    let mut claimed = Vec::new();
    for rec in records.iter().filter(|r| r.file == file) {
        if matches!(
            locate_record(rec, worktree, parsed_now)?,
            AnchorStatus::Unmodified { .. }
        ) {
            let hit = parsed_now.and_then(|parsed| locate_unique_hit(rec, parsed).ok().flatten());
            claimed.push(ClaimedAnchor {
                record: rec.clone(),
                hit,
            });
        }
    }
    Ok(claimed)
}

pub fn hit_is_claimed(hit: &NodeHit, claimed: &[ClaimedAnchor]) -> bool {
    claimed.iter().any(|claimed| {
        if let Some(claimed_hit) = &claimed.hit {
            claimed_hit.start_byte == hit.start_byte && claimed_hit.end_byte == hit.end_byte
        } else {
            claimed.record.node_kind == hit.kind && claimed.record.hash == hit.hash
        }
    })
}

/// Unique hits for unmodified records in `file`.
///
/// `locate_record` errors are ignored so `himo check -v` candidate listing
/// stays best-effort, matching the previous resolve path.
pub fn unique_unmodified_hits(
    records: &[LinkRecord],
    file: &str,
    source: &str,
    parsed: &ParsedFile,
) -> Vec<NodeHit> {
    records
        .iter()
        .filter(|record| record.file == file)
        .filter(|record| {
            matches!(
                locate_record(record, source, Some(parsed)),
                Ok(AnchorStatus::Unmodified { .. })
            )
        })
        .filter_map(|record| locate_unique_hit(record, parsed).ok().flatten())
        .collect()
}

pub fn hit_matches_claimed_span(hit: &NodeHit, claimed_hits: &[NodeHit]) -> bool {
    claimed_hits.iter().any(|claimed_hit| {
        claimed_hit.start_byte == hit.start_byte && claimed_hit.end_byte == hit.end_byte
    })
}

/// Line spans of unmodified records. Used by `himo unlinked`.
pub fn unmodified_line_spans(
    records: &[&LinkRecord],
    source: &str,
    parsed: Option<&ParsedFile>,
) -> Result<Vec<(usize, usize)>> {
    let mut spans = Vec::new();
    for record in records {
        if let AnchorStatus::Unmodified {
            start_line,
            end_line,
        } = locate_record(record, source, parsed)?
        {
            spans.push((start_line, end_line));
        }
    }
    Ok(spans)
}

pub fn span_covers_hit(spans: &[(usize, usize)], hit: &NodeHit) -> bool {
    spans
        .iter()
        .any(|(start, end)| *start <= hit.start_line && hit.end_line <= *end)
}
