use anyhow::{bail, Context, Result};
use std::cmp::Ordering;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scope {
    pub kind: String,
    pub hash: String,
}

impl Scope {
    pub fn column(&self) -> String {
        format!("{}:{}", self.kind, self.hash)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinkRecord {
    pub tag: String,
    pub file: String,
    pub node_kind: String,
    pub hash: String,
    pub scope: Option<Scope>,
}

impl LinkRecord {
    pub fn line(&self) -> String {
        match &self.scope {
            Some(scope) => format!(
                "{}  {}  {}  {}  {}",
                self.tag,
                self.file,
                self.node_kind,
                self.hash,
                scope.column()
            ),
            None => format!(
                "{}  {}  {}  {}",
                self.tag, self.file, self.node_kind, self.hash
            ),
        }
    }

    pub fn is_lines_fallback(&self) -> Option<usize> {
        parse_lines_kind(&self.node_kind)
    }
}

impl Ord for LinkRecord {
    fn cmp(&self, other: &Self) -> Ordering {
        self.line().cmp(&other.line())
    }
}

impl PartialOrd for LinkRecord {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_lines_kind(kind: &str) -> Option<usize> {
    kind.strip_prefix("lines:")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| *n > 0)
}

fn parse_hash(hash: &str, line_no: usize, label: &str) -> Result<String> {
    if hash.len() != 8 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("links:{line_no}: {label} must be 8 hex chars, got `{hash}`");
    }
    Ok(hash.to_ascii_lowercase())
}

fn parse_scope(raw: &str, line_no: usize) -> Result<Scope> {
    let Some((kind, hash)) = raw.rsplit_once(':') else {
        bail!("links:{line_no}: scope must be `<scope_kind>:<scope_hash>`, got `{raw}`");
    };
    if kind.is_empty() {
        bail!("links:{line_no}: scope kind must not be empty");
    }
    Ok(Scope {
        kind: kind.to_string(),
        hash: parse_hash(hash, line_no, "scope hash")?,
    })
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
        if cols.len() != 4 && cols.len() != 5 {
            bail!(
                "links:{}: expected 4 or 5 columns `<tag>  <file>  <node_kind|lines:N>  <hash>  [<scope_kind>:<scope_hash>]`, got {}",
                idx + 1,
                cols.len()
            );
        }
        let hash = parse_hash(cols[3], idx + 1, "hash")?;
        let scope = if cols.len() == 5 {
            Some(parse_scope(cols[4], idx + 1)?)
        } else {
            None
        };
        if scope.is_some() && parse_lines_kind(cols[2]).is_some() {
            bail!(
                "links:{}: `lines:N` records cannot carry a scope column",
                idx + 1
            );
        }
        records.push(LinkRecord {
            tag: cols[0].to_string(),
            file: cols[1].replace('\\', "/"),
            node_kind: cols[2].to_string(),
            hash,
            scope,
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
        assert!(recs.iter().all(|rec| rec.scope.is_none()));
    }

    #[test]
    fn parses_optional_scope_column_and_keeps_four_column_records() {
        let text = "\
user.status  docs/billing.md  list  41c2385d
dup.timeout  infra/main.tf    attribute  d5f1230f  block:aa11bb22
";
        let recs = parse_links(text).unwrap();
        assert_eq!(recs.len(), 2);
        let unscoped = recs
            .iter()
            .find(|rec| rec.file == "docs/billing.md")
            .expect("four-column record");
        assert!(unscoped.scope.is_none());
        assert_eq!(
            unscoped.line(),
            "user.status  docs/billing.md  list  41c2385d"
        );
        let scoped = recs
            .iter()
            .find(|rec| rec.file == "infra/main.tf")
            .expect("scoped record");
        assert_eq!(
            scoped.scope.as_ref().map(Scope::column).as_deref(),
            Some("block:aa11bb22")
        );
        assert_eq!(
            scoped.line(),
            "dup.timeout  infra/main.tf  attribute  d5f1230f  block:aa11bb22"
        );
    }

    #[test]
    fn rejects_bad_hash() {
        let err = parse_links("t f list_item xyz\n").unwrap_err();
        assert!(err.to_string().contains("8 hex"));
    }

    #[test]
    fn rejects_bad_scope_column() {
        let err = parse_links("t f attribute d5f1230f block\n").unwrap_err();
        assert!(err.to_string().contains("scope"));
        let err = parse_links("t f attribute d5f1230f block:xyz\n").unwrap_err();
        assert!(err.to_string().contains("8 hex"));
        let err = parse_links("t f lines:1 d5f1230f block:aa11bb22\n").unwrap_err();
        assert!(err.to_string().contains("lines:N"));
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
