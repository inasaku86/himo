# himo

[![CI](https://github.com/inasaku86/himo/actions/workflows/ci.yml/badge.svg)](https://github.com/inasaku86/himo/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/inasaku86/himo)](https://github.com/inasaku86/himo/releases/latest)
[![License: MIT](https://img.shields.io/github/license/inasaku86/himo)](LICENSE)

[English](README.md) | 日本語

`himo` は、Markdown やソースコードにタグやコメントを埋め込まずに、仕様と実装の対応箇所を同期し続けるためのローカル CLI です。

関連箇所をタグでまとめて、ソート済みの単一ファイル `links` に記録します。`himo show` でタグ・ファイル・行番号に紐づく現在の箇所を確認できます。`himo link --batch` と `himo link --match` は、複数のアンカーを一度にまとめて書き込みます。`himo unlinked` は、そのファイルでまだどの未変更アンカーにも覆われていない AST ノードを列挙します。仕様ドキュメントやソースコードの編集後に `himo check` を実行すると、対応するタグの関連箇所をリストとして一覧表示します。`himo sync` はハッシュを最新化し、すでに `unchanged` と判定されたノードは候補から外します。置き換え候補が複数残るときは、`himo relink <tag> <file>:<line>` でずれたレコードを 1 コマンドで付け直せます。同じ葉ノードが別々の囲みブロックに現れる場合は、任意のスコープ列で区別できます。`himo upgrade` は実行中のバイナリを GitHub Releases の最新版へ置き換えます。

## インストール

`v0.4.1` のビルド済みバイナリは [GitHub Releases](https://github.com/inasaku86/himo/releases) で公開しています。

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

インストーラスクリプトは `himo` を `$CARGO_HOME/bin`（通常は `~/.cargo/bin`）に配置します。その後は `himo upgrade` が現在の OS/arch 向け最新リリースを取得し、`.sha256` があれば照合して実行中のバイナリを置き換えます。`himo upgrade --check` は新しいリリースがあるかどうかだけを表示します。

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

3. `himo check` を実行します。アンカーに変化があったタグ、または同じアンカーが複数箇所に一致するようになったタグについて、紐づくすべての箇所が事実ベースの状態（`changed` / `ambiguous` / `unchanged`）付きで一覧表示されます。変化や重複があれば終了コードは `1`、問題がなければ `0` です。

```bash
himo check
```

```text
[user.status]
  docs/billing.md:4-7     changed
  src/domain/user.ts:1-4  unchanged
```

`-v` / `--diff` を付けると、`changed` のアンカーの下に変更前後の短い抜粋を表示します。対象ファイルがまだ `HEAD` にないときは、同じ `node_kind` の未使用候補も並べます。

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

追跡対象に変更がなければ何も出力せず、終了コード `0` で終わります。きれいな状態で `-v` / `--diff` を付けると、`checked <N> anchor(s) across <M> tag(s): all unchanged` と 1 行で確認できます。

4. 関連箇所を確認（必要なら更新）したら、ハッシュを最新化します。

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

これで、次に追跡対象を変更するまで `himo check` は再び何も出力せず、終了コード `0` で終わります。

`himo sync` が変更されたアンカーを一意に対応付けできないときは、`links` を変えず、番号付きの候補行と 1 行プレビューを出し、`himo relink <tag> <file>:<line>` を案内します。

## `links` のフォーマット

1 行 1 レコードで、4 カラムに任意の 5 列目スコープを足した形式です。辞書順にソートされます。

```text
<tag>  <file>  <node_kind|lines:N>  <hash>  [<scope_kind>:<scope_hash>]
```

例:

```text
billing.retry  docs/billing.md     list_item  9a0b1c2d
user.status    docs/billing.md     list       a1b2c3d4
user.status    src/domain/user.ts  enum_declaration  7f8e9a01
tf.timeout     infra/main.tf       attribute  d5f1230f  block:aa11bb22
```

- `tag` — 関連箇所をまとめるタグ ID
- `file` — リポジトリルートからの相対パス
- `node_kind` — Tree-sitter の生の `node.type`（言語非依存）。パーサーが利用できない場合は `lines:N`
- `hash` — ノードの正規化テキスト（CRLF → LF、各行末の空白を除去）の SHA-256 先頭 8 文字（小文字 16 進数）。Markdown の表ノード（`pipe_table`、`pipe_table_header`、`pipe_table_delimiter_row`、`pipe_table_row`、`pipe_table_cell` など）では、列揃えのための空白や区切り行のダッシュ数の違いは無視し、`:---` / `---:` / `:---:` のような揃え指定のコロンは残します。
- `scope_kind:scope_hash` — 任意。`(node_kind, hash)` がファイル内で一意でないときに付きます。`scope_hash` は、ブロック本体全体ではなく、親ノードの宣言やラベル部分（`module "backend"` や `interface ScheduledGame` など）の SHA-256 先頭 8 文字です。まず一意な `(scope_kind, scope_hash)` ノードを探し、そのバイト範囲の内側だけで `(node_kind, hash)` を探します。既存の 4 カラム記録は、これまでどおりファイル全体を対象に照合します。

5 列目がないときは従来どおり、一致 0 件なら `changed`、1 件なら `unchanged`、2 件以上なら `ambiguous` です。スコープがあるときは、スコープノードが 0 件なら `changed`、2 件以上なら `ambiguous`、1 件ならその内側の葉に同じ 0/1/複数の判定を適用します。

## コマンド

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

- **`himo link`** — `<file>` をパースして `<line>` を囲む AST ノードを列挙し、一意な `(node_kind, hash)` アンカーを書き込みます。`--kind` または `--lines` を指定すると非対話で実行できます。TTY がないときは、候補を `(node_kind, 行範囲)` で重複除去し、各行に `[unique]`、`[unique via scope <ancestor_kind>]`、`[N matches]` のいずれかを付けます。ノードの直近の親が同じ `node_kind` のとき（TypeScript の `union_type` や連鎖した `binary_expression` のような左右再帰）は、式全体をハッシュできるようその連続した連鎖の最も外側のノードを選びます。コンテナを挟んで入れ子になった同じ種類のノード（PHP の入れ子配列、JSON/YAML/TOML の pair、Markdown の入れ子 `list_item`）は別ノードのまま残し、`himo link` は対象行を覆う最も内側のノードを結びます。`(node_kind, hash)` がファイル内で一意でないときは、内側から外側へ囲み祖先を辿り、`body` や `interface_body` のような本体だけのノードは飛ばして、ファイル内で一意かつその内側で葉が一意になる最も近い名前付き祖先を 5 列目に書きます。`--scope <scope_kind>` を付けると、その種類の囲み祖先を必須にします。一意な囲み祖先がなければ、一意でない旨のエラーで終わります。タグは空にできず、空白や制御文字を含められず、先頭を `#` にできません。
- **`himo link --batch <path>`** — `<path>` から、空行と `#` で始まる行を除いた各行を読みます。`<path>` が `-` のときは標準入力を使います。各行は `<tag> <file>:<line>` に任意の `--kind` / `--scope` / `--lines` を足した形式か、タブ区切りの `<tag>\t<file>:<line>[\t<kind>[\t<scope>]]` です。解決規則は通常の `himo link` と同じで、葉が重複していれば自動でスコープします。すべての行を検証してから `links` を書き、1 行でも失敗したら入力行番号付きで誤りをすべて出し、`links` は変えません。成功時はレコードをマージしてソート・重複除去し、`links` を一度だけ書いて、リンクした各レコードと要約を出します。
- **`himo link <tag> <file> --match <substring>`** — `<file>` のうち、リテラル `<substring>` を含む行をすべて対象にします。各行は `--kind` / `--lines` / `--scope` で解決し、`--kind` を省略したときは、一致した文字列全体をバイト範囲に含む、最も狭い一意または自動スコープ可能なノードを選びます。複数の一致行が同じノードに対応するときは 1 件だけリンクします。`<tag>` に `{n}` があるときは、1 始まりの一致番号（`1`、`2`、…）に置き換えます。なければ、一致したノードをすべて同じ `<tag>` で記録します。書き込み前にすべての一致を検証し、ソートして一度だけ書き、各レコードと要約を出します。
- **`himo unlinked`** — `<file>` をパースし、`links` の現在 `unchanged` なアンカーが覆っていない AST ノードを列挙します。`--kind <node_kind>` を付けると、その種類だけを見ます。`--kind` を省略し、`links` にそのファイルの AST レコードがあるときは、すでに使われている `node_kind` を推定します。そのため、リンク済みの兄弟の横に Markdown の `list_item` や `pipe_table_row`、あるいは関数が増えたときも自動で拾えます。`--kind` がなく、そのファイルの AST レコードもないときは、`--kind` を求め、ファイル内のノード種類を列挙します。覆われていないノードは `<file>:<start>-<end>  <node_kind>  <preview>` の形式で出します。対象ノードがすべて覆われていれば何も出さず、終了コード `0` で終わります。
- **`himo show`** — リンク済み箇所の現在の行範囲と事実ベースの状態（`changed` / `ambiguous` / `unchanged`）を表示します。アンカーが `changed` で、そのファイルが `HEAD` にある場合は、`HEAD` 側の範囲を `git diff -U0` のハンクで対応付け、行範囲付きで表示します。未追跡・削除済みなど対応付けできない場合は `<file>  changed` にフォールバックします。`ambiguous` のアンカーは、一致した範囲をすべて `<file>:<r1>,<r2>,...` の形で並べます。引数なしですべてのタグを出力します。`<target>` にはタグ名、`<file>:<line>`、`<file>` のいずれかを指定できます。まずタグ名に一致するものを探し、該当しなければ、行指定はその行を含む未変更の現在範囲、または `ambiguous` のいずれかの一致範囲を持つタグを、ファイル指定はそのファイルを参照するすべてのタグを選びます。
- **`himo check`** — 既定では `links` に記録されたすべてのアンカーを調べます。そのため、作業ツリーが `HEAD` と一致していても、リンク済みファイルへのコミット済み編集を見逃しません。`--all` は互換のために受け付け、同じ全件走査をします。`--base <ref>` を付けると、その ref 以降に変わったファイルだけに絞ります。未追跡のリンク済みファイルも対象です。`git diff` は `--no-renames` 付きで実行するため、ステージ済みの `git mv old new` でも記録済みの `old` が差分に残ります。記録パスがすでに存在しないリンク済みファイルは、リネームや削除がコミット済みでも走査します。Git のリネームは `<old_path>  changed (renamed to <new_path>)` と出します。アンカーに変化があったタグ、または同じアンカーが複数箇所に一致するようになったタグごとに、関連するすべての箇所を `changed`、`ambiguous`、`unchanged` の状態付きで出力します。`changed` のアンカーは、記録ハッシュが残っている基準側があれば、対応付けた作業ツリー上の行範囲を付けます。未コミットの編集では `HEAD`、コミット済みの編集では、その `(node_kind, hash)` がまだ存在した直近 20 件以内のコミットを使います。`ambiguous` のアンカーは一致した範囲をすべて付けます。`-v` / `--diff` を付けると、変更されたアンカーの下に基準側と作業ツリー側の短い抜粋を表示します。コミット後でも行範囲と抜粋を出します。スコープ付きアンカーが、葉のテキストはそのままで親の見出しだけ変わったために `changed` になったときは、同じ葉の抜粋を並べず、`scope changed` と見出しの変更前・変更後を出します。変更されたレコードのファイルがまだ `HEAD` にないときは、同じ `node_kind` で、そのファイルの他レコードが `unchanged` としてすでに対応付けているノードを除いた候補を `candidates:` として `<file>:<start>-<end>` と 1 行プレビュー付きで出します（最大 5 件）。`ambiguous` のアンカーは状態行だけを出します。12 行を超える抜粋は省略します。通常の `himo check` は、アンカーごとに 1 行の一覧のままです。通常の `himo check` / `himo check --all` は、きれいな状態では何も出しません。`himo check -v` / `--diff` は、きれいな状態なら `checked <N> anchor(s) across <M> tag(s): all unchanged` と出します。変化や重複があれば終了コード `1`、問題がなければ `0` です。
- **`himo sync`** — 変更された `HEAD` 側のノードを `git diff -U0 HEAD -- <file>` のハンク経由で対応付け、ハッシュを再計算して `links` を書き換えます。タグを指定すると、そのタグだけを更新します。コミット済み・未コミットを問わず、そのファイルでいずれかのレコードが `unchanged` として対応付けているノードは使用済みとして扱います。ハンクでの対応付けが一意に決まらないとき、またはファイルがまだ `HEAD` にないときは、同じ `node_kind` の未使用ノードを見ます。未使用候補がちょうど 1 件で、そのハッシュがファイル内で一意なら自動で更新します。たとえば Markdown の表やリストで 1 行だけ編集し、残りのリンク済み行が `unchanged` のままなら、その 1 行へ更新できます。未使用候補が複数残り、標準入力と標準出力がどちらも TTY なら、行範囲と 1 行プレビュー（`HEAD` があれば旧プレビューも）を番号付きで出し、番号を待ちます。`0` または Enter でスキップします。非対話のとき、またはスキップしたときは `links` を変えず、番号付き候補と `himo relink <tag> <file>:<line>` を案内します。`HEAD` にないファイルの `lines:N` は手動での再リンクが必要です。Git が記録パスのリネーム（`git mv`。コミット済みも含む）を報告しているときは、記録済みの `(node_kind, hash)` が新しいパスで一意に一致すれば `file` を書き換えます。新しいパスで曖昧なく対応付けできる場合も更新します。Git のリネーム記録がないファイルシステム上の改名、削除、別ファイルへのコピーはそのまま残し、手動で再リンクできるよう報告します。挿入行と編集が重なり、未使用候補が複数残る場合も手動での再リンクを求めます。以前は一意だった `(node_kind, hash)` が 2 箇所以上に一致するようになった場合は、そのレコードを書き換えず、より広い一意なノードかスコープ付きでタグを付け直すよう求めます。スコープ付きレコードは、葉かスコープのどちらかが変われば両方のハッシュを最新化します。
- **`himo upgrade`** — `https://api.github.com/repos/inasaku86/himo/releases/latest` を `User-Agent: himo/<version>` 付きで問い合わせ、リリースタグと実行中バージョンを SemVer で比較します。現在のバージョンが最新以上なら `himo <current> is already up to date.` と出して終了コード `0` で終わります。`--check` はバイナリを変えず `update available: <current> -> <latest>` と出します。それ以外は現在のターゲット向け `cargo-dist` 書庫（`himo-aarch64-apple-darwin.tar.gz`、`himo-x86_64-apple-darwin.tar.gz`、`himo-x86_64-unknown-linux-gnu.tar.gz`、`himo-aarch64-unknown-linux-gnu.tar.gz`、`himo-x86_64-pc-windows-msvc.zip`）を取得し、対応する `.sha256` があれば照合し、実行ファイルと同じディレクトリへ `himo` を展開して置き換えます。成功時は `upgraded himo <current> -> <latest>` と出します。
- **`himo relink`** — 既存の `(tag, file)` レコードを、`<file>:<line>` のアンカーへ 1 コマンドで置き換えます。該当レコードがなければエラーにし、`himo link` を案内します。`--kind` / `--lines` を省略したときは、そのタグとファイルのレコードが 1 件だけ、または `changed` / `ambiguous` のレコードが 1 件だけなら、その `node_kind` または `lines:N` を引き継ぎます。引き継いだ種類が対象行にあり、ファイル内で一意なら、古いレコードを置き換えて `relinked <tag>  <file>  <node_kind>  <new_hash>` と出します。スコープを書いたときはその列も出します。種類がその行にない、または一意でなくスコープでも区別できないときは、`himo link` と同様にその行の候補 kind を列挙します。対象が複数あり `--kind` もないときは `--kind <node_kind>` を求めます。`--kind`、`--lines`、`--scope` を渡したときは、一致するレコード、またはそのタグとファイルの唯一のレコードを、同じ一意性とスコープの確認のあとで置き換えます。
- **`himo unlink`** — リンクを外します。`himo unlink <tag>` はそのタグのリンクをすべて外します。`himo unlink <tag> <file>` は、アンカーがずれていても、複数箇所に一致していても、ファイルが削除されていても、そのファイル内の指定タグを外します。`himo unlink <tag> <file>:<line>` は、現在の未変更範囲、または `ambiguous` のいずれかの一致範囲がその行を含むリンクを外します。同じ行に複数の `(tag, file)` レコードがかかるときは、まとめて消さず、各一致の `node_kind` と現在の行範囲を出します。`--kind <node_kind>` を付けて再実行するか、`:line` なしの `<file>` でそのファイルのアンカーをすべて外してください。`--kind` はタグ指定だけ、ファイル指定だけの形式にも効きます。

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
- **非対話モード（スクリプト / AI エージェント）:** `--kind` を付けずに `himo link <tag> <file>:<line>` を実行すると、重複を除いた候補一覧が出ます。ファイル内で一意な `(node_kind, hash)` が先に並び `[unique]` と付きます。衝突していても囲み祖先で区別できる種類には `[unique via scope <ancestor_kind>]` が付き、それでも区別できない種類には `[N matches]` が付きます。`[unique]` か自動スコープできる `--kind` を選んで再実行してください。特定の囲み祖先に固定するときは `--scope <scope_kind>` を付けます。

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

`himo relink` でも同じ `--kind` / `--lines` / `--scope` を使えます。省略すると、判断が一意なときに既存レコードの `node_kind` または `lines:N` を引き継ぎます。引き継いだ種類が `<file>:<line>` にない、または一意でなくスコープでも区別できないときは、`himo link` と同様にその行の候補 kind を列挙します。

複数箇所をまとめてリンクし、まだリンクしていない兄弟を探す例:

```bash
himo link --batch links.batch
himo link spec.item.{n} docs/billing.md --match "- " --kind list_item
himo unlinked docs/billing.md
```

### 同一の葉ノードを区別する `--scope`

同じ葉テキストが 2 つの囲みブロックに現れると、`(node_kind, hash)` は一意になりません。そのときは `himo link` が、Terraform の `body` や TypeScript の `interface_body` のような本体だけのノードを飛ばし、一意な最も近い名前付き祖先を記録します。

```bash
himo link tf.timeout infra/main.tf:232 --kind attribute
# linked tf.timeout  infra/main.tf  attribute  d5f1230f  block:aa11bb22
```

5 列目のハッシュは、その祖先の見出し（`module "backend"`、`interface ScheduledGame`、YAML の `backend:`）から計算します。同じブロックに無関係な属性・フィールド・コメントを足しても、スコープ付きアンカーは `unchanged` のままです。見出しそのものを変えるとスコープ付きの葉は `changed` になり、`himo check -v` は `scope changed` と出します。

`--scope block` は、その囲み `block` が存在し、ファイル内で一意で、内側に一致する葉がちょうど 1 件あることを求めます。存在しない、欠けている、または曖昧な `--scope` は `links` を書かずに失敗します。

## 言語パーサー

Tree-sitter の WASM パーサーは以下の順で遅延ロードされます。

1. `$HIMO_GRAMMAR_DIR`（設定されている場合）
2. `~/.cache/himo/grammars`

キャッシュに見つからない場合、`himo` はバージョン固定済みの `.wasm` を自動ダウンロードします（`HIMO_OFFLINE=1` を指定している場合を除く）。未対応の拡張子やパーサーを読み込めないファイルは、`lines:N` によるスライディングウィンドウのハッシュ照合にフォールバックします。

自動ダウンロード対応言語: Markdown、TypeScript/TSX/JS、Go、Rust、Python、SQL、YAML、JSON、TOML、Terraform（`.tf` / `.tfvars` / `.hcl`）、Ruby、Java、Kotlin、Swift、C、C++、C#、PHP、Bash、HTML、CSS、Lua、Scala、Elixir。

## オンボーディングスキル

[`skills/himo-onboarding/SKILL.md`](skills/himo-onboarding/SKILL.md) を既存リポジトリに配置すると、仕様書とコードを走査して関連箇所の初期タグ候補を提案し、`himo link`、`himo link --batch`、`himo link --match` で `links` をブートストラップできます。兄弟ノードが増えたあとは、`himo unlinked <file>` でまだ覆われていないノードを確認できます。
