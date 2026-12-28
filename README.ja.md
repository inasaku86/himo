# himo

[![CI](https://github.com/inasaku86/himo/actions/workflows/ci.yml/badge.svg)](https://github.com/inasaku86/himo/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/inasaku86/himo)](https://github.com/inasaku86/himo/releases/latest)
[![License: MIT](https://img.shields.io/github/license/inasaku86/himo)](LICENSE)

[English](README.md) | 日本語

`himo` は、Markdown やソースコードにタグやコメントを埋め込まずに、仕様と実装の対応箇所を同期し続けるためのローカル CLI です。

関連箇所をタグでまとめて、ソート済みの単一ファイル `links` に記録します。`himo show` でタグ・ファイル・行番号に紐づく現在の箇所を確認でき、仕様ドキュメントやソースコードの編集後に `himo check` を実行すると、対応するタグの関連箇所をリストとして一覧表示します。

## インストール

`v0.2.0` のビルド済みバイナリは [GitHub Releases](https://github.com/inasaku86/himo/releases) で公開しています。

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

仕様書とソースコードがすでにコミットされている Git リポジトリから始めます。ここでは Markdown と TypeScript にまたがる対応箇所を `user.status` タグで紐づけてみます。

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

3. `himo check` を実行します。アンカーに変化があったタグについて、紐づくすべての箇所が事実ベースの状態（`changed` / `unchanged`）付きで一覧表示されます。変化があれば終了コードは `1`、変化がなければ `0` です。

```bash
himo check
```

```text
[user.status]
  docs/billing.md         changed
  src/domain/user.ts:1-4  unchanged
```

追跡対象に変更がなければ何も出力せず、終了コード `0` で終わります。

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

これで、次に追跡対象を変更するまで `himo check` は再び何も出力せず、終了コード `0` で終わります。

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

- `tag` — 関連箇所をまとめるタグ ID
- `file` — リポジトリルートからの相対パス
- `node_kind` — Tree-sitter の生の `node.type`（言語非依存）。パーサーが利用できない場合は `lines:N`
- `hash` — ノードの正規化テキスト（CRLF → LF、各行末の空白を除去）の SHA-256 先頭 8 文字（小文字 16 進数）

## コマンド

```bash
himo link <tag> <file>:<line> [--kind <node_kind>] [--lines <N>]
himo show [target]
himo check [--base <ref> | --all]
himo update [tag...]
himo unlink <tag> [target]
```

- **`himo link`** — `<file>` をパースして `<line>` を囲む AST ノードを列挙し、一意な `(node_kind, hash)` アンカーを書き込みます。`--kind` または `--lines` を指定すると非対話で実行できます。タグは空にできず、空白や制御文字を含められず、先頭を `#` にできません。
- **`himo show`** — リンク済み箇所の現在の行範囲と事実ベースの状態（`changed` / `unchanged`）を表示します。引数なしですべてのタグを出力します。`<target>` にはタグ名、`<file>:<line>`、`<file>` のいずれかを指定できます。まずタグ名に一致するものを探し、該当しなければ、行指定はその行を含む未変更の現在範囲を持つタグを、ファイル指定はそのファイルを参照するすべてのタグを選びます。
- **`himo check`** — `HEAD` または `--base <ref>` との差分に加え、未追跡ファイルも対象にします。`--all` では `links` に載っているすべてのファイルを見ます。アンカーに変化があったタグごとに、関連するすべての箇所を `changed` または `unchanged` の状態付きで出力します。変化があれば終了コード `1`、変化がなければ `0` です。
- **`himo update`** — 変更された `HEAD` 側のノードを `git diff -U0 HEAD -- <file>` のハンク経由で対応付け、ハッシュを再計算して `links` を書き換えます。タグを指定すると、そのタグだけを更新します。削除された箇所や別ファイルへ移動した箇所はそのまま残し、手動で再リンクできるよう報告します。挿入行と編集が重なって対応先を一意に決められない場合も、手動での再リンクを求めます。
- **`himo unlink`** — リンクを外します。`himo unlink <tag>` はそのタグのリンクをすべて外します。`himo unlink <tag> <file>` は、アンカーがずれていてもファイルが削除されていても、そのファイル内の指定タグを外します。`himo unlink <tag> <file>:<line>` は、現在の未変更範囲がその行を含むリンクを外します。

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

`--kind` に指定するのは各言語の Tree-sitter パーサーが定義する生の AST ノード種別名であり、`himo` 独自の固定リストではありません。たとえば TypeScript なら `enum_declaration`、Terraform なら `block`、Markdown なら `list_item` です。未対応の言語や、パーサー未キャッシュのオフライン環境では、`lines:<N>` のスライディングウィンドウ照合にフォールバックします。

任意の行で使える `--kind` の調べ方:

- **対話モード（TTY）:** `--kind` を付けずに `himo link <tag> <file>:<line>` を実行し、対話プロンプトから粒度を選びます。
- **非対話モード（スクリプト / AI エージェント）:** `--kind` を付けずに `himo link <tag> <file>:<line>` を実行すると、その行を囲むノードが内側から外側の順で `candidates: <kind>:<lines>, ...` として出力されます。その中から選んで `--kind <kind>` 付きで再実行してください。

```bash
himo link user.status src/domain/user.ts:1
# candidates: identifier:1, enum_body:1-4, enum_declaration:1-4, export_statement:1-4, program:1-4
himo link user.status src/domain/user.ts:1 --kind enum_declaration
```

## 言語パーサー

Tree-sitter の WASM パーサーは以下の順で遅延ロードされます。

1. `$HIMO_GRAMMAR_DIR`（設定されている場合）
2. `~/.cache/himo/grammars`

キャッシュに見つからない場合、`himo` はバージョン固定済みの `.wasm` を自動ダウンロードします（`HIMO_OFFLINE=1` を指定している場合を除く）。未対応の拡張子やパーサーを読み込めないファイルは、`lines:N` によるスライディングウィンドウのハッシュ照合にフォールバックします。

自動ダウンロード対応言語: Markdown、TypeScript/TSX/JS、Go、Rust、Python、SQL、YAML、JSON、TOML、Terraform（`.tf` / `.tfvars` / `.hcl`）、Ruby、Java、Kotlin、Swift、C、C++、C#、PHP、Bash、HTML、CSS、Lua、Scala、Elixir。

## オンボーディングスキル

[`skills/himo-onboarding/SKILL.md`](skills/himo-onboarding/SKILL.md) を既存リポジトリに配置すると、仕様書とコードを走査して関連箇所の初期タグ候補を提案し、`himo link` で `links` をブートストラップできます。
