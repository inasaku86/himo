use crate::links::{LinkRecord, Scope};
use crate::parse::{
    enclosing_ancestors, find_kind_hash, find_kind_hash_inside, find_kind_scope_hash, format_range,
    is_scope_body_kind, kind_hash_matches, NodeHit, ParsedFile,
};
use anyhow::{anyhow, bail, Result};

pub fn record_for_hit(
    tag: &str,
    file: &str,
    parsed: &ParsedFile,
    chosen: &NodeHit,
    scope: Option<&str>,
) -> Result<LinkRecord> {
    let resolved = resolve_scope(parsed, file, chosen, scope)?;
    Ok(LinkRecord {
        tag: tag.to_string(),
        file: file.to_string(),
        node_kind: chosen.kind.clone(),
        hash: chosen.hash.clone(),
        scope: resolved,
    })
}

pub fn resolve_scope(
    parsed: &ParsedFile,
    file: &str,
    chosen: &NodeHit,
    requested: Option<&str>,
) -> Result<Option<Scope>> {
    let global = find_kind_hash(parsed, &chosen.kind, &chosen.hash)?;
    if requested.is_none() && global.len() == 1 {
        return Ok(None);
    }
    let ancestors = enclosing_ancestors(parsed, chosen)?;
    if let Some(want) = requested {
        let ancestor = ancestors
            .iter()
            .find(|ancestor| ancestor.kind == want)
            .ok_or_else(|| {
                anyhow!(
                    "no enclosing `{want}` node around ({}, {}) in {file}",
                    chosen.kind,
                    chosen.hash
                )
            })?;
        return scope_if_unique(parsed, file, chosen, ancestor, true);
    }
    if global.len() <= 1 {
        return Ok(None);
    }
    for ancestor in &ancestors {
        if is_scope_body_kind(&ancestor.kind) {
            continue;
        }
        if let Some(scope) = scope_if_unique(parsed, file, chosen, ancestor, false)? {
            return Ok(Some(scope));
        }
    }
    bail!(
        "({}, {}) is not unique in {file} ({} matches) and no unique enclosing scope disambiguates it",
        chosen.kind,
        chosen.hash,
        global.len()
    );
}

fn scope_if_unique(
    parsed: &ParsedFile,
    file: &str,
    chosen: &NodeHit,
    ancestor: &NodeHit,
    required: bool,
) -> Result<Option<Scope>> {
    let scope_matches = find_kind_scope_hash(parsed, &ancestor.kind, &ancestor.scope_hash)?;
    if scope_matches.len() != 1 {
        if required {
            bail!(
                "scope ({}, {}) is not unique in {file} ({} matches)",
                ancestor.kind,
                ancestor.scope_hash,
                scope_matches.len()
            );
        }
        return Ok(None);
    }
    let inside = find_kind_hash_inside(parsed, &chosen.kind, &chosen.hash, ancestor)?;
    if inside.len() != 1 {
        if required {
            bail!(
                "({}, {}) is not unique inside scope {}:{} in {file} ({} matches)",
                chosen.kind,
                chosen.hash,
                ancestor.kind,
                ancestor.scope_hash,
                inside.len()
            );
        }
        return Ok(None);
    }
    Ok(Some(Scope {
        kind: ancestor.kind.clone(),
        hash: ancestor.scope_hash.clone(),
    }))
}

pub fn auto_scope_kind(parsed: &ParsedFile, hit: &NodeHit) -> Result<Option<String>> {
    let global = kind_hash_matches(parsed, hit)?;
    if global == 1 {
        return Ok(None);
    }
    match resolve_scope(parsed, "", hit, None) {
        Ok(Some(scope)) => Ok(Some(scope.kind)),
        Ok(None) => Ok(None),
        Err(_) => Ok(None),
    }
}

pub fn pick_narrowest_scopable(parsed: &ParsedFile, hits: &[NodeHit]) -> Result<Option<NodeHit>> {
    // Body-only wrappers (`body`, `statement_block`, …) often share a span with
    // the leaf they contain (`attribute`, `pair`). Prefer that leaf so `--match`
    // binds the assignment.
    if let Some(hit) = first_scopable(
        parsed,
        hits.iter().filter(|hit| !is_scope_body_kind(&hit.kind)),
    )? {
        return Ok(Some(hit));
    }
    first_scopable(parsed, hits.iter())
}

fn first_scopable<'a, I>(parsed: &ParsedFile, hits: I) -> Result<Option<NodeHit>>
where
    I: IntoIterator<Item = &'a NodeHit>,
{
    for hit in hits {
        let matches = kind_hash_matches(parsed, hit)?;
        if matches == 1 {
            return Ok(Some(hit.clone()));
        }
        if auto_scope_kind(parsed, hit)?.is_some() {
            return Ok(Some(hit.clone()));
        }
    }
    Ok(None)
}

pub fn join_kinds(hits: &[NodeHit]) -> String {
    hits.iter()
        .map(|h| h.kind.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn join_kind_ranges(hits: &[NodeHit]) -> String {
    hits.iter()
        .map(|h| format!("{}:{}", h.kind, format_range(h.start_line, h.end_line)))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn uniqueness_label(parsed: &ParsedFile, hit: &NodeHit) -> Result<(bool, String)> {
    let matches = kind_hash_matches(parsed, hit)?;
    let scoped = if matches == 1 {
        None
    } else {
        auto_scope_kind(parsed, hit)?
    };
    let uniqueness = if matches == 1 {
        "[unique]".to_string()
    } else if let Some(kind) = &scoped {
        format!("[unique via scope {kind}]")
    } else {
        format!("[{matches} matches]")
    };
    Ok((matches != 1 && scoped.is_none(), uniqueness))
}

pub fn format_candidates(parsed: &ParsedFile, hits: &[NodeHit]) -> Result<String> {
    let mut rows = Vec::new();
    for hit in hits {
        let (not_unique, uniqueness) = uniqueness_label(parsed, hit)?;
        rows.push((
            not_unique,
            format!(
                "  {}:{}  {uniqueness}",
                hit.kind,
                format_range(hit.start_line, hit.end_line)
            ),
        ));
    }
    rows.sort_by_key(|(not_unique, _)| *not_unique);
    Ok(rows
        .into_iter()
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join("\n"))
}

pub fn format_candidates_or_kinds(parsed: &ParsedFile, hits: &[NodeHit]) -> String {
    format_candidates(parsed, hits).unwrap_or_else(|_| join_kinds(hits))
}

pub fn find_enclosing_kind<'a>(hits: &'a [NodeHit], kind: &str) -> Option<&'a NodeHit> {
    hits.iter()
        .filter(|hit| hit.kind == kind)
        .min_by_key(|hit| (hit.end_byte.saturating_sub(hit.start_byte), hit.start_byte))
}
