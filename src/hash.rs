use sha2::{Digest, Sha256};

/// Convert CRLF/CR to LF.
pub fn unify_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Normalize source text: CRLF/CR -> LF, trailing spaces trimmed on every line.
pub fn normalize(text: &str) -> String {
    unify_newlines(text)
        .split('\n')
        .map(|line| line.trim_end_matches(' '))
        .collect::<Vec<_>>()
        .join("\n")
}

/// First 8 lowercase hex chars of SHA-256 over normalized text.
pub fn hash_text(text: &str) -> String {
    let mut hasher = Sha256::new();
    update_normalized(&mut hasher, text);
    hex8(hasher)
}

pub fn hash_normalized(normalized: &str) -> String {
    let digest = Sha256::digest(normalized.as_bytes());
    hex::encode(&digest[..4])
}

fn hex8(hasher: Sha256) -> String {
    let digest = hasher.finalize();
    hex::encode(&digest[..4])
}

/// Stream the same bytes `normalize` would produce directly into SHA-256.
fn update_normalized(hasher: &mut Sha256, text: &str) {
    let bytes = text.as_bytes();
    let mut line_start = 0;
    let mut i = 0;
    let mut first = true;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                emit_normalized_line(hasher, &bytes[line_start..i], first);
                first = false;
                i += 1;
                line_start = i;
            }
            b'\r' => {
                emit_normalized_line(hasher, &bytes[line_start..i], first);
                first = false;
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                } else {
                    i += 1;
                }
                line_start = i;
            }
            _ => i += 1,
        }
    }
    emit_normalized_line(hasher, &bytes[line_start..], first);
}

fn emit_normalized_line(hasher: &mut Sha256, line: &[u8], first: bool) {
    if !first {
        hasher.update(b"\n");
    }
    let mut end = line.len();
    while end > 0 && line[end - 1] == b' ' {
        end -= 1;
    }
    hasher.update(&line[..end]);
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

    #[test]
    fn streaming_hash_matches_normalized_digest() {
        let samples = [
            "",
            "\n",
            "hello",
            "hello  \nworld ",
            "a  \r\nb\t \r\n",
            "enum Status { Active }\n",
            "enum Status { Active }\r\n",
            "line\rwith\rcr",
            "  padded  \n\tkeep-tab \n",
            "no-trailing-newline  ",
        ];
        for sample in samples {
            assert_eq!(
                hash_text(sample),
                hash_normalized(&normalize(sample)),
                "mismatch for {sample:?}"
            );
        }
    }
}
