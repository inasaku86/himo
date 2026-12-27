use sha2::{Digest, Sha256};

/// Normalize source text: CRLF/CR -> LF, trailing spaces trimmed on every line.
pub fn normalize(text: &str) -> String {
    let unified = text.replace("\r\n", "\n").replace('\r', "\n");
    unified
        .split('\n')
        .map(|line| line.trim_end_matches(' '))
        .collect::<Vec<_>>()
        .join("\n")
}

/// First 8 lowercase hex chars of SHA-256 over normalized text.
pub fn hash_text(text: &str) -> String {
    let normalized = normalize(text);
    let digest = Sha256::digest(normalized.as_bytes());
    hex::encode(digest)[..8].to_string()
}

pub fn hash_normalized(normalized: &str) -> String {
    let digest = Sha256::digest(normalized.as_bytes());
    hex::encode(digest)[..8].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_crlf_and_trailing_spaces() {
        assert_eq!(normalize("a  \r\nb\t \r\n"), "a\nb\t\n");
        assert_eq!(normalize("hello  \nworld "), "hello\nworld");
    }

    #[test]
    fn hash_is_eight_lowercase_hex_chars() {
        let h = hash_text("enum Status { Active }\n");
        assert_eq!(h.len(), 8);
        assert!(h
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(h, hash_text("enum Status { Active }\r\n"));
        assert_eq!(h, hash_text("enum Status { Active }  \n"));
    }
}
