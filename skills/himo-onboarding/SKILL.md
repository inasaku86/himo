---
name: himo-onboarding
description: Scan an existing repository's specs and source, propose shared contract tags, and bootstrap a `links` file with `himo link`.
---

# himo onboarding

Use this skill when a repository should adopt `himo` for the first time. The goal is a small, accurate initial `links` file — not a tag on every paragraph.

## Preconditions

- `himo` is on `PATH` (`himo --help` works). If it is not, install with `curl --proto '=https' --tlsv1.2 -LsSf https://github.com/inasaku86/himo/releases/latest/download/himo-installer.sh | sh`.
- The working tree is a Git repository.
- Grammars can load (`HIMO_GRAMMAR_DIR` or `~/.cache/himo/grammars`). If a grammar is missing, `himo link --lines <N>` still works.

## Steps

1. **Inventory contracts**
   - Read Markdown specs (`docs/`, `*.md`) and the source they describe.
   - Look for values that must stay aligned across files: enums, status lists, retry counts, API field names, screen copy, SQL CHECK constraints, config keys.
   - Ignore prose that has no code or spec counterpart.

2. **Propose tags**
   - Use dotted ids: `user.status`, `billing.retry`, `order.state`.
   - One tag per shared contract, reused at every location that must be reviewed together.
   - Prefer the coarsest node that still matches the contract (`list` / `enum_declaration` / `table`) unless sibling items need different tags (`list_item`).

3. **Bootstrap `links`**
   - For each proposed location, pick a 1-based line inside the node.
   - Non-interactive (required for agents):

     ```bash
     himo link user.status docs/billing.md:14 --kind list
     himo link user.status src/domain/user.ts:4 --kind enum_declaration
     ```

   - If the extension is unsupported or the grammar is unavailable:

     ```bash
     himo link legacy.flag notes/contract.txt:12 --lines 3
     ```

   - `himo link` fails when `(node_kind, hash)` is not unique in the file. Narrow the node (`list_item` instead of `list`) or pick a more distinctive span.

4. **Verify**
   - Confirm `links` is sorted 4-column text and contains every proposed tag at least twice when the contract is shared.
   - Run `himo check --all`. A clean tree should print nothing.
   - Do **not** edit Markdown or source to insert tags. `himo` is out-of-band by design.

## Output

Report:

- proposed tags and why they are shared contracts
- each `himo link` command that was run
- any location skipped because the anchor was not unique
- the final `links` file
