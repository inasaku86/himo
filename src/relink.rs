use crate::anchor::{locate_record, AnchorStatus};
use crate::fallback;
use crate::git::{self, repo_relative, repo_root};
use crate::grammar::language_for_path;
use crate::link::{join_kind_ranges, link_lines, parse_target, record_for_hit};
use crate::links::{self, LinkRecord};
use crate::parse::{enclosing_hits, ParseSession};
use anyhow::{anyhow, bail, Result};

pub fn run(
    tag: &str,
    target: &str,
    kind: Option<&str>,
    lines: Option<usize>,
    scope: Option<&str>,
) -> Result<()> {
    links::validate_tag(tag)?;
    if kind.is_some() && lines.is_some() {
        bail!("pass only one of --kind or --lines");
    }
    if scope.is_some() && lines.is_some() {
        bail!("--scope cannot be combined with --lines");
    }

    let repo = repo_root()?;
    let (file, line) = parse_target(target)?;
    let rel = repo_relative(&repo, &file)?;
    let source =
        git::read_worktree(&repo, &rel)?.ok_or_else(|| anyhow!("file not found: {rel}"))?;
    let line_count = fallback::normalized_lines(&source).len().max(1);
    if line == 0 || line > line_count {
        bail!("{rel}:{line} is outside the file (1-{line_count})");
    }

    let path = crate::links_path(&repo);
    let mut records = links::load_links(&path)?;
    let existing: Vec<LinkRecord> = records
        .iter()
        .filter(|record| record.tag == tag && record.file == rel)
        .cloned()
        .collect();
    if existing.is_empty() {
        bail!("no existing link for `{tag}` in `{rel}`; use `himo link {tag} {rel}:{line}`");
    }

    let old = select_existing(&existing, &source, &rel, kind, lines)?;
    let new_rec = build_replacement(tag, &rel, &source, line, kind, lines, scope, &old)?;

    records.retain(|record| record != &old);
    let printed = new_rec.line();
    records.push(new_rec);
    links::write_links(&path, &records)?;
    println!("relinked {printed}");
    Ok(())
}

fn select_existing(
    existing: &[LinkRecord],
    source: &str,
    file: &str,
    kind: Option<&str>,
    lines: Option<usize>,
) -> Result<LinkRecord> {
    if let Some(kind) = kind {
        return select_by_kind(existing, kind);
    }
    if let Some(n) = lines {
        return select_by_kind(existing, &format!("lines:{n}"));
    }
    if existing.len() == 1 {
        return Ok(existing[0].clone());
    }

    let parsed = crate::parse::parse_file(file, source)?;
    let mut drifted = Vec::new();
    for record in existing {
        match locate_record(record, source, parsed.as_ref())? {
            AnchorStatus::Changed { .. } | AnchorStatus::Ambiguous { .. } => {
                drifted.push(record.clone());
            }
            AnchorStatus::Unmodified { .. } => {}
        }
    }
    if drifted.len() == 1 {
        return Ok(drifted.remove(0));
    }
    bail!(
        "multiple `{tag}` links in `{file}`; pass --kind <node_kind>",
        tag = existing[0].tag,
        file = file
    );
}

fn select_by_kind(existing: &[LinkRecord], kind: &str) -> Result<LinkRecord> {
    let matched: Vec<_> = existing
        .iter()
        .filter(|record| record.node_kind == kind)
        .cloned()
        .collect();
    match matched.as_slice() {
        [record] => Ok(record.clone()),
        [] if existing.len() == 1 => Ok(existing[0].clone()),
        [] => bail!(
            "no `{kind}` link for `{}` in `{}`; pass --kind matching an existing record",
            existing[0].tag,
            existing[0].file
        ),
        many => bail!(
            "multiple `{kind}` links for `{}` in `{}` ({}); unlink extras first",
            existing[0].tag,
            existing[0].file,
            many.len()
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_replacement(
    tag: &str,
    file: &str,
    source: &str,
    line: usize,
    kind: Option<&str>,
    lines: Option<usize>,
    scope: Option<&str>,
    old: &LinkRecord,
) -> Result<LinkRecord> {
    if let Some(n) = lines {
        return link_lines(tag, file, source, line, n);
    }
    if let Some(kind) = kind {
        return link_kind_at(tag, file, source, line, kind, scope);
    }
    if let Some(n) = old.is_lines_fallback() {
        if scope.is_some() {
            bail!("--scope cannot be combined with --lines");
        }
        return link_lines(tag, file, source, line, n);
    }
    link_kind_at(tag, file, source, line, &old.node_kind, scope)
}

fn link_kind_at(
    tag: &str,
    file: &str,
    source: &str,
    line: usize,
    kind: &str,
    scope: Option<&str>,
) -> Result<LinkRecord> {
    let mut session = ParseSession::new()?;
    let Some(parsed) = session.parse_path(file, source)? else {
        if language_for_path(file).is_some() {
            bail!("grammar unavailable for {file}; use --lines <N>");
        }
        bail!("no Tree-sitter grammar available for {file}; use --lines <N>");
    };
    let hits = enclosing_hits(&parsed, line)?;
    if hits.is_empty() {
        bail!("no AST nodes enclose {file}:{line}");
    }
    let chosen = hits
        .iter()
        .find(|hit| hit.kind == kind)
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "no enclosing `{kind}` node at {file}:{line}; candidates: {}",
                join_kind_ranges(&hits)
            )
        })?;
    record_for_hit(tag, file, &parsed, &chosen, scope)
        .map_err(|err| anyhow!("{err}; candidates: {}", join_kind_ranges(&hits)))
}
