---
name: himo-onboarding
description: Scan an existing repository's specs and source, propose shared contract tags, and bootstrap a `links` file with `himo link`, `himo link --batch`, or `himo link --match`. After edits, use `himo unlinked`, `himo check`, `himo sync`, and `himo relink`.
---

# himo onboarding

Use this skill when a repository should adopt `himo` for the first time. The goal is a small, accurate initial `links` file — not a tag on every paragraph.

## Preconditions

- `himo` is on `PATH` (`himo --help` works). If it is not, install with `curl --proto '=https' --tlsv1.2 -LsSf https://github.com/inasaku86/himo/releases/latest/download/himo-installer.sh | sh`. After install, `himo upgrade --check` reports whether a newer GitHub Release exists, and `himo upgrade` replaces the running binary.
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

   - If you do not know the exact Tree-sitter `--kind` at `<file>:<line>` (for example `block` in Terraform `.tf`), run `himo link <tag> <file>:<line>` without `--kind`. In a non-interactive shell this fails and prints a deduplicated candidate list. Unique anchors are marked `[unique]` and listed first; colliding kinds that can be disambiguated by an enclosing ancestor are marked `[unique via scope <ancestor_kind>]`; remaining collisions are marked `[N matches]`. Rerun with a `[unique]` or auto-scopable `--kind`. The same `--kind` discovery applies to `himo relink` when the inherited kind is missing or not unique.
   - Link many locations in one pass with `--batch`. Each non-empty, non-`#` line is `<tag> <file>:<line>` plus optional `--kind` / `--scope` / `--lines`, or tab-separated `<tag>\t<file>:<line>[\t<kind>[\t<scope>]]`. `-` reads stdin. Every line is validated before `links` is written:

     ```bash
     himo link --batch links.batch
     himo link --batch -
     ```

   - Link every line that contains a literal substring with `--match`. Omit `--kind` to pick the narrowest unique or auto-scopable node whose byte span covers the entire matched substring. Put `{n}` in the tag to number matches from 1:

     ```bash
     himo link spec.item docs/billing.md --match "- " --kind list_item
     himo link spec.item.{n} docs/billing.md --match "- " --kind list_item
     ```

   - If the extension is unsupported or the grammar is unavailable:

     ```bash
     himo link legacy.flag notes/contract.txt:12 --lines 3
     ```

   - When `(node_kind, hash)` is not unique in the file, `himo link` automatically writes an optional 5th column `<scope_kind>:<scope_hash>` for the nearest named enclosing ancestor that is unique in the file and makes the leaf unique inside it. Body-only wrappers such as `body` or `interface_body` are skipped. `scope_hash` is taken from the ancestor's structural header (`module "backend"`, `interface ScheduledGame`), so unrelated edits inside the same block do not change the scope. When a node's immediate parent has the same `--kind` (TypeScript `union_type` or chained `binary_expression`), bind the outermost node of that contiguous chain. Container-nested nodes of the same kind stay distinct, and link binds the innermost node covering the target line. Pass `--scope <scope_kind>` to require a specific ancestor such as `block` in Terraform. If no unique enclosing ancestor exists, the command fails; narrow the node or pick a more distinctive span. Existing 4-column records remain valid.

4. **Verify**
   - Confirm `links` is sorted text with 4 columns, or 5 when a scope was required, and contains every proposed tag at least twice when the contract is shared.
   - Run `himo check`. By default it inspects every anchor in `links`, including committed edits; `--all` is the same full scan, and `--base <ref>` narrows to files changed since that ref. A clean tree should print nothing and exit `0`. `himo check -v` on a clean tree prints `checked <N> anchor(s) across <M> tag(s): all unchanged`. Drift or a duplicated anchor exits `1`. A staged or committed `git mv` is reported as `<old_path>  changed (renamed to <new_path>)`. Changed anchors include a mapped `<file>:<start>-<end>` range when a baseline blob still has the recorded hash, including after the edit was committed. Ambiguous anchors print every matched range as `<file>:<r1>,<r2>,...` with status `ambiguous`. Use `himo check -v` or `himo check --diff` to inspect before/after snippets for each changed anchor, including committed edits. When a scoped leaf is unchanged but its parent header was renamed, `-v` prints `scope changed`. On a file that is not in `HEAD`, `-v` also lists unclaimed candidate line ranges and one-line previews.
   - After reviewing related locations, run `himo sync` or `himo sync <tag>` to refresh hashes. Nodes already matched as `unchanged` in the same file are treated as claimed, so editing one linked Markdown table row or list item can auto-sync when only one unclaimed node of that `node_kind` remains. After `git mv`, `himo sync` rewrites `file` when the recorded `(node_kind, hash)` uniquely matches the new path, or remaps the node there when that is unambiguous. If several unclaimed candidates remain, non-interactive `himo sync` leaves `links` unchanged, prints numbered line ranges with one-line previews, and suggests `himo relink <tag> <file>:<line>`. Use `himo relink` to replace a drifted `(tag, file)` record in one command; omit `--kind` to inherit the existing `node_kind` when that choice is unambiguous. If a previously unique `(node_kind, hash)` now matches two or more locations, `himo sync` leaves `links` unchanged and asks you to re-link that tag on a wider unique node or with `--scope`. Scoped records refresh both the leaf hash and the scope hash. `lines:N` anchors on files not in `HEAD` always need a manual re-link.
   - Use `himo check -v` on an uncommitted file to see unclaimed candidate line numbers and previews under a `changed` anchor.
   - `himo show <file>:<line>` matches a tag when the current unmodified span, or any span of an `ambiguous` match, covers that line.
   - Markdown tables ignore column-alignment padding and delimiter dash counts when hashing, but cell text, row/column edits, and alignment colons (`:---`, `---:`, `:---:`) still change the hash.
   - Replace a drifted anchor with `himo relink <tag> <file>:<line>`. Remove a mistaken anchor with `himo unlink <tag>`, `himo unlink <tag> <file>`, or `himo unlink <tag> <file>:<line>`. If `<file>:<line>` matches more than one record, `unlink` lists each `node_kind` and line range and asks for `--kind <node_kind>` instead of deleting every match.
   - After adding a sibling Markdown `list_item` / `pipe_table_row` or a new function next to linked siblings, run `himo unlinked <file>`. When `links` already has AST records for that file, `--kind` can be omitted and the command inspects the kinds already used there. Pass `--kind <node_kind>` to inspect one kind. Covered files print nothing.
   - Do **not** edit Markdown or source to insert tags. `himo` is out-of-band by design.

## Output

Report:

- proposed tags and why they are shared contracts
- each `himo link`, `himo link --batch`, `himo link --match`, or `himo relink` command that was run
- any location skipped because the anchor was not unique and could not be scoped
- the final `links` file
