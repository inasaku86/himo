use crate::fallback;
use crate::git::{self, repo_relative, repo_root};
use crate::grammar::language_for_path;
use crate::links::{self, LinkRecord};
use crate::parse::{
    enclosing_hits, find_kind_hash, format_range, kind_hash_matches, NodeHit, ParseSession,
    ParsedFile,
};
use anyhow::{anyhow, bail, Context, Result};
use std::io::{self, IsTerminal, Write};

pub fn run(tag: &str, target: &str, kind: Option<&str>, lines: Option<usize>) -> Result<()> {
    links::validate_tag(tag)?;
    if kind.is_some() && lines.is_some() {
        bail!("pass only one of --kind or --lines");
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

    let record = if let Some(n) = lines {
        link_lines(tag, &rel, &source, line, n)?
    } else {
        link_ast_or_fallback(tag, &rel, &source, line, kind)?
    };

    let path = crate::links_path(&repo);
    let mut records = links::load_links(&path)?;
    if records.iter().any(|r| r == &record) {
        println!("already linked: {}", record.line());
        return Ok(());
    }
    let linked = record.line();
    records.push(record);
    links::write_links(&path, &records)?;
    println!("linked {linked}");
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
    })
}

fn link_ast_or_fallback(
    tag: &str,
    file: &str,
    source: &str,
    line: usize,
    kind: Option<&str>,
) -> Result<LinkRecord> {
    let mut session = ParseSession::new()?;
    match session.parse_path(file, source)? {
        Some(parsed) => link_ast(tag, file, &parsed, line, kind),
        None => {
            if kind.is_some() {
                bail!(
                    "no Tree-sitter grammar available for {file}; use --lines <N> or omit --kind to fall back"
                );
            }
            let n = pick_lines_fallback(file, line)?;
            link_lines(tag, file, source, line, n)
        }
    }
}

fn link_ast(
    tag: &str,
    file: &str,
    parsed: &ParsedFile,
    line: usize,
    kind: Option<&str>,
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
    } else if io::stdin().is_terminal() {
        pick_interactive(file, line, parsed, &hits)?
    } else {
        bail!(
            "stdin is not a TTY; pass --kind <node_kind> or --lines <N>. candidates:\n{}",
            format_candidates(parsed, &hits)?
        );
    };

    let matches = find_kind_hash(parsed, &chosen.kind, &chosen.hash)?;
    if matches.len() != 1 {
        bail!(
            "({}, {}) is not unique in {file} ({} matches)",
            chosen.kind,
            chosen.hash,
            matches.len()
        );
    }
    Ok(LinkRecord {
        tag: tag.to_string(),
        file: file.to_string(),
        node_kind: chosen.kind,
        hash: chosen.hash,
    })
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
        let uniqueness = if matches == 1 {
            "[unique]".to_string()
        } else {
            format!("[{matches} matches]")
        };
        rows.push((
            matches != 1,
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
        let uniqueness = if matches == 1 {
            "[unique]".to_string()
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
