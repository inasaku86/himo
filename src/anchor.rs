use crate::fallback;
use crate::links::LinkRecord;
use crate::parse::{find_kind_hash, format_range, ParsedFile};
use anyhow::Result;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AnchorStatus {
    Unmodified { start_line: usize, end_line: usize },
    Changed,
}

pub fn locate_record(
    record: &LinkRecord,
    source: &str,
    parsed: Option<&ParsedFile>,
) -> Result<AnchorStatus> {
    if let Some(n) = record.is_lines_fallback() {
        let hits = fallback::find_windows(source, n, &record.hash);
        return Ok(match hits.as_slice() {
            [(start, end), ..] => AnchorStatus::Unmodified {
                start_line: *start,
                end_line: *end,
            },
            [] => AnchorStatus::Changed,
        });
    }
    let Some(parsed) = parsed else {
        return Ok(AnchorStatus::Changed);
    };
    let hits = find_kind_hash(parsed, &record.node_kind, &record.hash)?;
    Ok(match hits.as_slice() {
        [hit, ..] => AnchorStatus::Unmodified {
            start_line: hit.start_line,
            end_line: hit.end_line,
        },
        [] => AnchorStatus::Changed,
    })
}

pub fn format_location(file: &str, status: &AnchorStatus) -> String {
    match status {
        AnchorStatus::Unmodified {
            start_line,
            end_line,
        } => format!("{file}:{}", format_range(*start_line, *end_line)),
        AnchorStatus::Changed => file.to_string(),
    }
}
