use crate::fallback;
use crate::git::repo_relative;
use anyhow::{anyhow, bail, Context, Result};
use std::path::Path;

/// Parse a required `<file>:<line>` target.
pub fn parse_target(target: &str) -> Result<(String, usize)> {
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

/// Parse an optional `<file>:<line>` target. Returns `None` when `target` is a
/// bare file path or otherwise not a line specifier.
pub fn parse_file_line(target: &str) -> Option<(String, usize)> {
    let (file, line) = target.rsplit_once(':')?;
    if file.is_empty() {
        return None;
    }
    let line = line.parse().ok()?;
    Some((file.to_string(), line))
}

/// Resolve `file` to a repo-relative path, falling back to slash-normalized input.
pub fn normalize_path(repo: &Path, file: &str) -> String {
    repo_relative(repo, file).unwrap_or_else(|_| file.replace('\\', "/"))
}

pub fn validate_link_flags(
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

pub fn ensure_line_in_source(rel: &str, source: &str, line: usize) -> Result<()> {
    let line_count = fallback::normalized_lines(source).len().max(1);
    if line == 0 || line > line_count {
        bail!("{rel}:{line} is outside the file (1-{line_count})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_target_requires_file_and_line() {
        assert_eq!(
            parse_target("docs/billing.md:5").unwrap(),
            ("docs/billing.md".into(), 5)
        );
        assert!(parse_target("docs/billing.md").is_err());
        assert!(parse_target(":5").is_err());
        assert!(parse_target("docs/billing.md:x").is_err());
    }

    #[test]
    fn parse_file_line_accepts_optional_targets() {
        assert_eq!(
            parse_file_line("docs/billing.md:5"),
            Some(("docs/billing.md".into(), 5))
        );
        assert_eq!(parse_file_line("docs/billing.md"), None);
        assert_eq!(parse_file_line(":5"), None);
        assert_eq!(parse_file_line("docs/billing.md:x"), None);
    }
}
