use crate::fallback;
use crate::git::{self, repo_relative, repo_root};
use crate::grammar::language_for_path;
use crate::links::{self, LinkRecord};
use crate::parse::{
    enclosing_hits, format_range, kind_hash_matches, NodeHit, ParseSession, ParsedFile,
};
use crate::prompt::{self, parse_usize_or_default};
use crate::scope::{
    auto_scope_kind, find_enclosing_kind, format_candidates, format_candidates_or_kinds,
    pick_narrowest_scopable, record_for_hit,
};
use crate::target::{ensure_line_in_source, parse_target, validate_link_flags};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashMap;
use std::io::{self, Read};
use std::path::Path;

pub fn run(
    tag: &str,
    target: &str,
    kind: Option<&str>,
    lines: Option<usize>,
    scope: Option<&str>,
) -> Result<()> {
    links::validate_tag(tag)?;
    validate_link_flags(kind, lines, scope)?;
    let repo = repo_root()?;
    let mut resolver = Resolver::new(&repo)?;
    let record = resolver.resolve_target(tag, target, kind, lines, scope, true)?;
    write_records(&repo, vec![record], false)
}

pub fn run_batch(path: &str) -> Result<()> {
    let text = read_batch_input(path)?;
    let (entries, mut errors) = parse_batch_entries(&text);
    let repo = repo_root()?;
    let mut resolver = Resolver::new(&repo)?;
    let mut records = Vec::new();
    for entry in &entries {
        match resolver.resolve_entry(entry, false) {
            Ok(record) => records.push(record),
            Err(err) => errors.push(format!("line {}: {err:#}", entry.line_no)),
        }
    }
    if !errors.is_empty() {
        errors.sort_by_key(|msg| batch_error_line(msg));
        bail!(
            "batch link failed; `links` was not modified:\n{}",
            errors.join("\n")
        );
    }
    write_records(&repo, records, true)
}

fn batch_error_line(msg: &str) -> usize {
    msg.strip_prefix("line ")
        .and_then(|rest| rest.split(':').next())
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(usize::MAX)
}

#[allow(clippy::too_many_arguments)]
pub fn run_match(
    tag: &str,
    file: &str,
    substring: &str,
    kind: Option<&str>,
    lines: Option<usize>,
    scope: Option<&str>,
) -> Result<()> {
    if substring.is_empty() {
        bail!("--match substring must not be empty");
    }
    if file.contains(':') && parse_target(file).is_ok() {
        bail!("--match takes `<file>`, not `<file>:<line>`");
    }
    validate_match_tag(tag)?;
    validate_link_flags(kind, lines, scope)?;

    let repo = repo_root()?;
    let rel = repo_relative(&repo, file)?;
    let source =
        git::read_worktree(&repo, &rel)?.ok_or_else(|| anyhow!("file not found: {rel}"))?;
    let matching_lines = matching_line_numbers(&source, substring);
    if matching_lines.is_empty() {
        bail!("no lines in {rel} contain `{substring}`");
    }

    let mut resolver = Resolver::new(&repo)?;
    let mut resolved = Vec::new();
    let mut errors = Vec::new();
    let mut seen_nodes = Vec::new();
    for line in matching_lines {
        match resolver.resolve_match_line(&rel, &source, line, substring, kind, lines, scope) {
            Ok((record, node_key)) => {
                if seen_nodes.iter().any(|seen| seen == &node_key) {
                    continue;
                }
                seen_nodes.push(node_key);
                resolved.push(record);
            }
            Err(err) => errors.push(format!("{rel}:{line}: {err:#}")),
        }
    }
    if !errors.is_empty() {
        bail!(
            "match link failed; `links` was not modified:\n{}",
            errors.join("\n")
        );
    }

    let mut records = Vec::new();
    for (idx, mut record) in resolved.into_iter().enumerate() {
        record.tag = expand_match_tag(tag, idx + 1)?;
        records.push(record);
    }
    write_records(&repo, records, true)
}

fn validate_match_tag(tag: &str) -> Result<()> {
    if tag.contains("{n}") {
        let probe = tag.replace("{n}", "1");
        links::validate_tag(&probe)
    } else {
        links::validate_tag(tag)
    }
}

fn expand_match_tag(tag: &str, n: usize) -> Result<String> {
    let expanded = if tag.contains("{n}") {
        tag.replace("{n}", &n.to_string())
    } else {
        tag.to_string()
    };
    links::validate_tag(&expanded)?;
    Ok(expanded)
}

fn matching_line_numbers(source: &str, substring: &str) -> Vec<usize> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(substring))
        .map(|(idx, _)| idx + 1)
        .collect()
}

/// Byte span of the first `substring` occurrence on 1-based `line`.
fn match_byte_span(source: &str, line: usize, substring: &str) -> Option<(usize, usize)> {
    let mut current = 1usize;
    let mut start = 0usize;
    for (idx, ch) in source.char_indices() {
        if current == line {
            let line_end = source[idx..]
                .find('\n')
                .map(|offset| idx + offset)
                .unwrap_or(source.len());
            let pos = source[idx..line_end].find(substring)?;
            return Some((idx + pos, idx + pos + substring.len()));
        }
        if ch == '\n' {
            current += 1;
            start = idx + ch.len_utf8();
        }
    }
    if current == line {
        let pos = source[start..].find(substring)?;
        return Some((start + pos, start + pos + substring.len()));
    }
    None
}

fn read_batch_input(path: &str) -> Result<String> {
    if path == "-" {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .context("read batch input from stdin")?;
        Ok(buf)
    } else {
        std::fs::read_to_string(path).with_context(|| format!("read batch file {path}"))
    }
}

#[derive(Debug)]
struct BatchEntry {
    line_no: usize,
    tag: String,
    target: String,
    kind: Option<String>,
    lines: Option<usize>,
    scope: Option<String>,
}

fn parse_batch_entries(text: &str) -> (Vec<BatchEntry>, Vec<String>) {
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        match parse_batch_line(line_no, raw) {
            Ok(entry) => entries.push(entry),
            Err(err) => errors.push(format!("line {line_no}: {err:#}")),
        }
    }
    (entries, errors)
}

fn parse_batch_line(line_no: usize, raw: &str) -> Result<BatchEntry> {
    if raw.contains('\t') {
        parse_batch_tsv(line_no, raw)
    } else {
        parse_batch_flags(line_no, raw)
    }
}

fn parse_batch_tsv(line_no: usize, raw: &str) -> Result<BatchEntry> {
    let cols: Vec<&str> = raw.split('\t').map(str::trim).collect();
    if cols.len() < 2 || cols.len() > 4 {
        bail!(
            "expected `<tag>\\t<file>:<line>[\\t<kind>[\\t<scope>]]`, got {} column(s)",
            cols.len()
        );
    }
    if cols[0].is_empty() || cols[1].is_empty() {
        bail!("tag and `<file>:<line>` must not be empty");
    }
    links::validate_tag(cols[0])?;
    parse_target(cols[1])?;
    let kind = cols
        .get(2)
        .copied()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let scope = cols
        .get(3)
        .copied()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if scope.is_some() && kind.is_none() {
        bail!("tab-separated scope requires a kind column");
    }
    Ok(BatchEntry {
        line_no,
        tag: cols[0].to_string(),
        target: cols[1].to_string(),
        kind,
        lines: None,
        scope,
    })
}

fn parse_batch_flags(line_no: usize, raw: &str) -> Result<BatchEntry> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.len() < 2 {
        bail!("expected `<tag> <file>:<line> [--kind <kind>] [--scope <scope>] [--lines <N>]`");
    }
    links::validate_tag(tokens[0])?;
    parse_target(tokens[1])?;
    let mut kind = None;
    let mut lines = None;
    let mut scope = None;
    let mut i = 2;
    while i < tokens.len() {
        match tokens[i] {
            "--kind" => {
                let value = flag_value(tokens.get(i + 1).copied(), "--kind")?;
                if kind.is_some() {
                    bail!("duplicate --kind");
                }
                kind = Some(value.to_string());
                i += 2;
            }
            "--scope" => {
                let value = flag_value(tokens.get(i + 1).copied(), "--scope")?;
                if scope.is_some() {
                    bail!("duplicate --scope");
                }
                scope = Some(value.to_string());
                i += 2;
            }
            "--lines" => {
                let value = flag_value(tokens.get(i + 1).copied(), "--lines")?;
                if lines.is_some() {
                    bail!("duplicate --lines");
                }
                let n: usize = value
                    .parse()
                    .with_context(|| format!("invalid --lines value `{value}`"))?;
                lines = Some(n);
                i += 2;
            }
            other => bail!("unexpected token `{other}`"),
        }
    }
    validate_link_flags(kind.as_deref(), lines, scope.as_deref())?;
    Ok(BatchEntry {
        line_no,
        tag: tokens[0].to_string(),
        target: tokens[1].to_string(),
        kind,
        lines,
        scope,
    })
}

fn flag_value<'a>(value: Option<&'a str>, flag: &str) -> Result<&'a str> {
    match value {
        Some(value) if !value.starts_with("--") => Ok(value),
        _ => bail!("{flag} requires a value"),
    }
}

struct CachedFile {
    source: String,
    parsed: Option<ParsedFile>,
}

struct Resolver<'a> {
    repo: &'a Path,
    session: ParseSession,
    files: HashMap<String, CachedFile>,
}

impl<'a> Resolver<'a> {
    fn new(repo: &'a Path) -> Result<Self> {
        Ok(Self {
            repo,
            session: ParseSession::new()?,
            files: HashMap::new(),
        })
    }

    fn resolve_entry(&mut self, entry: &BatchEntry, interactive: bool) -> Result<LinkRecord> {
        self.resolve_target(
            &entry.tag,
            &entry.target,
            entry.kind.as_deref(),
            entry.lines,
            entry.scope.as_deref(),
            interactive,
        )
    }

    fn resolve_target(
        &mut self,
        tag: &str,
        target: &str,
        kind: Option<&str>,
        lines: Option<usize>,
        scope: Option<&str>,
        interactive: bool,
    ) -> Result<LinkRecord> {
        let (file, line) = parse_target(target)?;
        let rel = repo_relative(self.repo, &file)?;
        self.ensure_loaded(&rel)?;
        let cached = self.files.get(&rel).expect("cached file");
        ensure_line_in_source(&rel, &cached.source, line)?;
        resolve_cached(tag, &rel, cached, line, kind, lines, scope, interactive)
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_match_line(
        &mut self,
        rel: &str,
        source: &str,
        line: usize,
        substring: &str,
        kind: Option<&str>,
        lines: Option<usize>,
        scope: Option<&str>,
    ) -> Result<(LinkRecord, NodeKey)> {
        self.ensure_loaded(rel)?;
        let cached = self.files.get(rel).expect("cached file");
        if let Some(n) = lines {
            let record = link_lines("", rel, source, line, n)?;
            return Ok((
                record,
                NodeKey {
                    kind: format!("lines:{n}"),
                    start_byte: line,
                    end_byte: line + n,
                },
            ));
        }
        let parsed = require_parsed_for_match(cached, rel, kind, scope)?;
        let mut hits = enclosing_hits(parsed, line)?;
        if hits.is_empty() {
            bail!("no AST nodes enclose {rel}:{line}");
        }
        if kind.is_none() {
            let Some((match_start, match_end)) = match_byte_span(source, line, substring) else {
                bail!("no `{substring}` match at {rel}:{line}");
            };
            hits.retain(|hit| hit.start_byte <= match_start && hit.end_byte >= match_end);
            if hits.is_empty() {
                bail!("no AST node at {rel}:{line} covers the matched text `{substring}`");
            }
        }
        let chosen = select_match_hit(parsed, &hits, rel, line, kind)?;
        let record = record_for_hit("", rel, parsed, &chosen, scope)?;
        Ok((
            record,
            NodeKey {
                kind: chosen.kind,
                start_byte: chosen.start_byte,
                end_byte: chosen.end_byte,
            },
        ))
    }

    fn ensure_loaded(&mut self, rel: &str) -> Result<()> {
        if self.files.contains_key(rel) {
            return Ok(());
        }
        let source =
            git::read_worktree(self.repo, rel)?.ok_or_else(|| anyhow!("file not found: {rel}"))?;
        let parsed = self.session.parse_path(rel, &source)?;
        self.files
            .insert(rel.to_string(), CachedFile { source, parsed });
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct NodeKey {
    kind: String,
    start_byte: usize,
    end_byte: usize,
}

fn require_parsed_for_match<'a>(
    cached: &'a CachedFile,
    rel: &str,
    kind: Option<&str>,
    scope: Option<&str>,
) -> Result<&'a ParsedFile> {
    if let Some(parsed) = cached.parsed.as_ref() {
        return Ok(parsed);
    }
    if kind.is_some() {
        bail!(
            "no Tree-sitter grammar available for {rel}; use --lines <N> or omit --kind to fall back"
        );
    }
    if scope.is_some() {
        bail!("--scope requires a Tree-sitter AST node; {rel} has no grammar");
    }
    bail!("{rel}: grammar unavailable; pass --lines <N> to link a sliding window");
}

fn select_match_hit(
    parsed: &ParsedFile,
    hits: &[NodeHit],
    rel: &str,
    line: usize,
    kind: Option<&str>,
) -> Result<NodeHit> {
    if let Some(kind) = kind {
        return find_enclosing_kind(hits, kind).cloned().ok_or_else(|| {
            anyhow!(
                "no enclosing `{kind}` node at {rel}:{line}; candidates:\n{}",
                format_candidates_or_kinds(parsed, hits)
            )
        });
    }
    pick_narrowest_scopable(parsed, hits)?.ok_or_else(|| {
        anyhow!(
            "no unique or auto-scopable node covers {rel}:{line}; candidates:\n{}",
            format_candidates_or_kinds(parsed, hits)
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn resolve_cached(
    tag: &str,
    rel: &str,
    cached: &CachedFile,
    line: usize,
    kind: Option<&str>,
    lines: Option<usize>,
    scope: Option<&str>,
    interactive: bool,
) -> Result<LinkRecord> {
    if let Some(n) = lines {
        return link_lines(tag, rel, &cached.source, line, n);
    }
    match cached.parsed.as_ref() {
        Some(parsed) => link_ast(tag, rel, parsed, line, kind, scope, interactive),
        None => {
            if kind.is_some() {
                bail!(
                    "no Tree-sitter grammar available for {rel}; use --lines <N> or omit --kind to fall back"
                );
            }
            if scope.is_some() {
                bail!("--scope requires a Tree-sitter AST node; {rel} has no grammar");
            }
            let n = if interactive {
                pick_lines_fallback(rel, line)?
            } else if language_for_path(rel).is_some() {
                bail!("{rel}: grammar unavailable; pass --lines <N> to link a sliding window");
            } else {
                bail!("{rel}: unsupported extension; pass --lines <N> to link a sliding window");
            };
            link_lines(tag, rel, &cached.source, line, n)
        }
    }
}

fn write_records(repo: &Path, records: Vec<LinkRecord>, summary: bool) -> Result<()> {
    let path = crate::links_path(repo);
    let mut existing = links::load_links(&path)?;
    let mut added = 0usize;
    let mut already = 0usize;
    let mut printed = Vec::new();
    for record in records {
        if existing.iter().any(|current| current == &record) {
            already += 1;
            println!("already linked: {}", record.line());
            if !summary {
                return Ok(());
            }
            continue;
        }
        if printed.iter().any(|seen: &LinkRecord| seen == &record) {
            continue;
        }
        println!("linked {}", record.line());
        printed.push(record.clone());
        existing.push(record);
        added += 1;
    }
    if added > 0 {
        links::write_links(&path, &existing)?;
    }
    if summary {
        if already == 0 {
            println!("linked {added} record(s)");
        } else {
            println!("linked {added} record(s), {already} already linked");
        }
    }
    Ok(())
}

pub(crate) fn link_lines(
    tag: &str,
    file: &str,
    source: &str,
    line: usize,
    n: usize,
) -> Result<LinkRecord> {
    if n == 0 {
        bail!("--lines must be >= 1");
    }
    let hash = fallback::hash_window_at(source, line, n)
        .ok_or_else(|| anyhow!("{file}:{line} does not have {n} lines starting at that line"))?;
    let count = fallback::count_windows(source, n, &hash);
    if count != 1 {
        bail!(
            "(lines:{n}, {hash}) is not unique in {file} ({count} matches); pick a larger window or a different line"
        );
    }
    Ok(LinkRecord {
        tag: tag.to_string(),
        file: file.to_string(),
        node_kind: format!("lines:{n}"),
        hash,
        scope: None,
    })
}

fn link_ast(
    tag: &str,
    file: &str,
    parsed: &ParsedFile,
    line: usize,
    kind: Option<&str>,
    scope: Option<&str>,
    interactive: bool,
) -> Result<LinkRecord> {
    let hits = enclosing_hits(parsed, line)?;
    if hits.is_empty() {
        bail!("no AST nodes enclose {file}:{line}");
    }
    let chosen = if let Some(kind) = kind {
        find_enclosing_kind(&hits, kind).cloned().ok_or_else(|| {
            anyhow!(
                "no enclosing `{kind}` node at {file}:{line}; candidates:\n{}",
                format_candidates_or_kinds(parsed, &hits)
            )
        })?
    } else if interactive && prompt::stdin_is_tty() {
        pick_interactive(file, line, parsed, &hits)?
    } else {
        bail!(
            "stdin is not a TTY; pass --kind <node_kind> or --lines <N>. candidates:\n{}",
            format_candidates(parsed, &hits)?
        );
    };

    record_for_hit(tag, file, parsed, &chosen, scope)
}

fn pick_interactive(
    file: &str,
    line: usize,
    parsed: &ParsedFile,
    hits: &[NodeHit],
) -> Result<NodeHit> {
    println!("Enclosing nodes at {file}:{line}:");
    for (i, hit) in hits.iter().enumerate() {
        let matches = kind_hash_matches(parsed, hit).unwrap_or(0);
        let scoped = if matches == 1 {
            None
        } else {
            auto_scope_kind(parsed, hit).ok().flatten()
        };
        let uniqueness = if matches == 1 {
            "[unique]".to_string()
        } else if let Some(kind) = scoped {
            format!("[unique via scope {kind}]")
        } else {
            format!("[{matches} matches]")
        };
        println!(
            "  {}) {:<20} lines {}  {uniqueness}",
            i + 1,
            hit.kind,
            format_range(hit.start_line, hit.end_line)
        );
    }
    let trimmed = prompt::read_line("Select [1]: ")?;
    let idx = parse_usize_or_default(&trimmed, 1, "invalid selection")?;
    hits.get(idx.saturating_sub(1))
        .cloned()
        .ok_or_else(|| anyhow!("selection {idx} is out of range"))
}

fn pick_lines_fallback(file: &str, line: usize) -> Result<usize> {
    let reason = if language_for_path(file).is_some() {
        "grammar unavailable"
    } else {
        "unsupported extension"
    };
    if prompt::stdin_is_tty() {
        println!("{file}: {reason}; falling back to lines:N");
        let trimmed = prompt::read_line(&format!("Window size N starting at line {line} [1]: "))?;
        parse_usize_or_default(&trimmed, 1, "invalid N")
    } else {
        bail!("{file}: {reason}; pass --lines <N> to link a sliding window");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flag_and_tsv_batch_lines() {
        let flags = parse_batch_line(
            1,
            "user.status docs/billing.md:5 --kind list --scope section",
        )
        .unwrap();
        assert_eq!(flags.tag, "user.status");
        assert_eq!(flags.target, "docs/billing.md:5");
        assert_eq!(flags.kind.as_deref(), Some("list"));
        assert_eq!(flags.scope.as_deref(), Some("section"));

        let tsv = parse_batch_line(2, "tf.staging\tinfra/main.tf:2\tattribute\tblock").unwrap();
        assert_eq!(tsv.kind.as_deref(), Some("attribute"));
        assert_eq!(tsv.scope.as_deref(), Some("block"));
    }

    #[test]
    fn skips_blank_and_comment_batch_lines() {
        let (entries, errors) =
            parse_batch_entries("\n# comment\nuser.status docs/billing.md:5 --kind list\n\n");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].line_no, 3);
    }

    #[test]
    fn expands_match_index_in_tags() {
        assert_eq!(expand_match_tag("item.{n}", 2).unwrap(), "item.2");
        assert_eq!(expand_match_tag("shared", 3).unwrap(), "shared");
    }

    #[test]
    fn match_byte_span_finds_substring_on_line() {
        let source = "alpha\n  timeout = \"3600s\"\n";
        assert_eq!(
            match_byte_span(source, 2, "timeout = \"3600s\""),
            Some((8, 25))
        );
    }
}
