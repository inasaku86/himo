use anyhow::{Context, Result};
use std::io::{self, IsTerminal, Write};

pub fn stdin_is_tty() -> bool {
    io::stdin().is_terminal()
}

pub fn both_stdio_tty() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

pub fn read_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    Ok(buf.trim().to_string())
}

pub fn parse_usize_or_default(trimmed: &str, default: usize, invalid: &str) -> Result<usize> {
    if trimmed.is_empty() {
        Ok(default)
    } else {
        trimmed
            .parse::<usize>()
            .with_context(|| format!("{invalid} `{trimmed}`"))
    }
}
