use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct LinkRecord {
    pub tag: String,
    pub file: String,
    pub node_kind: String,
    pub hash: String,
}

impl LinkRecord {
    pub fn line(&self) -> String {
        format!(
            "{}  {}  {}  {}",
            self.tag, self.file, self.node_kind, self.hash
        )
    }

    pub fn is_lines_fallback(&self) -> Option<usize> {
        parse_lines_kind(&self.node_kind)
    }
}

fn parse_lines_kind(kind: &str) -> Option<usize> {
    kind.strip_prefix("lines:")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| *n > 0)
}

pub fn validate_tag(tag: &str) -> Result<()> {
    if tag.is_empty() {
        bail!("tag must not be empty");
    }
    if tag.chars().any(char::is_whitespace) {
        bail!("tag must not contain whitespace");
    }
    if tag.chars().any(char::is_control) {
        bail!("tag must not contain control characters");
    }
    if tag.starts_with('#') {
        bail!("tag must not start with '#'");
    }
    Ok(())
}

pub fn parse_links(text: &str) -> Result<Vec<LinkRecord>> {
    let mut records = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() != 4 {
            bail!(
                "links:{}: expected 4 columns `<tag>  <file>  <node_kind|lines:N>  <hash>`, got {}",
                idx + 1,
                cols.len()
            );
        }
        let hash = cols[3];
        if hash.len() != 8 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("links:{}: hash must be 8 hex chars, got `{hash}`", idx + 1);
        }
        records.push(LinkRecord {
            tag: cols[0].to_string(),
            file: cols[1].replace('\\', "/"),
            node_kind: cols[2].to_string(),
            hash: hash.to_ascii_lowercase(),
        });
    }
    records.sort();
    Ok(records)
}

pub fn load_links(path: &Path) -> Result<Vec<LinkRecord>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    parse_links(&text)
}

pub fn write_links(path: &Path, records: &[LinkRecord]) -> Result<()> {
    let mut sorted = records.to_vec();
    sorted.sort();
    sorted.dedup();
    let mut out = String::new();
    for rec in &sorted {
        out.push_str(&rec.line());
        out.push('\n');
    }
    fs::write(path, out).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_sorts_records() {
        let text = "\
user.status    src/domain/user.ts  enum_declaration  7f8e9a01
billing.retry  docs/billing.md     list_item         9a0b1c2d
user.status    docs/billing.md     list_item         e5f60718
";
        let recs = parse_links(text).unwrap();
        assert_eq!(recs[0].tag, "billing.retry");
        assert_eq!(recs[1].file, "docs/billing.md");
        assert_eq!(recs[2].file, "src/domain/user.ts");
    }

    #[test]
    fn rejects_bad_hash() {
        let err = parse_links("t f list_item xyz\n").unwrap_err();
        assert!(err.to_string().contains("8 hex"));
    }

    #[test]
    fn rejects_invalid_tags() {
        assert!(validate_tag("user.status").is_ok());
        assert!(validate_tag("").unwrap_err().to_string().contains("empty"));
        assert!(validate_tag("bad tag")
            .unwrap_err()
            .to_string()
            .contains("whitespace"));
        assert!(validate_tag("bad\ttag")
            .unwrap_err()
            .to_string()
            .contains("whitespace"));
        assert!(validate_tag("bad\ntag")
            .unwrap_err()
            .to_string()
            .contains("whitespace"));
        assert!(validate_tag("bad\u{0007}tag")
            .unwrap_err()
            .to_string()
            .contains("control"));
        assert!(validate_tag("#comment")
            .unwrap_err()
            .to_string()
            .contains('#'));
    }
}
