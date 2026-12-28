---
name: himo-onboarding
description: Scan an existing repository's specs and source, propose shared contract tags, and bootstrap a `links` file with `himo link`.
---

# himo onboarding

Use this skill when a repository should adopt `himo` for the first time. The goal is a small, accurate initial `links` file — not a tag on every paragraph.

## Preconditions

- `himo` is on `PATH` (`himo --help` works). If it is not, install with `curl --proto '=https' --tlsv1.2 -LsSf https://github.com/inasaku86/himo/releases/latest/download/himo-installer.sh | sh`.
- The working tree is a Git repository.
- `himo` auto-downloads Tree-sitter WASM grammars lazily into `~/.cache/himo/grammars` on first use for the 26 supported languages (including Terraform `.tf`/`.tfvars`/`.hcl`, Markdown, TS/JS, Go, Rust, Python, SQL, YAML, JSON, TOML, and others). No manual grammar setup is needed when online. `HIMO_GRAMMAR_DIR` is an optional override (e.g. offline/vendored grammars). If a language is unsupported, or you are offline without a cached grammar, use `himo link --lines <N>`.

## Steps

1. **Inventory contracts**
   - Read Markdown specs (`docs/`, `*.md`) and the source they describe.
   - Look for values that must stay aligned across files: enums, status lists, retry counts, API field names, screen copy, SQL CHECK constraints, config keys.
   - Ignore prose that has no code or spec counterpart.

2. **Propose tags**
   - Use dotted ids: `user.status`, `billing.retry`, `order.state`.
   - Tags must be non-empty, must not contain whitespace or control characters, and must not start with `#`.
   - One tag per shared contract, reused at every location that must be reviewed together.
   - Prefer the coarsest node that still matches the contract (`list` / `enum_declaration` / `table`) unless sibling items need different tags (`list_item`).

3. **Bootstrap `links`**
   - For each proposed location, pick a 1-based line inside the node.
   - Non-interactive (required for agents):

     ```bash
     himo link user.status docs/billing.md:14 --kind list
     himo link user.status src/domain/user.ts:4 --kind enum_declaration
     ```

   - If you do not know the exact Tree-sitter `--kind` at `<file>:<line>` (for example `block` in Terraform `.tf`), run `himo link <tag> <file>:<line>` without `--kind`. In a non-interactive shell this fails and prints the candidate `node_kind`s at that line (`candidates: block:1-3, ...`); rerun with `--kind`.
   - If the extension is unsupported or the grammar is unavailable:

     ```bash
     himo link legacy.flag notes/contract.txt:12 --lines 3
     ```

   - `himo link` fails when `(node_kind, hash)` is not unique in the file. Narrow the node (`list_item` instead of `list`) or pick a more distinctive span.

4. **Verify**
   - Confirm `links` is sorted 4-column text and contains every proposed tag at least twice when the contract is shared.
   - Run `himo check --all`. A clean tree should print nothing and exit `0`. Drift or a duplicated anchor exits `1`. Changed anchors include a mapped `<file>:<start>-<end>` range when the file exists in `HEAD`. Ambiguous anchors print every matched range as `<file>:<r1>,<r2>,...` with status `ambiguous`. Use `himo check -v` or `himo check --diff` to inspect before/after snippets for each changed anchor.
   - After reviewing related locations, run `himo update` or `himo update <tag>` to refresh hashes. If a remap is ambiguous, re-link manually. If a previously unique `(node_kind, hash)` now matches two or more locations, `himo update` leaves `links` unchanged and asks you to re-link that tag on a wider unique node. For a new or untracked file that is not yet in `HEAD`, `himo update` can refresh an AST anchor only when that file contains exactly one node of the recorded `node_kind`; otherwise re-link manually. `lines:N` anchors on files not in `HEAD` always need a manual re-link.
   - `himo show <file>:<line>` matches a tag when the current unmodified span, or any span of an `ambiguous` match, covers that line.
   - Markdown tables ignore column-alignment padding and delimiter dash counts when hashing, but cell text, row/column edits, and alignment colons (`:---`, `---:`, `:---:`) still change the hash.
   - Remove a mistaken anchor with `himo unlink <tag>`, `himo unlink <tag> <file>`, or `himo unlink <tag> <file>:<line>`.
   - Do **not** edit Markdown or source to insert tags. `himo` is out-of-band by design.

## Output

Report:

- proposed tags and why they are shared contracts
- each `himo link` command that was run
- any location skipped because the anchor was not unique
- the final `links` file
