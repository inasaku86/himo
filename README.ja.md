# himo

[![CI](https://github.com/inasaku86/himo/actions/workflows/ci.yml/badge.svg)](https://github.com/inasaku86/himo/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/inasaku86/himo)](https://github.com/inasaku86/himo/releases/latest)
[![License: MIT](https://img.shields.io/github/license/inasaku86/himo)](LICENSE)

[English](README.md) | 日本語

`himo` は、Markdown やソースコードにタグやコメントを埋め込まずに、仕様と実装の対応箇所を同期し続けるためのローカル CLI です。

共有する規約（コントラクト）はソート済みの単一ファイル `links` に記録します。`himo show` でタグ・ファイル・行番号に紐づく現在の箇所を確認でき、仕様ドキュメントやソースコードの編集後に `himo check` を実行すると、対応するタグの関連箇所をリストとして一覧表示します。

## なぜ `himo` か

- **0** — Markdown やソースコードへの独自記法・コメント追加なし
- **1** — 管理するのはソート済みの `links` ファイルのみ
- **4** — コマンドは `link`、`show`、`check`、`update` のみ
- Tree-sitter WASM の遅延ロードによる AST アンカー（グラマー未対応時は `lines:N` にフォールバック）
- 人間にもコーディングエージェントにも扱いやすい設計: 非対話の `--kind` / `--lines`、安定したテキスト出力、ファイル汚染なし

## インストール

`v0.1.1` のビルド済みバイナリは [GitHub Releases](https://github.com/inasaku86/himo/releases) で公開しています。

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/inasaku86/himo/releases/latest/download/himo-installer.sh | sh
```

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/inasaku86/himo/releases/latest/download/himo-installer.ps1 | iex"
```

ソースからビルドする場合:

```bash
cargo install --git https://github.com/inasaku86/himo
```

インストーラスクリプトは `himo` を `$CARGO_HOME/bin`（通常は `~/.cargo/bin`）に配置します。

## クイックスタート

仕様書とソースコードがすでにコミットされている Git リポジトリから始めます。ここでは Markdown と TypeScript にまたがる `user.status` 規約を追跡してみます。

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

1. 各箇所をリンクします。`--kind` を渡すと対話プロンプトなしで登録できます。

```bash
himo link user.status docs/billing.md:5 --kind list
himo link user.status src/domain/user.ts:1 --kind enum_declaration
```

```text
linked user.status  docs/billing.md  list  41c2385d
linked user.status  src/domain/user.ts  enum_declaration  8eb41c08
```

`links` は辞書順に書き換えられます。

```text
user.status  docs/billing.md  list  41c2385d
user.status  src/domain/user.ts  enum_declaration  8eb41c08
```

作成された `links` を他のファイルと一緒にコミットします。

2. 追跡対象のファイルを編集します。ここでは `docs/billing.md` の Status に `- pending` を追加したとします。

3. `himo check` を実行します。アンカーに変化があったタグについて、紐づくすべての箇所が事実ベースの状態（`changed` / `unchanged`）付きで一覧表示されます。

```bash
himo check
```

```text
[user.status]
  docs/billing.md         changed
  src/domain/user.ts:1-4  unchanged
```

追跡対象に変更がなければ何も出力されません。

4. 関連箇所を確認（必要なら更新）したら、ハッシュを最新化します。

```bash
himo update
```

```text
updated 1 link(s)
```

```text
user.status  docs/billing.md  list  e3ef4a8a
user.status  src/domain/user.ts  enum_declaration  8eb41c08
```

これで、次に追跡対象を変更するまで `himo check` は再び何も出力しなくなります。

## `links` のフォーマット

1 行 1 レコード、4 カラム構成で辞書順にソートされます。

```text
<tag>  <file>  <node_kind|lines:N>  <hash>
```

例:

```text
billing.retry  docs/billing.md     list_item  9a0b1c2d
user.status    docs/billing.md     list       a1b2c3d4
user.status    src/domain/user.ts  enum_declaration  7f8e9a01
```

- `tag` — 論理的な規約 / グループ ID
- `file` — リポジトリルートからの相対パス
- `node_kind` — Tree-sitter の生の `node.type`（言語非依存）。グラマーが利用できない場合は `lines:N`
- `hash` — ノードの正規化テキスト（CRLF → LF、各行末の空白を除去）の SHA-256 先頭 8 文字（小文字 16 進数）

## コマンド

```bash
himo link <tag> <file>:<line> [--kind <node_kind>] [--lines <N>]
himo show [target]
himo check [--base <ref> | --all]
himo update
```

- **`himo link`** — `<file>` をパースして `<line>` を囲む AST ノードを列挙し、一意な `(node_kind, hash)` アンカーを書き込みます。`--kind` または `--lines` を指定すると非対話で実行できます。
- **`himo show`** — リンク済み箇所の現在の行範囲と事実ベースの状態（`changed` / `unchanged`）を表示します。引数なしですべてのタグを出力します。`<target>` にはタグ名、`<file>:<line>`、`<file>` のいずれかを指定できます。まずタグ名に一致するものを探し、該当しなければ、行指定はその行を含む未変更の現在範囲を持つタグを、ファイル指定はそのファイルを参照するすべてのタグを選びます。
- **`himo check`** — `git diff --name-only HEAD`（または `--base <ref>` / `--all`）を参照し、アンカーに変化があったタグごとに、関連するすべての箇所を `changed` または `unchanged` の状態付きで出力します。
- **`himo update`** — 変更された `HEAD` 側のノードを `git diff HEAD -- <file>` のハンク経由で対応付け、ハッシュを再計算して `links` を書き換えます。削除された箇所や別ファイルへ移動した箇所はそのまま残し、手動で再リンクできるよう報告します。

編集前にリンク箇所を確認する例:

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

`--kind` に指定するのは各言語の Tree-sitter グラマーが定義する生の AST ノード種別名であり、`himo` 独自の固定リストではありません。たとえば TypeScript なら `enum_declaration`、Terraform なら `block`、Markdown なら `list_item` です。未対応の言語や、グラマー未キャッシュのオフライン環境では、`lines:<N>` のスライディングウィンドウ照合にフォールバックします。

任意の行で使える `--kind` の調べ方:

- **対話モード（TTY）:** `--kind` を付けずに `himo link <tag> <file>:<line>` を実行し、対話プロンプトから粒度を選びます。
- **非対話モード（スクリプト / AI エージェント）:** `--kind` を付けずに `himo link <tag> <file>:<line>` を実行すると、その行を囲むノードが内側から外側の順で `candidates: <kind>:<lines>, ...` として出力されます。その中から選んで `--kind <kind>` 付きで再実行してください。

```bash
himo link user.status src/domain/user.ts:1
# candidates: identifier:1, enum_body:1-4, enum_declaration:1-4, export_statement:1-4, program:1-4
himo link user.status src/domain/user.ts:1 --kind enum_declaration
```

## グラマー

Tree-sitter の WASM グラマーは以下の順で遅延ロードされます。

1. `$HIMO_GRAMMAR_DIR`（設定されている場合）
2. `~/.cache/himo/grammars`

キャッシュに見つからない場合、`himo` はバージョン固定済みの `.wasm` を自動ダウンロードします（`HIMO_OFFLINE=1` を指定している場合を除く）。未対応の拡張子やグラマーを読み込めないファイルは、`lines:N` によるスライディングウィンドウのハッシュ照合にフォールバックします。

自動ダウンロード対応言語: Markdown、TypeScript/TSX/JS、Go、Rust、Python、SQL、YAML、JSON、TOML、Terraform（`.tf` / `.tfvars` / `.hcl`）、Ruby、Java、Kotlin、Swift、C、C++、C#、PHP、Bash、HTML、CSS、Lua、Scala、Elixir。

## オンボーディングスキル

[`skills/himo-onboarding/SKILL.md`](skills/himo-onboarding/SKILL.md) を既存リポジトリに配置すると、仕様書とコードを走査して共有コントラクトの初期タグ候補を提案し、`himo link` で `links` をブートストラップできます。

## リリース

必要に応じて `Cargo.toml` の `version` を更新して `main` にマージし、対応するタグをプッシュします。

```bash
git tag v0.1.1
git push origin v0.1.1
```

タグをプッシュすると `.github/workflows/release.yml` が起動し、各プラットフォーム向けアーカイブとシェル / PowerShell 用インストーラをビルドして GitHub Release に公開します。

Homebrew はまだ有効化していません。`inasaku86/homebrew-tap` を作成したら、`dist-workspace.toml` の `installers` に `"homebrew"` を追加して `tap = "inasaku86/homebrew-tap"` を設定し、同 tap への書き込み権限を持つ `HOMEBREW_TAP_TOKEN` シークレットを登録したうえで `dist generate` を再実行してください。

## 開発

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
HIMO_GRAMMAR_DIR=tests/grammars HIMO_OFFLINE=1 cargo test
```
