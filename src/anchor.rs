use crate::fallback;
use crate::links::LinkRecord;
use crate::parse::{find_kind_hash, format_range, ParsedFile};
use anyhow::Result;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AnchorStatus {
    Unmodified {
        start_line: usize,
        end_line: usize,
    },
    Changed {
        start_line: Option<usize>,
        end_line: Option<usize>,
    },
}

impl AnchorStatus {
    pub fn changed() -> Self {
        Self::Changed {
            start_line: None,
            end_line: None,
        }
    }

    pub fn is_changed(&self) -> bool {
        matches!(self, Self::Changed { .. })
    }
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
            [] => AnchorStatus::changed(),
        });
    }
    let Some(parsed) = parsed else {
        return Ok(AnchorStatus::changed());
    };
    let hits = find_kind_hash(parsed, &record.node_kind, &record.hash)?;
    Ok(match hits.as_slice() {
        [hit, ..] => AnchorStatus::Unmodified {
            start_line: hit.start_line,
            end_line: hit.end_line,
        },
        [] => AnchorStatus::changed(),
    })
}

pub fn format_location(file: &str, status: &AnchorStatus) -> String {
    match status {
        AnchorStatus::Unmodified {
            start_line,
            end_line,
        }
        | AnchorStatus::Changed {
            start_line: Some(start_line),
            end_line: Some(end_line),
        } => format!("{file}:{}", format_range(*start_line, *end_line)),
        AnchorStatus::Changed { .. } => file.to_string(),
    }
}
