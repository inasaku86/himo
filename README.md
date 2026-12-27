# himo

`himo` is a local CLI that keeps spec and source locations in sync **without putting tags or comments in Markdown or code**.

You record shared contracts in a single sorted `links` file. After an edit, `himo check` prints a deterministic checklist of every related location that still needs review.

## Install

Prebuilt binaries are published on [GitHub Releases](https://github.com/inasaku86/himo/releases). After the first `v*` tag is pushed, install with:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/inasaku86/himo/releases/latest/download/himo-installer.sh | sh
```

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/inasaku86/himo/releases/latest/download/himo-installer.ps1 | iex"
```

From source:

```bash
cargo install --git https://github.com/inasaku86/himo
```

The installer scripts place `himo` in `$CARGO_HOME/bin` (typically `~/.cargo/bin`).

## Release

Bump `version` in `Cargo.toml` if needed, merge to `main`, then push a matching tag:

```bash
git tag v0.1.0
git push origin v0.1.0
```

That tag triggers `.github/workflows/release.yml`, which builds the platform archives and publishes them, plus the shell and PowerShell installers, to the GitHub Release.

Homebrew is not enabled for the first release. Once `inasaku86/homebrew-tap` exists, add `"homebrew"` to `installers` in `dist-workspace.toml`, set `tap = "inasaku86/homebrew-tap"`, store a `HOMEBREW_TAP_TOKEN` secret with write access to that tap, and rerun `dist generate`.

## `links` format

One record per line, four columns, lexicographically sorted:

```text
<tag>  <file>  <node_kind|lines:N>  <hash>
```

Example:

```text
billing.retry  docs/billing.md     list_item  9a0b1c2d
user.status    docs/billing.md     list       a1b2c3d4
user.status    src/domain/user.ts  enum_declaration  7f8e9a01
```

- `tag` — logical contract / group id
- `file` — repo-relative path
- `node_kind` — raw Tree-sitter `node.type` (language-agnostic), or `lines:N` when no grammar is available
- `hash` — first 8 lowercase hex chars of SHA-256 over the node's normalized text (CRLF → LF, trailing spaces trimmed per line)

## Commands

```bash
himo link <tag> <file>:<line> [--kind <node_kind>] [--lines <N>]
himo check [--base <ref> | --all]
himo update
```

- **`himo link`** parses `<file>`, lists enclosing AST nodes at `<line>`, and writes a unique `(node_kind, hash)` anchor. On a TTY it prompts for granularity; scripts and agents should pass `--kind` or `--lines`.
- **`himo check`** looks at `git diff --name-only HEAD` (or `--base <ref>` / `--all`), marks each anchor `UNMODIFIED` or `CHANGED`, and for every tag with a change prints the peer locations to review.
- **`himo update`** maps each changed `HEAD` node through `git diff HEAD -- <file>` hunks, recomputes the hash, and rewrites `links`. Deleted or cross-file moves are left untouched and reported for manual re-linking.

## Grammars

Tree-sitter WASM grammars are loaded lazily from:

1. `$HIMO_GRAMMAR_DIR` if set
2. `~/.cache/himo/grammars`

If a grammar is missing, `himo` downloads a pinned `.wasm` into the cache (unless `HIMO_OFFLINE=1`). Unsupported extensions, or files whose grammar cannot be loaded, fall back to `lines:N` with sliding-window hash matching.

Supported mappings include Markdown, TypeScript/TSX/JS, Go, Rust, Python, SQL, YAML, JSON, TOML, and other common extensions.

## Onboarding skill

Drop [`skills/himo-onboarding/SKILL.md`](skills/himo-onboarding/SKILL.md) into an existing repository. The skill scans specs and code, proposes initial shared contract tags, and bootstraps `links` with `himo link`.

## Development

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
HIMO_GRAMMAR_DIR=tests/grammars HIMO_OFFLINE=1 cargo test
```
