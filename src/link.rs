use crate::fallback;
use crate::git::{self, repo_relative, repo_root};
use crate::grammar::language_for_path;
use crate::links::{self, LinkRecord, Scope};
use crate::parse::{
    enclosing_ancestors, enclosing_hits, find_kind_hash, find_kind_hash_inside, format_range,
    kind_hash_matches, NodeHit, ParseSession, ParsedFile,
};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashMap;
use std::io::{self, IsTerminal, Read, Write};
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
        errors.sort_by_key(|msg| {
            msg.strip_prefix("line ")
                .and_then(|rest| rest.split(':').next())
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or(usize::MAX)
        });
        bail!(
            "batch link failed; `links` was not modified:\n{}",
            errors.join("\n")
        );
    }
    write_records(&repo, records, true)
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
        match resolver.resolve_match_line(&rel, &source, line, kind, lines, scope) {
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

fn validate_link_flags(
    kind: Option<&str>,
    lines: Option<usize>,
    scope: Option<&str>,
) -> Result<()> {
    if kind.is_some() && lines.is_some() {
        bail!("pass only one of --kind or --lines");
    }
    if scope.is_some() && lines.is_some() {
        bail!("--scope cannot be combined with --lines");
    }
    Ok(())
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
        let line_count = fallback::normalized_lines(&cached.source).len().max(1);
        if line == 0 || line > line_count {
            bail!("{rel}:{line} is outside the file (1-{line_count})");
        }
        resolve_cached(tag, &rel, cached, line, kind, lines, scope, interactive)
    }

    fn resolve_match_line(
        &mut self,
        rel: &str,
        source: &str,
        line: usize,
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
        let Some(parsed) = cached.parsed.as_ref() else {
            if kind.is_some() {
                bail!(
                    "no Tree-sitter grammar available for {rel}; use --lines <N> or omit --kind to fall back"
                );
            }
            if scope.is_some() {
                bail!("--scope requires a Tree-sitter AST node; {rel} has no grammar");
            }
            bail!("{rel}: grammar unavailable; pass --lines <N> to link a sliding window");
        };
        let hits = enclosing_hits(parsed, line)?;
        if hits.is_empty() {
            bail!("no AST nodes enclose {rel}:{line}");
        }
        let chosen = if let Some(kind) = kind {
            hits.iter()
                .find(|hit| hit.kind == kind)
                .cloned()
                .ok_or_else(|| {
                    anyhow!(
                        "no enclosing `{kind}` node at {rel}:{line}; candidates:\n{}",
                        format_candidates(parsed, &hits).unwrap_or_else(|_| join_kinds(&hits))
                    )
                })?
        } else {
            pick_narrowest_scopable(parsed, &hits)?.ok_or_else(|| {
                anyhow!(
                    "no unique or auto-scopable node covers {rel}:{line}; candidates:\n{}",
                    format_candidates(parsed, &hits).unwrap_or_else(|_| join_kinds(&hits))
                )
            })?
        };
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

fn pick_narrowest_scopable(parsed: &ParsedFile, hits: &[NodeHit]) -> Result<Option<NodeHit>> {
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

pub(crate) fn parse_target(target: &str) -> Result<(String, usize)> {
    let (file, line) = target
        .rsplit_once(':')
        .ok_or_else(|| anyhow!("target must be <file>:<line>, got `{target}`"))?;
    let line: usize = line
        .parse()
        .with_context(|| format!("invalid line number in `{target}`"))?;
    if file.is_empty() {
        bail!("target must be <file>:<line>, got `{target}`");
    }
    Ok((file.to_string(), line))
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
        hits.iter()
            .find(|h| h.kind == kind)
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "no enclosing `{kind}` node at {file}:{line}; candidates:\n{}",
                    format_candidates(parsed, &hits).unwrap_or_else(|_| join_kinds(&hits))
                )
            })?
    } else if interactive && io::stdin().is_terminal() {
        pick_interactive(file, line, parsed, &hits)?
    } else {
        bail!(
            "stdin is not a TTY; pass --kind <node_kind> or --lines <N>. candidates:\n{}",
            format_candidates(parsed, &hits)?
        );
    };

    record_for_hit(tag, file, parsed, &chosen, scope)
}

pub(crate) fn record_for_hit(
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

pub(crate) fn resolve_scope(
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
    let scope_matches = find_kind_hash(parsed, &ancestor.kind, &ancestor.hash)?;
    if scope_matches.len() != 1 {
        if required {
            bail!(
                "scope ({}, {}) is not unique in {file} ({} matches)",
                ancestor.kind,
                ancestor.hash,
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
                ancestor.hash,
                inside.len()
            );
        }
        return Ok(None);
    }
    Ok(Some(Scope {
        kind: ancestor.kind.clone(),
        hash: ancestor.hash.clone(),
    }))
}

pub(crate) fn auto_scope_kind(parsed: &ParsedFile, hit: &NodeHit) -> Result<Option<String>> {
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

pub(crate) fn join_kinds(hits: &[NodeHit]) -> String {
    hits.iter()
        .map(|h| h.kind.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn join_kind_ranges(hits: &[NodeHit]) -> String {
    hits.iter()
        .map(|h| format!("{}:{}", h.kind, format_range(h.start_line, h.end_line)))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn format_candidates(parsed: &ParsedFile, hits: &[NodeHit]) -> Result<String> {
    let mut rows = Vec::new();
    for hit in hits {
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
        rows.push((
            matches != 1 && scoped.is_none(),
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

fn read_tty_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    Ok(buf.trim().to_string())
}

fn parse_usize_or_default(trimmed: &str, default: usize, invalid: &str) -> Result<usize> {
    if trimmed.is_empty() {
        Ok(default)
    } else {
        trimmed
            .parse::<usize>()
            .with_context(|| format!("{invalid} `{trimmed}`"))
    }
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
    let trimmed = read_tty_line("Select [1]: ")?;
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
    if io::stdin().is_terminal() {
        println!("{file}: {reason}; falling back to lines:N");
        let trimmed = read_tty_line(&format!("Window size N starting at line {line} [1]: "))?;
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
}
