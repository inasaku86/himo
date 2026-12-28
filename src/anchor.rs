use crate::fallback;
use crate::links::LinkRecord;
use crate::parse::{
    find_kind_hash, find_kind_hash_inside, find_kind_scope_hash, format_range, NodeHit, ParsedFile,
};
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
    Ambiguous {
        spans: Vec<(usize, usize)>,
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

    pub fn is_ambiguous(&self) -> bool {
        matches!(self, Self::Ambiguous { .. })
    }

    pub fn needs_attention(&self) -> bool {
        self.is_changed() || self.is_ambiguous()
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Unmodified { .. } => "unchanged",
            Self::Changed { .. } => "changed",
            Self::Ambiguous { .. } => "ambiguous",
        }
    }

    pub fn covers_line(&self, line: usize) -> bool {
        match self {
            Self::Unmodified {
                start_line,
                end_line,
            } => *start_line <= line && line <= *end_line,
            Self::Ambiguous { spans } => spans
                .iter()
                .any(|(start_line, end_line)| *start_line <= line && line <= *end_line),
            Self::Changed { .. } => false,
        }
    }
}

fn status_from_spans(mut spans: Vec<(usize, usize)>) -> AnchorStatus {
    spans.sort_unstable();
    match spans.as_slice() {
        [] => AnchorStatus::changed(),
        [(start_line, end_line)] => AnchorStatus::Unmodified {
            start_line: *start_line,
            end_line: *end_line,
        },
        _ => AnchorStatus::Ambiguous { spans },
    }
}

pub fn locate_hits(record: &LinkRecord, parsed: &ParsedFile) -> Result<Vec<NodeHit>> {
    let Some(scope) = &record.scope else {
        return find_kind_hash(parsed, &record.node_kind, &record.hash);
    };
    let scopes = find_kind_scope_hash(parsed, &scope.kind, &scope.hash)?;
    match scopes.as_slice() {
        [] => Ok(Vec::new()),
        [scope_hit] => find_kind_hash_inside(parsed, &record.node_kind, &record.hash, scope_hit),
        many => {
            let mut hits = Vec::new();
            for scope_hit in many {
                hits.extend(find_kind_hash_inside(
                    parsed,
                    &record.node_kind,
                    &record.hash,
                    scope_hit,
                )?);
            }
            if hits.is_empty() {
                Ok(many.to_vec())
            } else {
                Ok(hits)
            }
        }
    }
}

pub fn locate_unique_hit(record: &LinkRecord, parsed: &ParsedFile) -> Result<Option<NodeHit>> {
    if let Some(scope) = &record.scope {
        let scopes = find_kind_scope_hash(parsed, &scope.kind, &scope.hash)?;
        if scopes.len() != 1 {
            return Ok(None);
        }
    }
    let hits = locate_hits(record, parsed)?;
    Ok(match hits.as_slice() {
        [hit] => Some(hit.clone()),
        _ => None,
    })
}

pub fn locate_record(
    record: &LinkRecord,
    source: &str,
    parsed: Option<&ParsedFile>,
) -> Result<AnchorStatus> {
    if let Some(n) = record.is_lines_fallback() {
        return Ok(status_from_spans(fallback::find_windows(
            source,
            n,
            &record.hash,
        )));
    }
    let Some(parsed) = parsed else {
        return Ok(AnchorStatus::changed());
    };
    if let Some(scope) = &record.scope {
        let scopes = find_kind_scope_hash(parsed, &scope.kind, &scope.hash)?;
        match scopes.as_slice() {
            [] => return Ok(AnchorStatus::changed()),
            [_] => {}
            many => {
                return Ok(AnchorStatus::Ambiguous {
                    spans: many
                        .iter()
                        .map(|hit| (hit.start_line, hit.end_line))
                        .collect(),
                });
            }
        }
    }
    let hits = locate_hits(record, parsed)?;
    Ok(status_from_spans(
        hits.into_iter()
            .map(|hit| (hit.start_line, hit.end_line))
            .collect(),
    ))
}

pub fn format_spans(spans: &[(usize, usize)]) -> String {
    spans
        .iter()
        .map(|(start, end)| format_range(*start, *end))
        .collect::<Vec<_>>()
        .join(",")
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
        AnchorStatus::Ambiguous { spans } if !spans.is_empty() => {
            format!("{file}:{}", format_spans(spans))
        }
        AnchorStatus::Changed { .. } | AnchorStatus::Ambiguous { .. } => file.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::hash_text;
    use crate::parse::parse_file;
    use std::sync::Once;

    fn init_test_grammars() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            if std::env::var_os("HIMO_GRAMMAR_DIR").is_none() {
                std::env::set_var(
                    "HIMO_GRAMMAR_DIR",
                    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/grammars"),
                );
            }
            if std::env::var_os("HIMO_OFFLINE").is_none() {
                std::env::set_var("HIMO_OFFLINE", "1");
            }
        });
    }

    fn lines_record(hash: &str) -> LinkRecord {
        LinkRecord {
            tag: "notes.block".into(),
            file: "notes/contract.txt".into(),
            node_kind: "lines:1".into(),
            hash: hash.into(),
            scope: None,
        }
    }

    fn ast_record(kind: &str, hash: &str) -> LinkRecord {
        LinkRecord {
            tag: "spec.item".into(),
            file: "docs/spec.md".into(),
            node_kind: kind.into(),
            hash: hash.into(),
            scope: None,
        }
    }

    #[test]
    fn helper_methods_distinguish_status() {
        let unmodified = AnchorStatus::Unmodified {
            start_line: 3,
            end_line: 5,
        };
        let changed = AnchorStatus::changed();
        let ambiguous = AnchorStatus::Ambiguous {
            spans: vec![(3, 3), (12, 12)],
        };

        assert!(!unmodified.is_changed());
        assert!(!unmodified.is_ambiguous());
        assert!(!unmodified.needs_attention());
        assert_eq!(unmodified.label(), "unchanged");
        assert!(unmodified.covers_line(4));
        assert!(!unmodified.covers_line(6));

        assert!(changed.is_changed());
        assert!(!changed.is_ambiguous());
        assert!(changed.needs_attention());
        assert_eq!(changed.label(), "changed");
        assert!(!changed.covers_line(3));

        assert!(!ambiguous.is_changed());
        assert!(ambiguous.is_ambiguous());
        assert!(ambiguous.needs_attention());
        assert_eq!(ambiguous.label(), "ambiguous");
        assert!(ambiguous.covers_line(3));
        assert!(ambiguous.covers_line(12));
        assert!(!ambiguous.covers_line(7));
    }

    #[test]
    fn format_location_lists_every_ambiguous_span() {
        let single = AnchorStatus::Ambiguous {
            spans: vec![(3, 3), (12, 12)],
        };
        assert_eq!(
            format_location("docs/spec.md", &single),
            "docs/spec.md:3,12"
        );

        let ranges = AnchorStatus::Ambiguous {
            spans: vec![(3, 5), (10, 12)],
        };
        assert_eq!(
            format_location("docs/spec.md", &ranges),
            "docs/spec.md:3-5,10-12"
        );
    }

    #[test]
    fn lines_fallback_reports_ambiguous_duplicates() {
        let unique = "alpha\nbravo\ncharlie\n";
        let hash = hash_text("bravo");
        let record = lines_record(&hash);

        assert_eq!(
            locate_record(&record, unique, None).unwrap(),
            AnchorStatus::Unmodified {
                start_line: 2,
                end_line: 2,
            }
        );

        let duplicated = "alpha\nbravo\ncharlie\nbravo\n";
        assert_eq!(
            locate_record(&record, duplicated, None).unwrap(),
            AnchorStatus::Ambiguous {
                spans: vec![(2, 2), (4, 4)],
            }
        );

        let missing = "alpha\ncharlie\n";
        assert!(locate_record(&record, missing, None).unwrap().is_changed());
    }

    #[test]
    fn scoped_anchor_distinguishes_duplicate_leaves() {
        init_test_grammars();
        let source = "\
resource \"aws_instance\" \"staging\" {
  timeout = \"3600s\"
}

resource \"aws_instance\" \"prod\" {
  timeout = \"3600s\"
}
";
        let parsed = parse_file("infra/main.tf", source)
            .unwrap()
            .expect("terraform grammar");
        let hits = crate::parse::all_named_hits(&parsed).unwrap();
        let leaf = hits
            .iter()
            .find(|hit| hit.kind == "attribute" && hit.start_line == 2)
            .expect("staging attribute");
        let scope = crate::parse::enclosing_ancestor_of_kind(&parsed, leaf, "block")
            .unwrap()
            .expect("staging block");
        let record = LinkRecord {
            tag: "tf.staging".into(),
            file: "infra/main.tf".into(),
            node_kind: "attribute".into(),
            hash: leaf.hash.clone(),
            scope: Some(crate::links::Scope {
                kind: scope.kind.clone(),
                hash: scope.scope_hash.clone(),
            }),
        };
        assert_eq!(
            locate_record(&record, source, Some(&parsed)).unwrap(),
            AnchorStatus::Unmodified {
                start_line: 2,
                end_line: 2,
            }
        );

        let edited = "\
resource \"aws_instance\" \"staging\" {
  timeout = \"1800s\"
}

resource \"aws_instance\" \"prod\" {
  timeout = \"3600s\"
}
";
        let parsed_edited = parse_file("infra/main.tf", edited)
            .unwrap()
            .expect("terraform grammar");
        assert!(locate_record(&record, edited, Some(&parsed_edited))
            .unwrap()
            .is_changed());

        let unrelated = "\
resource \"aws_instance\" \"staging\" {
  timeout = \"3600s\"
  cpu_idle = true
}

resource \"aws_instance\" \"prod\" {
  timeout = \"3600s\"
}
";
        let parsed_unrelated = parse_file("infra/main.tf", unrelated)
            .unwrap()
            .expect("terraform grammar");
        assert_eq!(
            locate_record(&record, unrelated, Some(&parsed_unrelated)).unwrap(),
            AnchorStatus::Unmodified {
                start_line: 2,
                end_line: 2,
            }
        );
    }

    #[test]
    fn ast_anchor_reports_ambiguous_duplicates() {
        init_test_grammars();
        let unique = "\
# Spec

## First
- unique-item

## Second
- other
";
        let parsed = parse_file("docs/spec.md", unique)
            .unwrap()
            .expect("markdown grammar");
        let hash = crate::parse::all_named_hits(&parsed)
            .unwrap()
            .into_iter()
            .find(|hit| hit.kind == "list_item" && hit.start_line == 4)
            .expect("list_item at line 4")
            .hash;
        let record = ast_record("list_item", &hash);

        assert_eq!(
            locate_record(&record, unique, Some(&parsed)).unwrap(),
            AnchorStatus::Unmodified {
                start_line: 4,
                end_line: 5,
            }
        );

        let duplicated = "\
# Spec

## First
- unique-item

## Second
- other

## Third
- unique-item

";
        let parsed_dup = parse_file("docs/spec.md", duplicated)
            .unwrap()
            .expect("markdown grammar");
        assert_eq!(
            locate_record(&record, duplicated, Some(&parsed_dup)).unwrap(),
            AnchorStatus::Ambiguous {
                spans: vec![(4, 5), (10, 11)],
            }
        );
    }
}
