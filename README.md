# himo

[![CI](https://github.com/inasaku86/himo/actions/workflows/ci.yml/badge.svg)](https://github.com/inasaku86/himo/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/inasaku86/himo)](https://github.com/inasaku86/himo/releases/latest)
[![License: MIT](https://img.shields.io/github/license/inasaku86/himo)](LICENSE)

English | [日本語](README.ja.md)

`himo` is a local CLI that keeps spec and source locations in sync without putting tags or comments in Markdown or code.

You group related locations under a tag in a single sorted `links` file. `himo show` inspects the current linked locations for a tag, a file, or a line. `himo link --batch` and `himo link --match` write many anchors in one atomic pass. `himo unlinked` lists AST nodes in a file that no current unmodified anchor covers. After an edit, `himo check` prints a deterministic candidate list of every related location for tags whose anchors changed or became ambiguous. `himo sync` refreshes hashes and skips nodes already matched as `unchanged`. When several replacement candidates remain, `himo relink <tag> <file>:<line>` replaces the drifted record in one command. Identical leaf nodes in different enclosing blocks can be anchored with an optional scope column. `himo upgrade` replaces the running binary with the latest GitHub Release.

## Install

Prebuilt binaries for `v0.4.1` are published on [GitHub Releases](https://github.com/inasaku86/himo/releases). Install with:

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

The installer scripts place `himo` in `$CARGO_HOME/bin` (typically `~/.cargo/bin`). After that, `himo upgrade` downloads the latest release for the current OS/arch, verifies the `.sha256` asset when present, and replaces the running binary. `himo upgrade --check` only reports whether a newer release exists.

## Quickstart

Start from a Git repository whose specs and source are already committed. This example tracks related locations under the `user.status` tag in Markdown and TypeScript.

`docs/billing.md`:

```markdown
# Billing

## Status
- active
- inactive

## Retry
- retry once
- retry twice
```

`src/domain/user.ts`:

```typescript
export enum Status {
  Active = "active",
  Inactive = "inactive",
}
```

1. Link each location. Pass `--kind` so the command stays non-interactive:

```bash
himo link user.status docs/billing.md:5 --kind list
himo link user.status src/domain/user.ts:1 --kind enum_declaration
```

```text
linked user.status  docs/billing.md  list  41c2385d
linked user.status  src/domain/user.ts  enum_declaration  8eb41c08
```

`links` is rewritten in lexicographic order:

```text
user.status  docs/billing.md  list  41c2385d
user.status  src/domain/user.ts  enum_declaration  8eb41c08
```

Commit `links` with the rest of the tree.

2. Edit a tracked file. Here `docs/billing.md` gains `- pending` under Status.

3. Run `himo check`. Every location for a tag with a changed or duplicated anchor is listed with factual status (`changed` / `ambiguous` / `unchanged`). The command exits `1` when drift or a duplicate match is detected and `0` when the tree is clean:

```bash
himo check
```

```text
[user.status]
  docs/billing.md:4-7     changed
  src/domain/user.ts:1-4  unchanged
```

Pass `-v` / `--diff` to print compact before/after snippets under each `changed` anchor. When the changed file is not in `HEAD`, `-v` also lists unclaimed candidate nodes of the same `node_kind`:

```bash
himo check -v
```

```text
[user.status]
  docs/billing.md:4-7     changed
    before:
      - active
      - inactive
    after:
      - active
      - inactive
      - pending
  src/domain/user.ts:1-4  unchanged
```

A clean tree prints nothing and exits `0`. Pass `-v` / `--diff` on a clean tree to print `checked <N> anchor(s) across <M> tag(s): all unchanged`.

4. After the related locations are reviewed (and updated if needed), refresh hashes:

```bash
himo sync
```

```text
synced 1 link(s)
```

```text
user.status  docs/billing.md  list  e3ef4a8a
user.status  src/domain/user.ts  enum_declaration  8eb41c08
```

`himo check` is silent again until the next tracked change, and exits `0`.

If `himo sync` cannot uniquely remap a changed anchor, it leaves `links` unchanged, prints numbered candidate line ranges with one-line previews, and suggests `himo relink <tag> <file>:<line>`.

## `links` format

One record per line, four columns plus an optional fifth scope column, lexicographically sorted:

```text
<tag>  <file>  <node_kind|lines:N>  <hash>  [<scope_kind>:<scope_hash>]
```

Example:

```text
billing.retry  docs/billing.md     list_item  9a0b1c2d
user.status    docs/billing.md     list       a1b2c3d4
user.status    src/domain/user.ts  enum_declaration  7f8e9a01
tf.timeout     infra/main.tf       attribute  d5f1230f  block:aa11bb22
```

- `tag` — logical group ID for related locations
- `file` — repo-relative path
- `node_kind` — raw Tree-sitter `node.type` (language-agnostic), or `lines:N` when no grammar is available
- `hash` — first 8 lowercase hex chars of SHA-256 over the node's normalized text (CRLF → LF, trailing spaces trimmed per line). Markdown table nodes (`pipe_table`, `pipe_table_header`, `pipe_table_delimiter_row`, `pipe_table_row`, `pipe_table_cell`, and related delimiter/alignment nodes) also ignore column-alignment padding and delimiter dash counts, while keeping alignment colons such as `:---`, `---:`, and `:---:`.
- `scope_kind:scope_hash` — optional. Present when `(node_kind, hash)` is not unique in the file. `scope_hash` is the first 8 hex chars of SHA-256 over the parent node's structural header (the declaration or label before the body, such as `module "backend"` or `interface ScheduledGame`), not the whole block body. Resolution first finds the unique `(scope_kind, scope_hash)` node, then searches for `(node_kind, hash)` strictly inside that node's byte range. Existing 4-column records keep the previous whole-file lookup.

Without a 5th column, lookup is unchanged: 0 matches → `changed`, 1 → `unchanged`, more than 1 → `ambiguous`. With a scope, 0 matching scope nodes → `changed`, more than 1 matching scope node → `ambiguous`, and a single scope node then applies the same 0/1/many rule to leaves inside that scope.

## Commands

```bash
himo link <tag> <file>:<line> [--kind <node_kind>] [--lines <N>] [--scope <scope_kind>]
himo link --batch <path>
himo link <tag> <file> --match <substring> [--kind <node_kind>] [--scope <scope_kind>] [--lines <N>]
himo unlinked <file> [--kind <node_kind>]
himo show [target]
himo check [--base <ref>] [--all] [-v | --diff]
himo sync [tag...]
himo upgrade [--check]
himo relink <tag> <file>:<line> [--kind <node_kind>] [--lines <N>] [--scope <scope_kind>]
himo unlink <tag> [target] [--kind <node_kind>]
```

- **`himo link`** parses `<file>`, lists enclosing AST nodes at `<line>`, and writes a unique `(node_kind, hash)` anchor. Pass `--kind` or `--lines` to stay non-interactive. Without a TTY, the candidate list is deduplicated by `(node_kind, line span)` and each entry is marked `[unique]`, `[unique via scope <ancestor_kind>]`, or `[N matches]`. When a node's immediate parent has the same `node_kind` (left/right-recursive chains such as a TypeScript `union_type` or a chained `binary_expression`), `himo` binds the outermost node of that contiguous chain so the full expression is hashed. Container-nested nodes of the same kind (PHP nested arrays, JSON/YAML/TOML pairs, Markdown nested `list_item`) stay distinct, and `himo link` binds the innermost node covering the target line. When `(node_kind, hash)` is not unique in the file, `himo link` walks enclosing ancestors from innermost to outermost, skips anonymous body wrappers such as `body` or `interface_body`, and writes the 5th column for the nearest named ancestor that is unique in the file and makes the leaf unique inside it. Pass `--scope <scope_kind>` to require that enclosing kind. If no unique enclosing ancestor exists, the command fails with a non-unique error. Tags must be non-empty, must not contain whitespace or control characters, and must not start with `#`.
- **`himo link --batch <path>`** reads non-empty, non-`#` lines from `<path>`, or from stdin when `<path>` is `-`. Each line is `<tag> <file>:<line>` plus optional `--kind`, `--scope`, and `--lines`, or a tab-separated `<tag>\t<file>:<line>[\t<kind>[\t<scope>]]`. Every entry is resolved with the same uniqueness and auto-scope rules as a single `himo link`. All lines are validated before `links` is written; any failure prints every error with its input line number and leaves `links` unchanged. On success the new records are merged, sorted, and deduplicated, `links` is written once, and the command prints each linked record plus a summary.
- **`himo link <tag> <file> --match <substring>`** finds every line in `<file>` that contains the literal `<substring>`. Each matching line is resolved with `--kind` / `--lines` / `--scope`, or, when `--kind` is omitted, with the narrowest unique or auto-scopable node whose byte span covers the entire matched substring. Matching lines that map to the same node are linked once. If `<tag>` contains `{n}`, `{n}` becomes the 1-based match index (`1`, `2`, ...); otherwise every matched node is stored under `<tag>`. Matches are validated before `links` is written, then written once in sorted order with each linked record and a summary.
- **`himo unlinked`** parses `<file>` and lists AST nodes that no currently `unchanged` anchor in `links` covers. Pass `--kind <node_kind>` to inspect that kind. When `--kind` is omitted and `links` already has AST records for `<file>`, the command inspects the distinct `node_kind` values already used for that file, so a newly added Markdown `list_item` or `pipe_table_row`, or a newly added function beside linked siblings, shows up automatically. When `--kind` is omitted and `links` has no AST records for `<file>`, the command asks for `--kind` and lists the node kinds found in the file. Each uncovered node is printed as `<file>:<start>-<end>  <node_kind>  <preview>`. When every inspected node is already covered, the command prints nothing and exits `0`.
- **`himo show`** prints linked locations with resolved current line ranges and factual status (`changed` / `ambiguous` / `unchanged`). When an anchor is `changed` and the file exists in `HEAD`, the old span is mapped through `git diff -U0` hunks so the output still includes a line range. Untracked, deleted, or otherwise unmappable files fall back to `<file>  changed`. An `ambiguous` anchor lists every current match as `<file>:<r1>,<r2>,...`. With no target it prints every tag. `<target>` may be a tag name, `<file>:<line>`, or `<file>`. A tag name is matched first; otherwise a line selects tags whose current unmodified span, or any span of an ambiguous match, covers that line, and a file selects every tag that references it.
- **`himo check`** inspects every anchor recorded in `links` by default, so committed edits to linked files are reported even when the working tree matches `HEAD`. `--all` is accepted for compatibility and does the same full scan. Pass `--base <ref>` to limit the scan to files changed since that ref. Untracked linked files are included. `git diff` is run with `--no-renames`, so a staged `git mv old new` still lists the recorded `old` path. Linked files that no longer exist are scanned even when the rename or delete was already committed. A Git rename is reported as `<old_path>  changed (renamed to <new_path>)`. For every tag with a changed or ambiguous anchor it prints each related location with factual status: `changed`, `ambiguous`, or `unchanged`. Changed anchors include the mapped worktree line range when a baseline blob still contains the recorded hash: `HEAD` for uncommitted edits, or the most recent of the last 20 commits that still has that `(node_kind, hash)` after the edit was committed. Ambiguous anchors list every matched range. Pass `-v` / `--diff` to print compact indented before/after snippets under each changed anchor (baseline node text versus the mapped worktree node or lines), including after the change was committed. When a scoped anchor is `changed` because the parent header changed while the leaf text stayed the same, `-v` prints `scope changed` and the scope header before and after instead of identical leaf snippets. When a changed record's file is not in `HEAD`, `-v` also prints unclaimed worktree nodes of the same `node_kind` (nodes already matched as `unchanged` by other records in that file are omitted) as `candidates:` with `<file>:<start>-<end>` and a one-line preview, capped at 5. Ambiguous anchors stay a single status line. Snippets longer than 12 lines are truncated. Default `himo check` stays a flat one-line-per-anchor list. Plain `himo check` / `himo check --all` stay silent on a clean tree. `himo check -v` / `--diff` on a clean tree prints `checked <N> anchor(s) across <M> tag(s): all unchanged`. It exits `1` when any linked anchor changed or became ambiguous and `0` when the tree is clean.
- **`himo sync`** maps each changed `HEAD` node through `git diff -U0 HEAD -- <file>` hunks, recomputes the hash, and rewrites `links`. Pass one or more tags to refresh only those tags. For both committed and uncommitted files, nodes already matched as `unchanged` by any record in that file are treated as claimed. If the hunk remap cannot choose a unique replacement, or the file is not in `HEAD`, `himo sync` looks at remaining unclaimed nodes of the same `node_kind`. Exactly one unclaimed candidate whose hash is unique in the file is applied automatically — for example, editing one row of a Markdown table or list while the other linked rows stay `unchanged`. If several unclaimed candidates remain and both stdin and stdout are a TTY, `himo sync` prints a numbered list with line ranges and one-line previews (plus the old `HEAD` preview when available) and waits for a number, or `0` / Enter to skip. In a non-interactive shell, or after a skip, `links` stays unchanged and the manual-action message lists those numbered candidates and suggests `himo relink <tag> <file>:<line>`. A `lines:N` fallback on a file that is not in `HEAD` still needs a manual re-link. When Git reports that the recorded path was renamed (`git mv`, including a committed rename), `himo sync` rewrites `file` to the new path if the recorded `(node_kind, hash)` uniquely matches there, or remaps the node in the new file when that is unambiguous. A plain filesystem rename with no Git rename record, a delete, or a cross-file copy is left untouched and reported for manual re-linking. Ambiguous remaps, such as a sibling inserted beside an edited node, also require a manual re-link when more than one unclaimed candidate remains. If a previously unique `(node_kind, hash)` now matches two or more locations, `himo sync` leaves that record unchanged and asks you to re-link the tag on a wider unique node or with a scope. Scoped records refresh both the leaf hash and the scope hash when either node changed.
- **`himo upgrade`** queries `https://api.github.com/repos/inasaku86/himo/releases/latest` with `User-Agent: himo/<version>` and compares the release tag to the running version with SemVer. If the current version is already greater than or equal to the latest release, it prints `himo <current> is already up to date.` and exits `0`. `--check` prints `update available: <current> -> <latest>` without modifying the binary. Otherwise it downloads the `cargo-dist` archive for the current target (`himo-aarch64-apple-darwin.tar.gz`, `himo-x86_64-apple-darwin.tar.gz`, `himo-x86_64-unknown-linux-gnu.tar.gz`, `himo-aarch64-unknown-linux-gnu.tar.gz`, or `himo-x86_64-pc-windows-msvc.zip`), verifies the matching `.sha256` asset when present, extracts the `himo` binary next to the running executable, and replaces it. Success prints `upgraded himo <current> -> <latest>`.
- **`himo relink`** replaces an existing `(tag, file)` record with the anchor at `<file>:<line>` in one command. If no record matches, it errors and suggests `himo link`. When `--kind` / `--lines` is omitted, a single existing record for that tag and file (or a single `changed` / `ambiguous` record) donates its `node_kind` or `lines:N`. If that kind is present at the target line and unique in the file, the old record is replaced and `himo` prints `relinked <tag>  <file>  <node_kind>  <new_hash>`, plus the scope column when one is written. If the inherited kind is missing or not unique and cannot be scoped, the error lists the candidate kinds at that line, as `himo link` does. Multiple eligible records without `--kind` ask for `--kind <node_kind>`. Passing `--kind`, `--lines`, or `--scope` replaces the matching record, or the single existing record for that tag and file, after the same uniqueness and scope checks.
- **`himo unlink`** removes links. `himo unlink <tag>` drops every link with that tag. `himo unlink <tag> <file>` drops that tag in one file, even if the anchor drifted, became ambiguous, or the file was deleted. `himo unlink <tag> <file>:<line>` drops links whose current unmodified span, or any span of an ambiguous match, covers that line. If more than one `(tag, file)` record covers that line, `unlink` refuses to delete them all and lists each match's `node_kind` and current line range; re-run with `--kind <node_kind>`, or pass `<file>` without `:line` to remove every anchor in that file. `--kind` also filters the tag-only and file-only forms.

Inspect locations before editing:

```bash
himo show user.status
himo show docs/billing.md:5
```

```text
[user.status]
  docs/billing.md:4-6     unchanged
  src/domain/user.ts:1-4  unchanged
```

### `--kind` / `node_kind`

`--kind` is the raw AST node type name defined by each language's Tree-sitter grammar. It is not a fixed `himo`-specific list. Examples: `enum_declaration` in TypeScript, `block` in Terraform, `list_item` in Markdown. When a language is unsupported, or you are offline without a cached grammar, `himo` falls back to `lines:<N>` sliding-window matching.

Find `--kind` for any line:

- **Interactive (TTY):** run `himo link <tag> <file>:<line>` without `--kind` and pick a granularity from the interactive prompt.
- **Non-interactive (scripts / AI agents):** run `himo link <tag> <file>:<line>` without `--kind`. `himo` prints a deduplicated candidate list. Unique `(node_kind, hash)` anchors are listed first and marked `[unique]`; colliding kinds that can be disambiguated by an enclosing ancestor are marked `[unique via scope <ancestor_kind>]`; remaining collisions are marked `[N matches]`. Rerun with a `[unique]` or auto-scopable `--kind`. Pass `--scope <scope_kind>` to pin a specific enclosing ancestor.

```bash
himo link user.status src/domain/user.ts:1
# candidates:
#   identifier:1  [unique]
#   enum_body:1-4  [unique]
#   enum_declaration:1-4  [unique]
#   export_statement:1-4  [unique]
#   program:1-4  [unique]
himo link user.status src/domain/user.ts:1 --kind enum_declaration
```

`himo relink` accepts the same `--kind` / `--lines` / `--scope` flags. Omit them to inherit the existing record's `node_kind` or `lines:N` when that choice is unambiguous. If the inherited kind is missing at `<file>:<line>` or is not unique and cannot be scoped, the error lists the candidate kinds at that line, as `himo link` does.

Bulk-link several locations, then look for siblings that are still unlinked:

```bash
himo link --batch links.batch
himo link spec.item.{n} docs/billing.md --match "- " --kind list_item
himo unlinked docs/billing.md
```

### `--scope` for duplicate identical leaves

When the same leaf text appears in two enclosing blocks, `(node_kind, hash)` is not unique. `himo link` then records the nearest unique named ancestor, skipping body-only wrappers such as Terraform `body` or TypeScript `interface_body`:

```bash
himo link tf.timeout infra/main.tf:232 --kind attribute
# linked tf.timeout  infra/main.tf  attribute  d5f1230f  block:aa11bb22
```

The 5th-column hash is computed from that ancestor's structural header (`module "backend"`, `interface ScheduledGame`, YAML `backend:`), so adding an unrelated attribute, field, or comment inside the same block leaves scoped anchors `unchanged`. Renaming the header itself marks the scoped leaf `changed`; `himo check -v` then reports `scope changed`.

`--scope block` requires that enclosing `block` to exist, to be unique in the file, and to contain exactly one matching leaf. An unknown, missing, or ambiguous `--scope` fails without writing `links`.

## Grammars

Tree-sitter WASM grammars are loaded lazily from:

1. `$HIMO_GRAMMAR_DIR` if set
2. `~/.cache/himo/grammars`

If a grammar is missing, `himo` downloads a pinned `.wasm` into the cache (unless `HIMO_OFFLINE=1`). Unsupported extensions, or files whose grammar cannot be loaded, fall back to `lines:N` with sliding-window hash matching.

Auto-downloaded grammars: Markdown, TypeScript/TSX/JS, Go, Rust, Python, SQL, YAML, JSON, TOML, Terraform (`.tf` / `.tfvars` / `.hcl`), Ruby, Java, Kotlin, Swift, C, C++, C#, PHP, Bash, HTML, CSS, Lua, Scala, and Elixir.

## Onboarding skill

Drop [`skills/himo-onboarding/SKILL.md`](skills/himo-onboarding/SKILL.md) into an existing repository. The skill scans specs and code, proposes initial tags for related locations, and bootstraps `links` with `himo link`, `himo link --batch`, or `himo link --match`. After new sibling nodes appear, `himo unlinked <file>` lists the uncovered nodes.
