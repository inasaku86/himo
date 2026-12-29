use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

fn grammar_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/grammars")
}

fn himo(repo: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_himo"));
    cmd.current_dir(repo)
        .env("HIMO_GRAMMAR_DIR", grammar_dir())
        .env("HIMO_OFFLINE", "1");
    cmd
}

fn run_ok(repo: &Path, args: &[&str]) -> String {
    let output = himo(repo).args(args).output().expect("spawn himo");
    assert!(
        output.status.success(),
        "himo {:?} failed\nstdout:\n{}\nstderr:\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn run(repo: &Path, args: &[&str]) -> Output {
    himo(repo).args(args).output().expect("spawn himo")
}

fn run_stdin(repo: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = himo(repo)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn himo");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait himo")
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_repo() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init"]);
    git(dir.path(), &["config", "user.email", "himo@example.com"]);
    git(dir.path(), &["config", "user.name", "himo"]);
    git(dir.path(), &["config", "commit.gpgsign", "false"]);
    dir
}

fn write(repo: &Path, rel: &str, contents: &str) {
    let path = repo.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

fn commit_all(repo: &Path, msg: &str) {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-m", msg]);
}

fn read_links(repo: &Path) -> String {
    fs::read_to_string(repo.join("links")).unwrap()
}

fn link_kind(repo: &Path, tag: &str, target: &str, kind: &str) {
    run_ok(repo, &["link", tag, target, "--kind", kind]);
}

fn run_check_drift(repo: &Path, args: &[&str]) -> String {
    let output = run(repo, args);
    assert_eq!(
        output.status.code(),
        Some(1),
        "expected himo {:?} to exit 1 on drift\nstdout:\n{}\nstderr:\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "drift check must keep stderr empty, got:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn run_check_clean(repo: &Path, args: &[&str]) {
    let output = run(repo, args);
    assert_eq!(
        output.status.code(),
        Some(0),
        "expected himo {:?} to exit 0 when clean\nstdout:\n{}\nstderr:\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "clean check must keep stdout empty, got:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        output.stderr.is_empty(),
        "clean check must keep stderr empty, got:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn hash_for(links: &str, tag: &str, file: &str, kind: &str) -> String {
    links
        .lines()
        .find(|line| {
            let cols: Vec<_> = line.split_whitespace().collect();
            (cols.len() == 4 || cols.len() == 5)
                && cols[0] == tag
                && cols[1] == file
                && cols[2] == kind
        })
        .unwrap_or_else(|| panic!("missing {tag} {file} {kind} in:\n{links}"))
        .split_whitespace()
        .nth(3)
        .unwrap()
        .to_string()
}

const BILLING: &str = "\
# Billing

## Status
- active
- inactive

## Retry
- retry once
- retry twice
";

const BILLING_PENDING: &str = "\
# Billing

## Status
- active
- inactive
- pending

## Retry
- retry once
- retry twice
";

const BILLING_EXTRA: &str = "\
# Billing

## Status
- active
- inactive

## Retry
- retry once
- retry twice

## Extra
- unrelated
";

const BILLING_INACTIVE_UPDATED: &str = "\
# Billing

## Status
- active
- inactive-updated

## Retry
- retry once
- retry twice
";

const BILLING_WITHOUT_ACTIVE: &str = "\
# Billing

## Status
- inactive

## Retry
- retry once
- retry twice
";

const BILLING_PENDING_BEFORE_INACTIVE: &str = "\
# Billing

## Status
- active
- pending
- inactive

## Retry
- retry once
- retry twice
";

const BILLING_PENDING_AND_INACTIVE_UPDATED: &str = "\
# Billing

## Status
- active
- pending
- inactive-updated

## Retry
- retry once
- retry twice
";

const SCREEN: &str = "\
# Screen

- active
- inactive
";

const SCREEN_PENDING: &str = "\
# Screen

- active
- inactive
- pending
";

const USER_TS: &str = "\
export enum Status {
  Active = \"active\",
  Inactive = \"inactive\",
}
";

const MAIN_TF: &str = "\
terraform {
  required_version = \">= 1.5.0\"
}

resource \"aws_s3_bucket\" \"logs\" {
  bucket = \"app-logs\"
}

variable \"region\" {
  type    = string
  default = \"us-east-1\"
}
";

const MAIN_TF_V2: &str = "\
terraform {
  required_version = \">= 1.5.0\"
}

resource \"aws_s3_bucket\" \"logs\" {
  bucket = \"app-logs-v2\"
}

variable \"region\" {
  type    = string
  default = \"us-east-1\"
}
";

#[test]
fn wasm_markdown_parses_list_nodes() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    let links = read_links(repo.path());
    assert!(links.contains("user.status"));
    assert!(links.contains("docs/billing.md"));
    assert!(links.contains("  list  "));
}

#[test]
fn append_inside_tracked_list_is_changed() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "docs/screen.md", SCREEN);
    commit_all(repo.path(), "init");

    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(repo.path(), "user.status", "docs/screen.md:3", "list");
    commit_all(repo.path(), "link");

    write(repo.path(), "docs/billing.md", BILLING_PENDING);

    let out = run_check_drift(repo.path(), &["check"]);
    assert!(out.contains("[user.status]"), "{out}");
    assert!(out.contains("docs/billing.md"), "{out}");
    assert!(out.contains("  changed"), "{out}");
    assert!(out.contains("docs/screen.md:"), "{out}");
    assert!(out.contains("  unchanged"), "{out}");
}

#[test]
fn sibling_outside_tracked_node_is_unmodified() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    commit_all(repo.path(), "link");

    write(repo.path(), "docs/billing.md", BILLING_EXTRA);

    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn different_tags_on_sibling_list_items() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(
        repo.path(),
        "user.status.active",
        "docs/billing.md:4",
        "list_item",
    );
    link_kind(
        repo.path(),
        "user.status.inactive",
        "docs/billing.md:5",
        "list_item",
    );
    commit_all(repo.path(), "link");

    write(repo.path(), "docs/billing.md", BILLING_INACTIVE_UPDATED);

    let out = run_check_drift(repo.path(), &["check"]);
    assert!(out.contains("[user.status.inactive]"), "{out}");
    assert!(!out.contains("[user.status.active]"), "{out}");
}

#[test]
fn check_base_all_and_peer_ranges() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "docs/screen.md", SCREEN);
    write(repo.path(), "src/domain/user.ts", USER_TS);
    commit_all(repo.path(), "init");

    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(repo.path(), "user.status", "docs/screen.md:3", "list");
    link_kind(
        repo.path(),
        "user.status",
        "src/domain/user.ts:1",
        "enum_declaration",
    );
    commit_all(repo.path(), "link");

    write(repo.path(), "docs/screen.md", SCREEN_PENDING);

    let default_out = run_check_drift(repo.path(), &["check"]);
    assert!(default_out.contains("[user.status]"), "{default_out}");
    assert!(default_out.contains("docs/screen.md"), "{default_out}");
    assert!(default_out.contains("  changed"), "{default_out}");
    assert!(default_out.contains("docs/billing.md:"), "{default_out}");
    assert!(default_out.contains("src/domain/user.ts:"), "{default_out}");
    assert!(default_out.contains("  unchanged"), "{default_out}");

    let base = String::from_utf8_lossy(
        &Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(repo.path())
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    git(repo.path(), &["checkout", "-b", "topic"]);
    let base_out = run_check_drift(repo.path(), &["check", "--base", &base]);
    assert!(base_out.contains("[user.status]"), "{base_out}");

    let all_out = run_check_drift(repo.path(), &["check", "--all"]);
    assert!(all_out.contains("[user.status]"), "{all_out}");
    assert!(
        all_out.contains("src/domain/user.ts:1-4") || all_out.contains("src/domain/user.ts:1-"),
        "{all_out}"
    );
}

#[test]
fn sync_rewrites_hash_after_edit() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "docs/screen.md", SCREEN);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(repo.path(), "user.status", "docs/screen.md:3", "list");
    commit_all(repo.path(), "link");

    let before = read_links(repo.path());
    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    let check_before = run_check_drift(repo.path(), &["check"]);
    assert!(check_before.contains("  changed"), "{check_before}");

    let sync_out = run_ok(repo.path(), &["sync"]);
    assert!(sync_out.contains("synced"), "{sync_out}");
    let after = read_links(repo.path());
    assert_ne!(before, after);

    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn sync_deleted_node_leaves_links_and_reports() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(
        repo.path(),
        "user.status.active",
        "docs/billing.md:4",
        "list_item",
    );
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());

    write(repo.path(), "docs/billing.md", BILLING_WITHOUT_ACTIVE);

    let output = run(repo.path(), &["sync"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("manual re-link")
            || stderr.contains("deleted")
            || stderr.contains("re-link"),
        "{stderr}"
    );
    let after = read_links(repo.path());
    assert_eq!(before, after, "links must stay uncorrupted");
}

#[test]
fn sync_moved_file_reports_manual_relink() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());

    fs::rename(
        repo.path().join("docs/billing.md"),
        repo.path().join("docs/billing-moved.md"),
    )
    .unwrap();

    let output = run(repo.path(), &["sync"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("manual re-link") || stderr.contains("deleted"),
        "{stderr}"
    );
    let after = read_links(repo.path());
    assert_eq!(before, after);
}

#[test]
fn lines_fallback_for_unsupported_extension() {
    let repo = init_repo();
    write(
        repo.path(),
        "notes/contract.txt",
        "alpha\nbravo\ncharlie\ndelta\n",
    );
    write(repo.path(), "docs/screen.md", SCREEN);
    commit_all(repo.path(), "init");

    run_ok(
        repo.path(),
        &[
            "link",
            "notes.block",
            "notes/contract.txt:2",
            "--lines",
            "2",
        ],
    );
    link_kind(repo.path(), "notes.block", "docs/screen.md:3", "list");
    let links = read_links(repo.path());
    assert!(links.contains("lines:2"), "{links}");
    commit_all(repo.path(), "link");

    write(
        repo.path(),
        "notes/contract.txt",
        "alpha\nbravo\nCHARLIE\ndelta\n",
    );
    let out = run_check_drift(repo.path(), &["check"]);
    assert!(out.contains("[notes.block]"), "{out}");
    assert!(out.contains("notes/contract.txt"), "{out}");
    assert!(out.contains("docs/screen.md:"), "{out}");

    run_ok(repo.path(), &["sync"]);
    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn links_file_is_sorted() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "src/domain/user.ts", USER_TS);
    commit_all(repo.path(), "init");
    link_kind(
        repo.path(),
        "user.status",
        "src/domain/user.ts:1",
        "enum_declaration",
    );
    link_kind(repo.path(), "billing.retry", "docs/billing.md:9", "list");
    let links = read_links(repo.path());
    let lines: Vec<_> = links.lines().collect();
    let mut sorted = lines.clone();
    sorted.sort();
    assert_eq!(lines, sorted);
    assert!(lines[0].starts_with("billing.retry"));
}

#[test]
fn wasm_terraform_link_check_and_sync() {
    let repo = init_repo();
    write(repo.path(), "infra/main.tf", MAIN_TF);
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");

    link_kind(repo.path(), "storage.logs", "infra/main.tf:5", "block");
    link_kind(repo.path(), "storage.logs", "docs/billing.md:5", "list");
    let links = read_links(repo.path());
    assert!(links.contains("infra/main.tf"), "{links}");
    assert!(links.contains("  block  "), "{links}");
    commit_all(repo.path(), "link");

    write(repo.path(), "infra/main.tf", MAIN_TF_V2);

    let check_before = run_check_drift(repo.path(), &["check"]);
    assert!(check_before.contains("[storage.logs]"), "{check_before}");
    assert!(check_before.contains("infra/main.tf"), "{check_before}");
    assert!(check_before.contains("  changed"), "{check_before}");
    assert!(check_before.contains("docs/billing.md:"), "{check_before}");

    let before = read_links(repo.path());
    let sync_out = run_ok(repo.path(), &["sync"]);
    assert!(sync_out.contains("synced"), "{sync_out}");
    let after = read_links(repo.path());
    assert_ne!(before, after);
    assert!(after.contains("  block  "), "{after}");

    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn wasm_typescript_enum_kind_is_raw_node_type() {
    let repo = init_repo();
    write(repo.path(), "src/domain/user.ts", USER_TS);
    commit_all(repo.path(), "init");
    link_kind(
        repo.path(),
        "user.status",
        "src/domain/user.ts:1",
        "enum_declaration",
    );
    let links = read_links(repo.path());
    assert!(links.contains("enum_declaration"), "{links}");
}

fn seed_show_repo() -> TempDir {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "docs/screen.md", SCREEN);
    write(repo.path(), "src/domain/user.ts", USER_TS);
    write(
        repo.path(),
        "notes/contract.txt",
        "alpha\nbravo\ncharlie\ndelta\n",
    );
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(
        repo.path(),
        "user.status",
        "src/domain/user.ts:1",
        "enum_declaration",
    );
    link_kind(repo.path(), "billing.retry", "docs/billing.md:9", "list");
    run_ok(
        repo.path(),
        &[
            "link",
            "notes.block",
            "notes/contract.txt:2",
            "--lines",
            "2",
        ],
    );
    link_kind(repo.path(), "notes.block", "docs/screen.md:3", "list");
    commit_all(repo.path(), "link");
    repo
}

#[test]
fn show_prints_every_tag_with_resolved_ranges() {
    let repo = seed_show_repo();
    let out = run_ok(repo.path(), &["show"]);
    assert_eq!(
        out,
        "\
[billing.retry]
  docs/billing.md:8-9  unchanged
[notes.block]
  docs/screen.md:3-4      unchanged
  notes/contract.txt:2-3  unchanged
[user.status]
  docs/billing.md:4-6     unchanged
  src/domain/user.ts:1-4  unchanged
"
    );
}

#[test]
fn show_empty_repo_prints_nothing() {
    let repo = init_repo();
    let out = run_ok(repo.path(), &["show"]);
    assert!(out.is_empty(), "{out}");
}

#[test]
fn show_tag_prints_unchanged_ranges_and_changed_anchor() {
    let repo = seed_show_repo();
    let clean = run_ok(repo.path(), &["show", "user.status"]);
    assert_eq!(
        clean,
        "\
[user.status]
  docs/billing.md:4-6     unchanged
  src/domain/user.ts:1-4  unchanged
"
    );

    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    let drifted = run_ok(repo.path(), &["show", "user.status"]);
    assert_eq!(
        drifted,
        "\
[user.status]
  docs/billing.md:4-7     changed
  src/domain/user.ts:1-4  unchanged
"
    );
}

#[test]
fn show_file_line_prints_peer_locations_for_enclosing_anchor() {
    let repo = seed_show_repo();
    let out = run_ok(repo.path(), &["show", "docs/billing.md:5"]);
    assert_eq!(
        out,
        "\
[user.status]
  docs/billing.md:4-6     unchanged
  src/domain/user.ts:1-4  unchanged
"
    );
}

#[test]
fn show_file_line_works_with_lines_fallback() {
    let repo = seed_show_repo();
    let out = run_ok(repo.path(), &["show", "notes/contract.txt:3"]);
    assert_eq!(
        out,
        "\
[notes.block]
  docs/screen.md:3-4      unchanged
  notes/contract.txt:2-3  unchanged
"
    );
}

#[test]
fn show_file_line_miss_is_an_error() {
    let repo = seed_show_repo();
    let output = run(repo.path(), &["show", "docs/billing.md:1"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no links match 'docs/billing.md:1'"),
        "{stderr}"
    );
}

#[test]
fn show_file_prints_every_tag_referencing_that_file() {
    let repo = seed_show_repo();
    let out = run_ok(repo.path(), &["show", "docs/billing.md"]);
    assert_eq!(
        out,
        "\
[billing.retry]
  docs/billing.md:8-9  unchanged
[user.status]
  docs/billing.md:4-6     unchanged
  src/domain/user.ts:1-4  unchanged
"
    );
}

#[test]
fn show_unknown_tag_is_an_error() {
    let repo = seed_show_repo();
    let output = run(repo.path(), &["show", "no.such.tag"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no links match 'no.such.tag'"), "{stderr}");
}

fn pending_list_item_hash() -> String {
    let repo = init_repo();
    write(
        repo.path(),
        "docs/billing.md",
        BILLING_PENDING_BEFORE_INACTIVE,
    );
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "tmp.pending", "docs/billing.md:5", "list_item");
    hash_for(
        &read_links(repo.path()),
        "tmp.pending",
        "docs/billing.md",
        "list_item",
    )
}

#[test]
fn sync_does_not_rebind_when_line_is_inserted_before_linked_item() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(
        repo.path(),
        "user.status.inactive",
        "docs/billing.md:5",
        "list_item",
    );
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());
    let original = hash_for(
        &before,
        "user.status.inactive",
        "docs/billing.md",
        "list_item",
    );
    let pending = pending_list_item_hash();
    assert_ne!(original, pending);

    write(
        repo.path(),
        "docs/billing.md",
        BILLING_PENDING_BEFORE_INACTIVE,
    );
    run_check_clean(repo.path(), &["check"]);

    let sync = run(repo.path(), &["sync"]);
    assert!(
        sync.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&sync.stdout),
        String::from_utf8_lossy(&sync.stderr)
    );
    let after = read_links(repo.path());
    assert_eq!(
        hash_for(
            &after,
            "user.status.inactive",
            "docs/billing.md",
            "list_item"
        ),
        original
    );
    assert!(!after.contains(&pending), "{after}");

    let shown = run_ok(repo.path(), &["show", "user.status.inactive"]);
    assert!(shown.contains("docs/billing.md:6"), "{shown}");
    assert!(!shown.contains("docs/billing.md:5 "), "{shown}");
}

#[test]
fn sync_does_not_rebind_when_inserted_line_precedes_edited_item() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(
        repo.path(),
        "user.status.inactive",
        "docs/billing.md:5",
        "list_item",
    );
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());
    let original = hash_for(
        &before,
        "user.status.inactive",
        "docs/billing.md",
        "list_item",
    );
    let pending = pending_list_item_hash();

    write(
        repo.path(),
        "docs/billing.md",
        BILLING_PENDING_AND_INACTIVE_UPDATED,
    );
    let check = run_check_drift(repo.path(), &["check"]);
    assert!(check.contains("[user.status.inactive]"), "{check}");

    let sync = run(repo.path(), &["sync"]);
    let after = read_links(repo.path());
    let current = hash_for(
        &after,
        "user.status.inactive",
        "docs/billing.md",
        "list_item",
    );
    assert_ne!(
        current, pending,
        "sync must not re-bind to the inserted sibling:\n{after}"
    );
    if sync.status.success() {
        assert_ne!(current, original, "{after}");
        let shown = run_ok(repo.path(), &["show", "user.status.inactive"]);
        assert!(
            shown.contains("docs/billing.md:6"),
            "updated anchor should stay on the edited item, got:\n{shown}"
        );
    } else {
        let stderr = String::from_utf8_lossy(&sync.stderr);
        assert!(
            stderr.contains("re-link") || stderr.contains("manual"),
            "{stderr}"
        );
        assert_eq!(after, before, "failed sync must leave links unchanged");
    }
}

#[test]
fn sync_does_not_rebind_lines_fallback_to_inserted_line() {
    let repo = init_repo();
    write(
        repo.path(),
        "notes/contract.txt",
        "alpha\nbravo\ncharlie\ndelta\n",
    );
    commit_all(repo.path(), "init");
    run_ok(
        repo.path(),
        &[
            "link",
            "notes.block",
            "notes/contract.txt:3",
            "--lines",
            "1",
        ],
    );
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());
    let original = hash_for(&before, "notes.block", "notes/contract.txt", "lines:1");

    write(
        repo.path(),
        "notes/contract.txt",
        "alpha\nbravo\nINSERTED\ncharlie\ndelta\n",
    );
    run_ok(repo.path(), &["sync"]);
    let after = read_links(repo.path());
    assert_eq!(
        hash_for(&after, "notes.block", "notes/contract.txt", "lines:1"),
        original
    );
    let shown = run_ok(repo.path(), &["show", "notes.block"]);
    assert!(shown.contains("notes/contract.txt:4"), "{shown}");

    write(
        repo.path(),
        "notes/contract.txt",
        "alpha\nbravo\nINSERTED\nCHARLIE\ndelta\n",
    );
    let sync = run(repo.path(), &["sync"]);
    let after_edit = read_links(repo.path());
    let current = hash_for(&after_edit, "notes.block", "notes/contract.txt", "lines:1");
    let inserted_hash = {
        let scratch = init_repo();
        write(scratch.path(), "notes/contract.txt", "INSERTED\n");
        commit_all(scratch.path(), "init");
        run_ok(
            scratch.path(),
            &[
                "link",
                "tmp.inserted",
                "notes/contract.txt:1",
                "--lines",
                "1",
            ],
        );
        hash_for(
            &read_links(scratch.path()),
            "tmp.inserted",
            "notes/contract.txt",
            "lines:1",
        )
    };
    assert_ne!(current, inserted_hash, "{after_edit}");
    if !sync.status.success() {
        assert_eq!(after_edit, after);
    }
}

#[test]
fn check_detects_untracked_linked_file() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");

    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n",
    );
    link_kind(repo.path(), "draft.status", "docs/draft.md:3", "list");

    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n- pending\n",
    );
    let out = run_check_drift(repo.path(), &["check"]);
    assert!(out.contains("[draft.status]"), "{out}");
    assert!(out.contains("docs/draft.md"), "{out}");
    assert!(out.contains("  changed"), "{out}");
}

#[test]
fn sync_specific_tag_leaves_other_drifted_tags() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "docs/screen.md", SCREEN);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(repo.path(), "screen.status", "docs/screen.md:3", "list");
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());
    let screen_hash = hash_for(&before, "screen.status", "docs/screen.md", "list");

    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    write(repo.path(), "docs/screen.md", SCREEN_PENDING);

    let sync_out = run_ok(repo.path(), &["sync", "user.status"]);
    assert!(sync_out.contains("synced"), "{sync_out}");
    let after = read_links(repo.path());
    assert_eq!(
        hash_for(&after, "screen.status", "docs/screen.md", "list"),
        screen_hash
    );
    assert_ne!(
        hash_for(&after, "user.status", "docs/billing.md", "list"),
        hash_for(&before, "user.status", "docs/billing.md", "list")
    );

    let check = run_check_drift(repo.path(), &["check"]);
    assert!(check.contains("[screen.status]"), "{check}");
    assert!(!check.contains("[user.status]"), "{check}");
}

#[test]
fn sync_unknown_tag_errors_without_writing_links() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    commit_all(repo.path(), "link");
    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    let before = read_links(repo.path());

    let output = run(repo.path(), &["sync", "no.such.tag"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown tag"), "{stderr}");
    assert_eq!(read_links(repo.path()), before);
}

#[test]
fn unlink_tag_file_and_line_forms() {
    let repo = seed_show_repo();
    let before = read_links(repo.path());
    assert!(before.contains("user.status"));
    assert!(before.contains("billing.retry"));

    let out = run_ok(repo.path(), &["unlink", "user.status", "docs/billing.md:5"]);
    assert!(out.contains("unlinked 1 link(s)"), "{out}");
    let after_line = read_links(repo.path());
    assert!(
        !after_line.contains("user.status  docs/billing.md"),
        "{after_line}"
    );
    assert!(
        after_line.contains("user.status  src/domain/user.ts"),
        "{after_line}"
    );
    assert!(after_line.contains("billing.retry"), "{after_line}");

    let out = run_ok(repo.path(), &["unlink", "notes.block", "docs/screen.md"]);
    assert!(out.contains("unlinked 1 link(s)"), "{out}");
    let after_file = read_links(repo.path());
    assert!(
        !after_file.contains("notes.block  docs/screen.md"),
        "{after_file}"
    );
    assert!(
        after_file.contains("notes.block  notes/contract.txt"),
        "{after_file}"
    );

    let out = run_ok(repo.path(), &["unlink", "billing.retry"]);
    assert!(out.contains("unlinked 1 link(s)"), "{out}");
    let after_tag = read_links(repo.path());
    assert!(!after_tag.contains("billing.retry"), "{after_tag}");
}

#[test]
fn unlink_errors_when_nothing_matches_or_anchor_drifted() {
    let repo = seed_show_repo();
    let before = read_links(repo.path());

    let missing = run(repo.path(), &["unlink", "no.such.tag"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no links match"));
    assert_eq!(read_links(repo.path()), before);

    let miss_line = run(repo.path(), &["unlink", "user.status", "docs/billing.md:1"]);
    assert!(!miss_line.status.success());
    assert_eq!(read_links(repo.path()), before);

    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    let drifted = run(repo.path(), &["unlink", "user.status", "docs/billing.md:5"]);
    assert!(!drifted.status.success());
    let stderr = String::from_utf8_lossy(&drifted.stderr);
    assert!(
        stderr.contains("himo unlink user.status docs/billing.md"),
        "{stderr}"
    );
    assert_eq!(read_links(repo.path()), before);

    let out = run_ok(repo.path(), &["unlink", "user.status", "docs/billing.md"]);
    assert!(out.contains("unlinked 1 link(s)"), "{out}");
}

#[test]
fn unlink_file_works_after_file_deleted() {
    let repo = seed_show_repo();
    fs::remove_file(repo.path().join("docs/screen.md")).unwrap();
    let out = run_ok(repo.path(), &["unlink", "notes.block", "docs/screen.md"]);
    assert!(out.contains("unlinked 1 link(s)"), "{out}");
    let after = read_links(repo.path());
    assert!(!after.contains("docs/screen.md"), "{after}");
}

#[test]
fn link_rejects_invalid_tags_without_writing_links() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");

    for tag in ["bad tag", "#hidden", ""] {
        let output = run(
            repo.path(),
            &["link", tag, "docs/billing.md:5", "--kind", "list"],
        );
        assert!(
            !output.status.success(),
            "tag {tag:?} should be rejected\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !repo.path().join("links").exists() || read_links(repo.path()).trim().is_empty(),
            "invalid tag must not write links"
        );
    }

    let spaced = run(
        repo.path(),
        &["link", "bad tag", "docs/billing.md:5", "--kind", "list"],
    );
    assert!(String::from_utf8_lossy(&spaced.stderr).contains("whitespace"));
    let hashed = run(
        repo.path(),
        &["link", "#hidden", "docs/billing.md:5", "--kind", "list"],
    );
    assert!(String::from_utf8_lossy(&hashed.stderr).contains('#'));
}

const TABLE: &str = "\
# Spec

| Name | Value |
| --- | --- |
| foo | bar |
";

const TABLE_PADDED: &str = "\
# Spec

| Name     | Value  |
| -------- | ------ |
| foo      | bar    |
";

const TABLE_CELL_EDIT: &str = "\
# Spec

| Name | Value |
| --- | --- |
| foo | baz |
";

const TABLE_ALIGN: &str = "\
# Spec

| Name | Value |
| --- | :--- |
| foo | bar |
";

const TABLE_EXTRA_ROW: &str = "\
# Spec

| Name | Value |
| --- | --- |
| foo | bar |
| baz | qux |
";

const TABLE_EXTRA_COL: &str = "\
# Spec

| Name | Value | Extra |
| --- | --- | --- |
| foo | bar | qux |
";

const LONG_LIST: &str = "\
# Long

- 01
- 02
- 03
- 04
- 05
- 06
- 07
- 08
- 09
- 10
- 11
- 12
- 13
";

const LONG_LIST_EDIT: &str = "\
# Long

- 01
- 02
- 03
- 04
- 05
- 06
- 07
- 08
- 09
- 10
- 11
- 12
- 13-changed
";

#[test]
fn check_prints_mapped_line_numbers_for_changed_anchors() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "src/domain/user.ts", USER_TS);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(
        repo.path(),
        "user.status",
        "src/domain/user.ts:1",
        "enum_declaration",
    );
    commit_all(repo.path(), "link");

    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    let out = run_check_drift(repo.path(), &["check"]);
    assert_eq!(
        out,
        "\
[user.status]
  docs/billing.md:4-7     changed
  src/domain/user.ts:1-4  unchanged
"
    );
    assert!(
        !out.contains("before:") && !out.contains("after:"),
        "default check must stay a flat one-line-per-anchor list:\n{out}"
    );
}

#[test]
fn check_falls_back_when_changed_file_is_untracked_or_deleted() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n",
    );
    link_kind(repo.path(), "draft.status", "docs/draft.md:3", "list");
    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n- pending\n",
    );
    let untracked = run_check_drift(repo.path(), &["check"]);
    assert!(untracked.contains("docs/draft.md  changed"), "{untracked}");
    assert!(
        !untracked.contains("docs/draft.md:"),
        "untracked files cannot be mapped through HEAD:\n{untracked}"
    );

    let repo = seed_show_repo();
    fs::remove_file(repo.path().join("docs/billing.md")).unwrap();
    let deleted = run_check_drift(repo.path(), &["check"]);
    assert!(deleted.contains("docs/billing.md  changed"), "{deleted}");
    assert!(
        !deleted.contains("docs/billing.md:"),
        "deleted files cannot be mapped:\n{deleted}"
    );
}

#[test]
fn check_verbose_and_diff_print_before_after_snippets() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "src/domain/user.ts", USER_TS);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(
        repo.path(),
        "user.status",
        "src/domain/user.ts:1",
        "enum_declaration",
    );
    commit_all(repo.path(), "link");
    write(repo.path(), "docs/billing.md", BILLING_PENDING);

    let verbose = run_check_drift(repo.path(), &["check", "-v"]);
    let diff = run_check_drift(repo.path(), &["check", "--diff"]);
    assert_eq!(verbose, diff);
    assert!(verbose.contains("docs/billing.md:4-7"), "{verbose}");
    assert!(verbose.contains("    before:"), "{verbose}");
    assert!(verbose.contains("    after:"), "{verbose}");
    assert!(verbose.contains("- active"), "{verbose}");
    assert!(verbose.contains("- inactive"), "{verbose}");
    assert!(verbose.contains("- pending"), "{verbose}");
    assert!(
        verbose.contains("src/domain/user.ts:1-4  unchanged"),
        "{verbose}"
    );
    assert!(
        !verbose
            .lines()
            .any(|line| line.contains("unchanged") && line.contains("before:")),
        "{verbose}"
    );
}

#[test]
fn check_verbose_truncates_long_changed_nodes() {
    let repo = init_repo();
    write(repo.path(), "docs/long.md", LONG_LIST);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "long.list", "docs/long.md:3", "list");
    commit_all(repo.path(), "link");
    write(repo.path(), "docs/long.md", LONG_LIST_EDIT);

    let out = run_check_drift(repo.path(), &["check", "--diff"]);
    assert!(out.contains("    before:"), "{out}");
    assert!(out.contains("    after:"), "{out}");
    assert!(out.contains("truncated"), "{out}");
    assert!(out.contains("more lines"), "{out}");
}

#[test]
fn sync_untracked_file_with_unique_kind_rewrites_hash() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n",
    );
    link_kind(repo.path(), "draft.status", "docs/draft.md:3", "list");
    let before = read_links(repo.path());
    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n- pending\n",
    );

    let sync_out = run_ok(repo.path(), &["sync"]);
    assert!(sync_out.contains("synced"), "{sync_out}");
    let after = read_links(repo.path());
    assert_ne!(before, after);
    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn sync_untracked_file_with_multiple_kinds_requires_manual_relink() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n\n## Other\n\n- retry once\n- retry twice\n",
    );
    link_kind(repo.path(), "draft.status", "docs/draft.md:3", "list");
    let before = read_links(repo.path());
    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n- pending\n\n## Other\n\n- retry once\n- retry twice\n",
    );

    let output = run(repo.path(), &["sync"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not in HEAD"), "{stderr}");
    assert!(
        stderr.contains("not unique") || stderr.contains("matches"),
        "{stderr}"
    );
    assert!(stderr.contains("himo relink"), "{stderr}");
    assert!(stderr.contains("docs/draft.md:"), "{stderr}");
    assert!(
        stderr.contains("- active") || stderr.contains("- pending") || stderr.contains("- retry"),
        "{stderr}"
    );
    assert_eq!(read_links(repo.path()), before);
}

#[test]
fn sync_untracked_lines_fallback_requires_manual_relink() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(repo.path(), "notes/draft.txt", "alpha\nbravo\ncharlie\n");
    run_ok(
        repo.path(),
        &["link", "notes.block", "notes/draft.txt:2", "--lines", "2"],
    );
    let before = read_links(repo.path());
    write(repo.path(), "notes/draft.txt", "alpha\nbravo\nCHARLIE\n");

    let output = run(repo.path(), &["sync"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not in HEAD"), "{stderr}");
    assert_eq!(read_links(repo.path()), before);
}

#[test]
fn markdown_table_padding_does_not_change_hash() {
    let repo = init_repo();
    write(repo.path(), "docs/table.md", TABLE);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "spec.table", "docs/table.md:3", "pipe_table");
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());

    write(repo.path(), "docs/table.md", TABLE_PADDED);
    run_check_clean(repo.path(), &["check"]);
    run_ok(repo.path(), &["sync"]);
    assert_eq!(read_links(repo.path()), before);
}

#[test]
fn markdown_table_cell_row_column_and_alignment_edits_change_hash() {
    let repo = init_repo();
    write(repo.path(), "docs/table.md", TABLE);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "spec.table", "docs/table.md:3", "pipe_table");
    commit_all(repo.path(), "link");

    write(repo.path(), "docs/table.md", TABLE_CELL_EDIT);
    let cell = run_check_drift(repo.path(), &["check"]);
    assert!(cell.contains("docs/table.md:"), "{cell}");
    assert!(cell.contains("  changed"), "{cell}");

    write(repo.path(), "docs/table.md", TABLE_ALIGN);
    let align = run_check_drift(repo.path(), &["check"]);
    assert!(align.contains("  changed"), "{align}");

    write(repo.path(), "docs/table.md", TABLE_EXTRA_ROW);
    let row = run_check_drift(repo.path(), &["check"]);
    assert!(row.contains("  changed"), "{row}");

    write(repo.path(), "docs/table.md", TABLE_EXTRA_COL);
    let col = run_check_drift(repo.path(), &["check"]);
    assert!(col.contains("  changed"), "{col}");
}

const UNBORN_DRAFT: &str = "\
# Draft

- active
- inactive
";

const UNBORN_DRAFT_PENDING: &str = "\
# Draft

- active
- inactive
- pending
";

fn assert_unborn_head(repo: &Path) {
    let output = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(repo)
        .output()
        .expect("git rev-parse");
    assert!(
        !output.status.success(),
        "expected unborn HEAD in a 0-commit repo"
    );
}

fn exercise_unborn_linked_file(repo: &Path, file: &str) {
    link_kind(repo, "draft.status", &format!("{file}:3"), "list");
    run_check_clean(repo, &["check"]);

    write(repo, file, UNBORN_DRAFT_PENDING);
    let drifted = run_check_drift(repo, &["check"]);
    assert!(
        drifted.contains(&format!("{file}  changed")),
        "unborn HEAD should fall back to an unmapped changed line:\n{drifted}"
    );
    let verbose = run_check_drift(repo, &["check", "-v"]);
    assert!(
        verbose.contains(&format!("{file}  changed")),
        "check -v must work in a 0-commit repo:\n{verbose}"
    );

    let shown = run_ok(repo, &["show"]);
    assert!(shown.contains("[draft.status]"), "{shown}");
    assert!(shown.contains(file), "{shown}");

    let before = read_links(repo);
    let sync_out = run_ok(repo, &["sync"]);
    assert!(sync_out.contains("synced"), "{sync_out}");
    assert_ne!(read_links(repo), before);
    run_check_clean(repo, &["check"]);
}

#[test]
fn unborn_head_untracked_file_check_show_and_sync() {
    let repo = init_repo();
    assert_unborn_head(repo.path());
    write(repo.path(), "docs/draft.md", UNBORN_DRAFT);
    exercise_unborn_linked_file(repo.path(), "docs/draft.md");
}

#[test]
fn unborn_head_staged_file_check_show_and_sync() {
    let repo = init_repo();
    assert_unborn_head(repo.path());
    write(repo.path(), "docs/draft.md", UNBORN_DRAFT);
    git(repo.path(), &["add", "docs/draft.md"]);
    exercise_unborn_linked_file(repo.path(), "docs/draft.md");
}

#[test]
fn unborn_head_explicit_missing_base_still_errors() {
    let repo = init_repo();
    write(repo.path(), "docs/draft.md", UNBORN_DRAFT);
    link_kind(repo.path(), "draft.status", "docs/draft.md:3", "list");

    let output = run(repo.path(), &["check", "--base", "HEAD"]);
    assert!(
        !output.status.success(),
        "explicit --base HEAD must fail on an unborn branch\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("HEAD") || stderr.contains("git diff"),
        "{stderr}"
    );
}

const SPEC_UNIQUE: &str = "\
# Spec

## First
- unique-item

## Second
- other
";

const SPEC_DUPLICATED: &str = "\
# Spec

## First
- unique-item

## Second
- other

## Third
- unique-item

";

const NOTES_UNIQUE: &str = "alpha\nbravo\ncharlie\ndelta\n";
const NOTES_DUPLICATED: &str = "alpha\nbravo\ncharlie\nbravo\ndelta\n";

#[test]
fn ast_anchor_duplicated_in_same_file_is_ambiguous() {
    let repo = init_repo();
    write(repo.path(), "docs/spec.md", SPEC_UNIQUE);
    write(repo.path(), "docs/screen.md", SCREEN);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "spec.item", "docs/spec.md:4", "list_item");
    link_kind(repo.path(), "spec.item", "docs/screen.md:3", "list");
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());

    write(repo.path(), "docs/spec.md", SPEC_DUPLICATED);

    let check = run_check_drift(repo.path(), &["check"]);
    assert!(check.contains("[spec.item]"), "{check}");
    assert!(check.contains("docs/spec.md:4-5,10-11"), "{check}");
    assert!(check.contains("  ambiguous"), "{check}");
    assert!(check.contains("docs/screen.md:"), "{check}");
    assert!(check.contains("  unchanged"), "{check}");

    let verbose = run_check_drift(repo.path(), &["check", "-v"]);
    assert!(verbose.contains("ambiguous"), "{verbose}");
    assert!(
        !verbose.contains("    before:") && !verbose.contains("    after:"),
        "ambiguous anchors must not invent a before/after diff:\n{verbose}"
    );

    let shown = run_ok(repo.path(), &["show", "spec.item"]);
    assert!(shown.contains("ambiguous"), "{shown}");
    assert!(shown.contains("docs/spec.md:4-5,10-11"), "{shown}");

    let shown_line = run_ok(repo.path(), &["show", "docs/spec.md:10"]);
    assert!(shown_line.contains("[spec.item]"), "{shown_line}");
    assert!(shown_line.contains("ambiguous"), "{shown_line}");

    let sync = run(repo.path(), &["sync"]);
    assert!(!sync.status.success(), "sync must refuse a guessed rewrite");
    let stderr = String::from_utf8_lossy(&sync.stderr);
    assert!(stderr.contains("manual re-link"), "{stderr}");
    assert!(stderr.contains("matches 2 locations"), "{stderr}");
    assert!(
        stderr.contains("re-link `spec.item` on a wider unique node"),
        "{stderr}"
    );
    assert_eq!(read_links(repo.path()), before);

    let unlinked = run_ok(repo.path(), &["unlink", "spec.item", "docs/spec.md:10"]);
    assert!(unlinked.contains("unlinked 1 link(s)"), "{unlinked}");
    let after_unlink = read_links(repo.path());
    assert!(
        !after_unlink.contains("spec.item  docs/spec.md"),
        "{after_unlink}"
    );
    assert!(
        after_unlink.contains("spec.item  docs/screen.md"),
        "{after_unlink}"
    );
}

#[test]
fn lines_fallback_duplicated_in_same_file_is_ambiguous() {
    let repo = init_repo();
    write(repo.path(), "notes/contract.txt", NOTES_UNIQUE);
    write(repo.path(), "docs/screen.md", SCREEN);
    commit_all(repo.path(), "init");
    run_ok(
        repo.path(),
        &[
            "link",
            "notes.block",
            "notes/contract.txt:2",
            "--lines",
            "1",
        ],
    );
    link_kind(repo.path(), "notes.block", "docs/screen.md:3", "list");
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());

    write(repo.path(), "notes/contract.txt", NOTES_DUPLICATED);

    let check = run_check_drift(repo.path(), &["check"]);
    assert!(check.contains("[notes.block]"), "{check}");
    assert!(check.contains("notes/contract.txt:2,4"), "{check}");
    assert!(check.contains("  ambiguous"), "{check}");
    assert!(check.contains("docs/screen.md:"), "{check}");
    assert!(check.contains("  unchanged"), "{check}");

    let shown = run_ok(repo.path(), &["show", "notes.block"]);
    assert!(shown.contains("ambiguous"), "{shown}");
    assert!(shown.contains("notes/contract.txt:2,4"), "{shown}");

    let shown_line = run_ok(repo.path(), &["show", "notes/contract.txt:4"]);
    assert!(shown_line.contains("[notes.block]"), "{shown_line}");

    let sync = run(repo.path(), &["sync"]);
    assert!(!sync.status.success());
    let stderr = String::from_utf8_lossy(&sync.stderr);
    assert!(stderr.contains("manual re-link"), "{stderr}");
    assert!(stderr.contains("matches 2 locations"), "{stderr}");
    assert!(
        stderr.contains("re-link `notes.block` on a wider unique node"),
        "{stderr}"
    );
    assert_eq!(read_links(repo.path()), before);

    let unlinked = run_ok(
        repo.path(),
        &["unlink", "notes.block", "notes/contract.txt:4"],
    );
    assert!(unlinked.contains("unlinked 1 link(s)"), "{unlinked}");
}

const UNCOMMITTED_ROWS: &str = "\
# Status

- row-a
- row-b
- row-c
";

const UNCOMMITTED_ROWS_EDIT: &str = "\
# Status

- row-a
- row-b-edited
- row-c
";

const UNCOMMITTED_TABLE: &str = "\
# Spec

| Name | Value |
| --- | --- |
| foo | bar |
| baz | qux |
| aa | bb |
";

const UNCOMMITTED_TABLE_EDIT: &str = "\
# Spec

| Name | Value |
| --- | --- |
| foo | bar |
| baz | edited |
| aa | bb |
";

#[test]
fn sync_uncommitted_list_rows_excludes_claimed_unchanged_siblings() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(repo.path(), "docs/rows.md", UNCOMMITTED_ROWS);
    link_kind(repo.path(), "row.a", "docs/rows.md:3", "list_item");
    link_kind(repo.path(), "row.b", "docs/rows.md:4", "list_item");
    link_kind(repo.path(), "row.c", "docs/rows.md:5", "list_item");
    let before = read_links(repo.path());
    let hash_a = hash_for(&before, "row.a", "docs/rows.md", "list_item");
    let hash_c = hash_for(&before, "row.c", "docs/rows.md", "list_item");

    write(repo.path(), "docs/rows.md", UNCOMMITTED_ROWS_EDIT);
    let sync_out = run_ok(repo.path(), &["sync"]);
    assert!(sync_out.contains("synced 1 link(s)"), "{sync_out}");
    let after = read_links(repo.path());
    assert_eq!(
        hash_for(&after, "row.a", "docs/rows.md", "list_item"),
        hash_a
    );
    assert_eq!(
        hash_for(&after, "row.c", "docs/rows.md", "list_item"),
        hash_c
    );
    assert_ne!(
        hash_for(&after, "row.b", "docs/rows.md", "list_item"),
        hash_for(&before, "row.b", "docs/rows.md", "list_item")
    );
    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn sync_uncommitted_table_rows_excludes_claimed_unchanged_siblings() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(repo.path(), "docs/table.md", UNCOMMITTED_TABLE);
    link_kind(repo.path(), "cell.foo", "docs/table.md:5", "pipe_table_row");
    link_kind(repo.path(), "cell.baz", "docs/table.md:6", "pipe_table_row");
    link_kind(repo.path(), "cell.aa", "docs/table.md:7", "pipe_table_row");
    let before = read_links(repo.path());

    write(repo.path(), "docs/table.md", UNCOMMITTED_TABLE_EDIT);
    let sync_out = run_ok(repo.path(), &["sync"]);
    assert!(sync_out.contains("synced 1 link(s)"), "{sync_out}");
    let after = read_links(repo.path());
    assert_eq!(
        hash_for(&after, "cell.foo", "docs/table.md", "pipe_table_row"),
        hash_for(&before, "cell.foo", "docs/table.md", "pipe_table_row")
    );
    assert_ne!(
        hash_for(&after, "cell.baz", "docs/table.md", "pipe_table_row"),
        hash_for(&before, "cell.baz", "docs/table.md", "pipe_table_row")
    );
    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn sync_uncommitted_multiple_unclaimed_candidates_prints_relink_hints() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n\n## Other\n\n- retry once\n- retry twice\n",
    );
    link_kind(repo.path(), "draft.status", "docs/draft.md:3", "list");
    let before = read_links(repo.path());
    write(
        repo.path(),
        "docs/draft.md",
        "# Draft\n\n- active\n- inactive\n- pending\n\n## Other\n\n- retry once\n- retry twice\n",
    );

    let output = run(repo.path(), &["sync"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("himo relink draft.status docs/draft.md:<line>"),
        "{stderr}"
    );
    assert!(
        stderr.contains("docs/draft.md:3-5") || stderr.contains("docs/draft.md:3-"),
        "{stderr}"
    );
    assert!(
        stderr.contains("- pending") || stderr.contains("- active"),
        "{stderr}"
    );
    assert!(stderr.contains("- retry once"), "{stderr}");
    assert_eq!(read_links(repo.path()), before);
}

#[test]
fn relink_inherits_node_kind_and_replaces_changed_record() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(repo.path(), "docs/rows.md", UNCOMMITTED_ROWS);
    link_kind(repo.path(), "row.b", "docs/rows.md:4", "list_item");
    write(repo.path(), "docs/rows.md", UNCOMMITTED_ROWS_EDIT);
    let before = read_links(repo.path());

    let out = run_ok(repo.path(), &["relink", "row.b", "docs/rows.md:4"]);
    assert!(
        out.contains("relinked row.b  docs/rows.md  list_item"),
        "{out}"
    );
    let after = read_links(repo.path());
    assert_ne!(before, after);
    assert_eq!(after.lines().count(), 1, "{after}");
    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn relink_errors_when_no_existing_record() {
    let repo = init_repo();
    write(repo.path(), "docs/rows.md", UNCOMMITTED_ROWS);
    let output = run(repo.path(), &["relink", "row.b", "docs/rows.md:4"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("himo link"), "{stderr}");
}

#[test]
fn check_verbose_uncommitted_file_prints_unclaimed_candidates() {
    let repo = init_repo();
    write(repo.path(), "README.md", "seed\n");
    commit_all(repo.path(), "init");
    write(repo.path(), "docs/rows.md", UNCOMMITTED_ROWS);
    link_kind(repo.path(), "row.a", "docs/rows.md:3", "list_item");
    link_kind(repo.path(), "row.b", "docs/rows.md:4", "list_item");
    link_kind(repo.path(), "row.c", "docs/rows.md:5", "list_item");
    write(repo.path(), "docs/rows.md", UNCOMMITTED_ROWS_EDIT);

    let verbose = run_check_drift(repo.path(), &["check", "-v"]);
    assert!(verbose.contains("docs/rows.md  changed"), "{verbose}");
    assert!(verbose.contains("    candidates:"), "{verbose}");
    assert!(verbose.contains("docs/rows.md:4"), "{verbose}");
    assert!(verbose.contains("- row-b-edited"), "{verbose}");
    assert!(
        !verbose.contains("- row-a") && !verbose.contains("- row-c"),
        "claimed unchanged rows must be omitted from candidates:\n{verbose}"
    );

    let default = run_check_drift(repo.path(), &["check"]);
    assert!(
        !default.contains("candidates:"),
        "default check must stay a flat list:\n{default}"
    );
}

const GO_CONSTS: &str = "\
package websocket

const (
	TypeScheduledGame = \"scheduled_game\"
	TypeChat          = \"chat\"
	TypePing          = \"ping\"
)
";

const YAML_DOC: &str = "\
alpha: same
beta: same
gamma: same
";

#[test]
fn staged_git_mv_is_caught_by_check_and_followed_by_sync() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "docs/screen.md", SCREEN);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(repo.path(), "user.status", "docs/screen.md:3", "list");
    commit_all(repo.path(), "link");

    git(
        repo.path(),
        &["mv", "docs/billing.md", "docs/billing-renamed.md"],
    );

    let out = run_check_drift(repo.path(), &["check"]);
    assert!(out.contains("[user.status]"), "{out}");
    assert!(out.contains("docs/billing.md"), "{out}");
    assert!(
        out.contains("changed (renamed to docs/billing-renamed.md)"),
        "{out}"
    );
    assert!(out.contains("docs/screen.md:"), "{out}");
    assert!(out.contains("  unchanged"), "{out}");

    let sync_out = run_ok(repo.path(), &["sync"]);
    assert!(sync_out.contains("synced"), "{sync_out}");
    let links = read_links(repo.path());
    assert!(
        links.contains("user.status  docs/billing-renamed.md  list  "),
        "{links}"
    );
    assert!(!links.contains("user.status  docs/billing.md  "), "{links}");

    run_check_clean(repo.path(), &["check"]);
}

#[test]
fn committed_git_mv_is_caught_and_synced() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    commit_all(repo.path(), "link");

    git(
        repo.path(),
        &["mv", "docs/billing.md", "docs/billing-renamed.md"],
    );
    commit_all(repo.path(), "rename");

    let out = run_check_drift(repo.path(), &["check"]);
    assert!(out.contains("docs/billing.md"), "{out}");
    assert!(
        out.contains("changed (renamed to docs/billing-renamed.md)"),
        "{out}"
    );

    run_ok(repo.path(), &["sync"]);
    let links = read_links(repo.path());
    assert!(
        links.contains("user.status  docs/billing-renamed.md  list  "),
        "{links}"
    );
    run_check_clean(repo.path(), &["check", "--all"]);
}

#[test]
fn committed_edit_check_all_verbose_keeps_lines_and_snippets() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "src/domain/user.ts", USER_TS);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(
        repo.path(),
        "user.status",
        "src/domain/user.ts:1",
        "enum_declaration",
    );
    commit_all(repo.path(), "link");

    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    commit_all(repo.path(), "edit");

    let default_plain = run_check_drift(repo.path(), &["check"]);
    assert!(
        default_plain.contains("docs/billing.md:4-7"),
        "{default_plain}"
    );
    assert!(default_plain.contains("  changed"), "{default_plain}");

    let default_verbose = run_check_drift(repo.path(), &["check", "-v"]);
    assert!(
        default_verbose.contains("docs/billing.md:4-7"),
        "{default_verbose}"
    );
    assert!(default_verbose.contains("    before:"), "{default_verbose}");
    assert!(default_verbose.contains("    after:"), "{default_verbose}");
    assert!(
        !default_verbose.contains("all unchanged"),
        "committed drift must not print a clean summary:\n{default_verbose}"
    );

    let plain = run_check_drift(repo.path(), &["check", "--all"]);
    assert!(plain.contains("docs/billing.md:4-7"), "{plain}");
    assert!(plain.contains("  changed"), "{plain}");
    assert!(
        !plain.contains("before:") && !plain.contains("after:"),
        "{plain}"
    );

    let verbose = run_check_drift(repo.path(), &["check", "--all", "-v"]);
    assert!(verbose.contains("docs/billing.md:4-7"), "{verbose}");
    assert!(verbose.contains("  changed"), "{verbose}");
    assert!(verbose.contains("    before:"), "{verbose}");
    assert!(verbose.contains("    after:"), "{verbose}");
    assert!(verbose.contains("- active"), "{verbose}");
    assert!(verbose.contains("- inactive"), "{verbose}");
    assert!(verbose.contains("- pending"), "{verbose}");
    assert!(
        verbose.contains("src/domain/user.ts:1-4  unchanged"),
        "{verbose}"
    );
}

#[test]
fn unlink_line_refuses_nested_and_enclosing_anchors_without_kind() {
    let repo = init_repo();
    write(repo.path(), "src/message_types.go", GO_CONSTS);
    commit_all(repo.path(), "init");
    link_kind(
        repo.path(),
        "ws.types",
        "src/message_types.go:4",
        "const_spec",
    );
    link_kind(
        repo.path(),
        "ws.types",
        "src/message_types.go:3",
        "const_declaration",
    );
    commit_all(repo.path(), "link");
    let before = read_links(repo.path());

    let output = run(
        repo.path(),
        &["unlink", "ws.types", "src/message_types.go:4"],
    );
    assert!(!output.status.success(), "expected unlink to refuse");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("multiple `ws.types` links cover"),
        "{stderr}"
    );
    assert!(stderr.contains("const_spec"), "{stderr}");
    assert!(stderr.contains("const_declaration"), "{stderr}");
    assert!(stderr.contains("--kind"), "{stderr}");
    assert!(stderr.contains("src/message_types.go"), "{stderr}");
    assert_eq!(read_links(repo.path()), before);

    let out = run_ok(
        repo.path(),
        &[
            "unlink",
            "ws.types",
            "src/message_types.go:4",
            "--kind",
            "const_spec",
        ],
    );
    assert!(out.contains("unlinked 1 link(s)"), "{out}");
    let after = read_links(repo.path());
    assert!(!after.contains("  const_spec  "), "{after}");
    assert!(after.contains("  const_declaration  "), "{after}");
}

#[test]
fn non_tty_link_candidates_are_deduped_and_labeled() {
    let repo = init_repo();
    write(repo.path(), "docs/async.yaml", YAML_DOC);
    commit_all(repo.path(), "init");

    let output = run(repo.path(), &["link", "dup.alpha", "docs/async.yaml:1"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("stdin is not a TTY"), "{stderr}");
    assert!(
        stderr.contains("[unique]") || stderr.contains("matches]"),
        "{stderr}"
    );
    assert!(
        stderr.contains("[unique]")
            && (stderr.contains("matches]") || stderr.contains("[unique via scope ")),
        "expected unique labels and either colliding or auto-scoped candidates:\n{stderr}"
    );

    let candidate_lines: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains('[') && line.contains(':'))
        .collect();
    assert!(
        !candidate_lines.is_empty(),
        "expected candidate lines:\n{stderr}"
    );
    let mut seen = std::collections::BTreeSet::new();
    for line in &candidate_lines {
        let key = line.split('[').next().unwrap().trim().to_string();
        assert!(
            seen.insert(key.clone()),
            "duplicate candidate `{key}` in:\n{stderr}"
        );
    }
    assert!(
        candidate_lines.iter().any(|line| line.contains("[unique]")),
        "{stderr}"
    );
}

#[test]
fn check_verbose_clean_run_prints_summary_plain_check_stays_silent() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "src/domain/user.ts", USER_TS);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(
        repo.path(),
        "user.status",
        "src/domain/user.ts:1",
        "enum_declaration",
    );
    commit_all(repo.path(), "link");

    run_check_clean(repo.path(), &["check"]);
    run_check_clean(repo.path(), &["check", "--all"]);

    let verbose = run(repo.path(), &["check", "-v"]);
    assert_eq!(verbose.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&verbose.stdout);
    assert_eq!(
        stdout.trim(),
        "checked 2 anchor(s) across 1 tag(s): all unchanged"
    );
    assert!(verbose.stderr.is_empty());

    let all_verbose = run(repo.path(), &["check", "--all", "--diff"]);
    assert_eq!(all_verbose.status.code(), Some(0));
    let all_stdout = String::from_utf8_lossy(&all_verbose.stdout);
    assert_eq!(
        all_stdout.trim(),
        "checked 2 anchor(s) across 1 tag(s): all unchanged"
    );
}

#[test]
fn update_is_an_unknown_subcommand() {
    let repo = init_repo();
    let output = run(repo.path(), &["update"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unrecognized subcommand") || stderr.contains("unexpected argument"),
        "{stderr}"
    );
    assert!(stderr.contains("update"), "{stderr}");
}

#[test]
fn upgrade_help_and_offline_check_stay_local() {
    let repo = init_repo();
    let help = run_ok(repo.path(), &["upgrade", "--help"]);
    assert!(help.contains("--check"), "{help}");
    let output = run(repo.path(), &["upgrade", "--check"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("HIMO_OFFLINE"), "{stderr}");
}

const DUP_TIMEOUT_TF: &str = "\
resource \"aws_instance\" \"staging\" {
  timeout = \"3600s\"
}

resource \"aws_instance\" \"prod\" {
  timeout = \"3600s\"
}
";

const DUP_TIMEOUT_TF_STAGING_EDIT: &str = "\
resource \"aws_instance\" \"staging\" {
  timeout = \"1800s\"
}

resource \"aws_instance\" \"prod\" {
  timeout = \"3600s\"
}
";

const IDENTICAL_TIMEOUT_TF: &str = "\
resource \"aws_instance\" \"same\" {
  timeout = \"3600s\"
}

resource \"aws_instance\" \"same\" {
  timeout = \"3600s\"
}
";

#[test]
fn scoped_duplicate_leaves_link_check_sync_and_unlink() {
    let repo = init_repo();
    write(repo.path(), "infra/main.tf", DUP_TIMEOUT_TF);
    commit_all(repo.path(), "init");

    let candidates = run(repo.path(), &["link", "tf.staging", "infra/main.tf:2"]);
    assert!(!candidates.status.success());
    let stderr = String::from_utf8_lossy(&candidates.stderr);
    assert!(
        stderr.contains("[unique via scope block]"),
        "non-unique attribute should advertise auto-scope:\n{stderr}"
    );

    let staging = run_ok(
        repo.path(),
        &[
            "link",
            "tf.staging",
            "infra/main.tf:2",
            "--kind",
            "attribute",
        ],
    );
    assert!(staging.contains("linked tf.staging"), "{staging}");
    assert!(staging.contains("  block:"), "{staging}");
    let prod = run_ok(
        repo.path(),
        &["link", "tf.prod", "infra/main.tf:6", "--kind", "attribute"],
    );
    assert!(prod.contains("  block:"), "{prod}");
    commit_all(repo.path(), "link");

    let links = read_links(repo.path());
    let scoped_lines: Vec<_> = links
        .lines()
        .filter(|line| line.split_whitespace().count() == 5)
        .collect();
    assert_eq!(scoped_lines.len(), 2, "{links}");
    let mut sorted = scoped_lines.clone();
    sorted.sort();
    assert_eq!(scoped_lines, sorted, "{links}");

    let shown = run_ok(repo.path(), &["show"]);
    assert!(shown.contains("[tf.staging]"), "{shown}");
    assert!(shown.contains("[tf.prod]"), "{shown}");
    assert!(shown.contains("unchanged"), "{shown}");
    run_check_clean(repo.path(), &["check", "--all"]);

    write(repo.path(), "infra/main.tf", DUP_TIMEOUT_TF_STAGING_EDIT);
    let check = run_check_drift(repo.path(), &["check"]);
    assert!(check.contains("[tf.staging]"), "{check}");
    assert!(check.contains("  changed"), "{check}");
    assert!(
        !check.contains("[tf.prod]"),
        "editing one scoped leaf must not mark the other tag:\n{check}"
    );

    let verbose = run_check_drift(repo.path(), &["check", "-v"]);
    assert!(verbose.contains("timeout = \"3600s\""), "{verbose}");
    assert!(verbose.contains("timeout = \"1800s\""), "{verbose}");

    let shown_after = run_ok(repo.path(), &["show", "tf.staging"]);
    assert!(shown_after.contains("changed"), "{shown_after}");
    let shown_prod = run_ok(repo.path(), &["show", "tf.prod"]);
    assert!(shown_prod.contains("unchanged"), "{shown_prod}");

    let before = read_links(repo.path());
    let sync_out = run_ok(repo.path(), &["sync"]);
    assert!(sync_out.contains("synced 1 link(s)"), "{sync_out}");
    let after = read_links(repo.path());
    assert_ne!(before, after);
    assert!(
        after.contains("tf.prod  infra/main.tf  attribute  "),
        "{after}"
    );
    run_check_clean(repo.path(), &["check", "--all"]);

    let unlinked = run_ok(repo.path(), &["unlink", "tf.staging", "infra/main.tf:2"]);
    assert!(unlinked.contains("unlinked 1 link(s)"), "{unlinked}");
    let remaining = read_links(repo.path());
    assert!(!remaining.contains("tf.staging"), "{remaining}");
    assert!(remaining.contains("tf.prod"), "{remaining}");
}

#[test]
fn explicit_scope_flag_and_invalid_scope_errors() {
    let repo = init_repo();
    write(repo.path(), "infra/main.tf", DUP_TIMEOUT_TF);
    write(repo.path(), "infra/dup.tf", IDENTICAL_TIMEOUT_TF);
    commit_all(repo.path(), "init");

    let linked = run_ok(
        repo.path(),
        &[
            "link",
            "tf.staging",
            "infra/main.tf:2",
            "--kind",
            "attribute",
            "--scope",
            "block",
        ],
    );
    assert!(linked.contains("  block:"), "{linked}");

    let missing = run(
        repo.path(),
        &[
            "link",
            "tf.prod",
            "infra/main.tf:6",
            "--kind",
            "attribute",
            "--scope",
            "no_such_kind",
        ],
    );
    assert!(!missing.status.success());
    let missing_err = String::from_utf8_lossy(&missing.stderr);
    assert!(
        missing_err.contains("no enclosing `no_such_kind`"),
        "{missing_err}"
    );

    let ambiguous = run(
        repo.path(),
        &[
            "link",
            "tf.prod",
            "infra/main.tf:6",
            "--kind",
            "attribute",
            "--scope",
            "body",
        ],
    );
    assert!(!ambiguous.status.success());
    let ambiguous_err = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(ambiguous_err.contains("not unique"), "{ambiguous_err}");

    let no_scope = run(
        repo.path(),
        &["link", "tf.dup", "infra/dup.tf:2", "--kind", "attribute"],
    );
    assert!(!no_scope.status.success());
    let no_scope_err = String::from_utf8_lossy(&no_scope.stderr);
    assert!(
        no_scope_err.contains("no unique enclosing scope"),
        "{no_scope_err}"
    );

    let relinked = run_ok(
        repo.path(),
        &[
            "relink",
            "tf.staging",
            "infra/main.tf:2",
            "--kind",
            "attribute",
            "--scope",
            "block",
        ],
    );
    assert!(relinked.contains("relinked tf.staging"), "{relinked}");
}

const BATCH_MD: &str = "\
# Spec

- alpha
- beta
";

const RUST_FNS: &str = "\
pub fn alpha() -> i32 { 1 }
pub fn beta() -> i32 { 2 }
";

const RUST_FNS_ADDED: &str = "\
pub fn alpha() -> i32 { 1 }
pub fn beta() -> i32 { 2 }
pub fn gamma() -> i32 { 3 }
";

const TS_FNS: &str = "\
export function alpha() { return 1; }
export function beta() { return 2; }
";

const TS_FNS_ADDED: &str = "\
export function alpha() { return 1; }
export function beta() { return 2; }
export function gamma() { return 3; }
";

const TABLE_TWO_ROWS: &str = "\
# Spec

| Name | Value |
| --- | --- |
| foo | bar |
| baz | qux |
";

const TABLE_THREE_ROWS: &str = "\
# Spec

| Name | Value |
| --- | --- |
| foo | bar |
| baz | qux |
| aa | bb |
";

#[test]
fn link_help_documents_batch_and_match() {
    let repo = init_repo();
    let help = run_ok(repo.path(), &["link", "--help"]);
    assert!(help.contains("--batch"), "{help}");
    assert!(help.contains("--match"), "{help}");
    assert!(help.contains("1-based match index"), "{help}");
    let unlinked = run_ok(repo.path(), &["unlinked", "--help"]);
    assert!(unlinked.contains("--kind"), "{unlinked}");
    let top = run_ok(repo.path(), &["--help"]);
    assert!(top.contains("unlinked"), "{top}");
}

#[test]
fn link_batch_file_and_stdin_skip_comments_and_autoscope() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "src/domain/user.ts", USER_TS);
    write(repo.path(), "infra/main.tf", DUP_TIMEOUT_TF);
    commit_all(repo.path(), "init");

    write(
        repo.path(),
        "batch.txt",
        "\
# bootstrap
user.status docs/billing.md:5 --kind list

user.status	src/domain/user.ts:1	enum_declaration
tf.staging infra/main.tf:2 --kind attribute
tf.prod\tinfra/main.tf:6\tattribute\tblock
",
    );
    let out = run_ok(repo.path(), &["link", "--batch", "batch.txt"]);
    assert!(
        out.contains("linked user.status  docs/billing.md  list  "),
        "{out}"
    );
    assert!(
        out.contains("linked user.status  src/domain/user.ts  enum_declaration  "),
        "{out}"
    );
    assert!(
        out.contains("linked tf.staging  infra/main.tf  attribute  "),
        "{out}"
    );
    assert!(out.contains("  block:"), "{out}");
    assert!(out.contains("linked 4 record(s)"), "{out}");

    let links = read_links(repo.path());
    let mut sorted: Vec<_> = links.lines().collect();
    sorted.sort();
    assert_eq!(links.lines().collect::<Vec<_>>(), sorted, "{links}");
    assert_eq!(
        links
            .lines()
            .filter(|line| line.split_whitespace().count() == 5)
            .count(),
        2,
        "{links}"
    );

    let repo_stdin = init_repo();
    write(repo_stdin.path(), "docs/billing.md", BILLING);
    commit_all(repo_stdin.path(), "init");
    let stdin_out = run_stdin(
        repo_stdin.path(),
        &["link", "--batch", "-"],
        "# from stdin\n\nuser.status docs/billing.md:4 --kind list_item\n",
    );
    assert!(
        stdin_out.status.success(),
        "stdin batch failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&stdin_out.stdout),
        String::from_utf8_lossy(&stdin_out.stderr)
    );
    let stdin_stdout = String::from_utf8_lossy(&stdin_out.stdout);
    assert!(
        stdin_stdout.contains("linked user.status  docs/billing.md  list_item  "),
        "{stdin_stdout}"
    );
    assert!(
        stdin_stdout.contains("linked 1 record(s)"),
        "{stdin_stdout}"
    );
}

#[test]
fn link_batch_is_atomic_and_reports_every_bad_line() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    let before = read_links(repo.path());

    write(
        repo.path(),
        "batch.txt",
        "\
user.status docs/billing.md:4 --kind list_item
# keep going
missing.tag docs/missing.md:1 --kind list
user.status docs/billing.md:5 --kind no_such_kind
",
    );
    let output = run(repo.path(), &["link", "--batch", "batch.txt"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("line 3:"), "{stderr}");
    assert!(stderr.contains("line 4:"), "{stderr}");
    assert!(
        stderr.contains("links` was not modified") || stderr.contains("`links` was not modified"),
        "{stderr}"
    );
    assert_eq!(read_links(repo.path()), before);
}

#[test]
fn link_match_shared_tag_template_and_kind() {
    let repo = init_repo();
    write(repo.path(), "docs/items.md", BATCH_MD);
    commit_all(repo.path(), "init");

    let shared = run_ok(
        repo.path(),
        &[
            "link",
            "spec.item",
            "docs/items.md",
            "--match",
            "- ",
            "--kind",
            "list_item",
        ],
    );
    assert!(
        shared.contains("linked spec.item  docs/items.md  list_item  "),
        "{shared}"
    );
    assert_eq!(
        shared
            .matches("linked spec.item  docs/items.md  list_item  ")
            .count(),
        2,
        "{shared}"
    );
    assert!(shared.contains("linked 2 record(s)"), "{shared}");

    let repo_n = init_repo();
    write(repo_n.path(), "docs/items.md", BATCH_MD);
    commit_all(repo_n.path(), "init");
    let templated = run_ok(
        repo_n.path(),
        &[
            "link",
            "spec.item.{n}",
            "docs/items.md",
            "--match",
            "- ",
            "--kind",
            "list_item",
        ],
    );
    assert!(
        templated.contains("linked spec.item.1  docs/items.md  list_item  "),
        "{templated}"
    );
    assert!(
        templated.contains("linked spec.item.2  docs/items.md  list_item  "),
        "{templated}"
    );

    let repo_auto = init_repo();
    write(repo_auto.path(), "docs/items.md", BATCH_MD);
    commit_all(repo_auto.path(), "init");
    let auto = run_ok(
        repo_auto.path(),
        &["link", "spec.auto", "docs/items.md", "--match", "alpha"],
    );
    assert!(auto.contains("linked spec.auto  docs/items.md  "), "{auto}");
    assert!(auto.contains("linked 1 record(s)"), "{auto}");
}

#[test]
fn unlinked_infers_kinds_and_stays_silent_when_complete() {
    let repo = init_repo();
    write(repo.path(), "docs/items.md", BATCH_MD);
    write(repo.path(), "docs/table.md", TABLE_TWO_ROWS);
    write(repo.path(), "src/lib.rs", RUST_FNS);
    write(repo.path(), "src/user.ts", TS_FNS);
    commit_all(repo.path(), "init");

    let missing_kind = run(repo.path(), &["unlinked", "docs/items.md"]);
    assert!(!missing_kind.status.success());
    let missing_err = String::from_utf8_lossy(&missing_kind.stderr);
    assert!(missing_err.contains("--kind"), "{missing_err}");
    assert!(missing_err.contains("list_item"), "{missing_err}");

    link_kind(repo.path(), "item.alpha", "docs/items.md:3", "list_item");
    link_kind(repo.path(), "item.beta", "docs/items.md:4", "list_item");
    link_kind(repo.path(), "row.foo", "docs/table.md:5", "pipe_table_row");
    link_kind(repo.path(), "row.baz", "docs/table.md:6", "pipe_table_row");
    link_kind(repo.path(), "fn.alpha", "src/lib.rs:1", "function_item");
    link_kind(repo.path(), "fn.beta", "src/lib.rs:2", "function_item");
    link_kind(
        repo.path(),
        "ts.alpha",
        "src/user.ts:1",
        "function_declaration",
    );
    link_kind(
        repo.path(),
        "ts.beta",
        "src/user.ts:2",
        "function_declaration",
    );

    for file in [
        "docs/items.md",
        "docs/table.md",
        "src/lib.rs",
        "src/user.ts",
    ] {
        let clean = run(repo.path(), &["unlinked", file]);
        assert!(
            clean.status.success(),
            "unlinked {file} failed: {}",
            String::from_utf8_lossy(&clean.stderr)
        );
        assert!(
            clean.stdout.is_empty(),
            "expected silent unlinked for {file}, got:\n{}",
            String::from_utf8_lossy(&clean.stdout)
        );
    }

    write(
        repo.path(),
        "docs/items.md",
        "\
# Spec

- alpha
- beta
- gamma
",
    );
    write(repo.path(), "docs/table.md", TABLE_THREE_ROWS);
    write(repo.path(), "src/lib.rs", RUST_FNS_ADDED);
    write(repo.path(), "src/user.ts", TS_FNS_ADDED);

    let items = run_ok(repo.path(), &["unlinked", "docs/items.md"]);
    assert!(items.contains("docs/items.md:"), "{items}");
    assert!(items.contains("list_item"), "{items}");
    assert!(items.contains("gamma"), "{items}");

    let table = run_ok(repo.path(), &["unlinked", "docs/table.md"]);
    assert!(table.contains("pipe_table_row"), "{table}");
    assert!(table.contains("aa"), "{table}");

    let rust = run_ok(repo.path(), &["unlinked", "src/lib.rs"]);
    assert!(rust.contains("function_item"), "{rust}");
    assert!(rust.contains("gamma"), "{rust}");

    let ts = run_ok(repo.path(), &["unlinked", "src/user.ts"]);
    assert!(ts.contains("function_declaration"), "{ts}");
    assert!(ts.contains("gamma"), "{ts}");

    let explicit = run_ok(
        repo.path(),
        &["unlinked", "docs/items.md", "--kind", "list_item"],
    );
    assert!(explicit.contains("gamma"), "{explicit}");
}

const STATUS_UNION_TS: &str = "type Status = 'waiting' | 'starting' | 'in_game';\n";
const STATUS_UNION_TS_APPENDED: &str =
    "type Status = 'waiting' | 'starting' | 'in_game' | 'zzz';\n";

#[test]
fn nested_union_type_link_catches_appended_member() {
    let repo = init_repo();
    write(repo.path(), "src/status.ts", STATUS_UNION_TS);
    commit_all(repo.path(), "init");

    let linked = run_ok(
        repo.path(),
        &[
            "link",
            "status.union",
            "src/status.ts:1",
            "--kind",
            "union_type",
        ],
    );
    assert!(
        linked.contains("linked status.union  src/status.ts  union_type  "),
        "{linked}"
    );
    commit_all(repo.path(), "link");

    write(repo.path(), "src/status.ts", STATUS_UNION_TS_APPENDED);
    let check = run_check_drift(repo.path(), &["check", "--all", "-v"]);
    assert!(check.contains("  changed"), "{check}");
    assert!(
        check.contains("'waiting' | 'starting' | 'in_game'"),
        "snippet must show the full union, not an inner fragment:\n{check}"
    );
    assert!(
        check.contains("'waiting' | 'starting' | 'in_game' | 'zzz'"),
        "{check}"
    );
}

const PHP_NESTED_ARRAY: &str = "\
<?php
return [
    'glamo' => [
        'control' => [
            'max_reset_attempts' => 3,
            'other' => 1,
        ],
    ],
];
";

const PHP_NESTED_ARRAY_OTHER_EDIT: &str = "\
<?php
return [
    'glamo' => [
        'control' => [
            'max_reset_attempts' => 3,
            'other' => 2,
        ],
    ],
];
";

fn linked_hash(output: &str) -> String {
    output.split_whitespace().nth(4).unwrap_or("").to_string()
}

#[test]
fn php_nested_array_links_bind_inner_elements() {
    let repo = init_repo();
    write(repo.path(), "config/app.php", PHP_NESTED_ARRAY);
    commit_all(repo.path(), "init");

    let max_reset = run_ok(
        repo.path(),
        &[
            "link",
            "glamo.max_reset",
            "config/app.php:5",
            "--kind",
            "array_element_initializer",
        ],
    );
    let other = run_ok(
        repo.path(),
        &[
            "link",
            "glamo.other",
            "config/app.php:6",
            "--kind",
            "array_element_initializer",
        ],
    );
    assert!(
        max_reset.contains("linked glamo.max_reset  config/app.php  array_element_initializer  "),
        "{max_reset}"
    );
    assert!(
        other.contains("linked glamo.other  config/app.php  array_element_initializer  "),
        "{other}"
    );
    let max_hash = linked_hash(&max_reset);
    let other_hash = linked_hash(&other);
    assert!(
        !max_hash.is_empty() && !other_hash.is_empty() && max_hash != other_hash,
        "inner array elements must keep distinct hashes:\n{max_reset}\n{other}"
    );
    commit_all(repo.path(), "link");

    let shown_max = run_ok(repo.path(), &["show", "glamo.max_reset"]);
    let shown_other = run_ok(repo.path(), &["show", "glamo.other"]);
    assert!(
        shown_max.contains("config/app.php:5"),
        "inner max_reset_attempts must bind line 5, not the outer glamo element:\n{shown_max}"
    );
    assert!(
        !shown_max.contains("config/app.php:3-"),
        "outer glamo span must not be bound:\n{shown_max}"
    );
    assert!(shown_other.contains("config/app.php:6"), "{shown_other}");

    write(repo.path(), "config/app.php", PHP_NESTED_ARRAY_OTHER_EDIT);
    let check = run_check_drift(repo.path(), &["check", "--all"]);
    assert!(
        check.contains("glamo.other") && check.contains("  changed"),
        "{check}"
    );
    assert!(
        !check.contains("glamo.max_reset"),
        "editing other must leave max_reset_attempts unchanged:\n{check}"
    );
    let shown_max = run_ok(repo.path(), &["show", "glamo.max_reset"]);
    assert!(
        shown_max.contains("  unchanged"),
        "editing other must leave max_reset_attempts unchanged:\n{shown_max}"
    );
}

const JSON_NESTED_OBJECT: &str = "\
{
  \"glamo\": {
    \"control\": {
      \"max_reset_attempts\": 3,
      \"other\": 1
    }
  }
}
";

#[test]
fn json_nested_pair_link_binds_inner_pair() {
    let repo = init_repo();
    write(repo.path(), "config/app.json", JSON_NESTED_OBJECT);
    commit_all(repo.path(), "init");

    let linked = run_ok(
        repo.path(),
        &[
            "link",
            "glamo.max_reset",
            "config/app.json:4",
            "--kind",
            "pair",
        ],
    );
    assert!(
        linked.contains("linked glamo.max_reset  config/app.json  pair  "),
        "{linked}"
    );
    commit_all(repo.path(), "link");

    let shown = run_ok(repo.path(), &["show", "glamo.max_reset"]);
    assert!(
        shown.contains("config/app.json:4"),
        "inner pair must bind line 4, not the outer glamo object:\n{shown}"
    );
    assert!(
        !shown.contains("config/app.json:2-"),
        "outer pair span must not be bound:\n{shown}"
    );

    let matched = run_ok(
        repo.path(),
        &[
            "link",
            "glamo.other",
            "config/app.json",
            "--match",
            "\"other\": 1",
            "--kind",
            "pair",
        ],
    );
    assert!(
        matched.contains("linked glamo.other  config/app.json  pair  "),
        "{matched}"
    );
    let shown_other = run_ok(repo.path(), &["show", "glamo.other"]);
    assert!(shown_other.contains("config/app.json:5"), "{shown_other}");
}

const MD_NESTED_LIST: &str = "\
- outer
  - inner a
  - inner b
";

#[test]
fn markdown_nested_list_item_link_binds_inner_item() {
    let repo = init_repo();
    write(repo.path(), "docs/items.md", MD_NESTED_LIST);
    commit_all(repo.path(), "init");

    let linked = run_ok(
        repo.path(),
        &[
            "link",
            "items.inner",
            "docs/items.md:2",
            "--kind",
            "list_item",
        ],
    );
    assert!(
        linked.contains("linked items.inner  docs/items.md  list_item  "),
        "{linked}"
    );
    commit_all(repo.path(), "link");

    let shown = run_ok(repo.path(), &["show", "items.inner"]);
    assert!(
        shown.contains("docs/items.md:2"),
        "inner list_item must bind line 2, not the outer item:\n{shown}"
    );
    assert!(
        !shown.contains("docs/items.md:1-"),
        "outer list_item span must not be bound:\n{shown}"
    );
}

const DUP_MODULE_TF: &str = "\
module \"backend\" {
  timeout = \"3600s\"
}

module \"frontend\" {
  timeout = \"3600s\"
}
";

const DUP_MODULE_TF_UNRELATED: &str = "\
module \"backend\" {
  timeout = \"3600s\"
  cpu_idle = true
}

module \"frontend\" {
  timeout = \"3600s\"
}
";

const DUP_INTERFACE_TS: &str = "\
export interface ScheduledGame {
  status: string;
}

export interface OtherGame {
  status: string;
}
";

const DUP_INTERFACE_TS_UNRELATED: &str = "\
export interface ScheduledGame {
  status: string;
  // keep in sync with the lobby
  round: number;
}

export interface OtherGame {
  status: string;
}
";

const DUP_INTERFACE_TS_RENAMED: &str = "\
export interface ScheduledGameRenamed {
  status: string;
}

export interface OtherGame {
  status: string;
}
";

#[test]
fn scoped_anchor_ignores_unrelated_block_edits() {
    let repo = init_repo();
    write(repo.path(), "infra/main.tf", DUP_MODULE_TF);
    write(repo.path(), "src/admin.ts", DUP_INTERFACE_TS);
    commit_all(repo.path(), "init");

    let tf = run_ok(
        repo.path(),
        &[
            "link",
            "tf.backend",
            "infra/main.tf:2",
            "--kind",
            "attribute",
        ],
    );
    assert!(tf.contains("  block:"), "{tf}");
    let ts = run_ok(
        repo.path(),
        &[
            "link",
            "game.status",
            "src/admin.ts:2",
            "--kind",
            "property_signature",
        ],
    );
    assert!(
        ts.contains("  interface_declaration:") || ts.contains("  export_statement:"),
        "{ts}"
    );
    commit_all(repo.path(), "link");

    write(repo.path(), "infra/main.tf", DUP_MODULE_TF_UNRELATED);
    write(repo.path(), "src/admin.ts", DUP_INTERFACE_TS_UNRELATED);
    run_check_clean(repo.path(), &["check", "--all"]);
    let verbose = run(repo.path(), &["check", "--all", "-v"]);
    assert_eq!(verbose.status.code(), Some(0), "{:?}", verbose);
    let stdout = String::from_utf8_lossy(&verbose.stdout);
    assert!(stdout.contains("all unchanged"), "{stdout}");
}

#[test]
fn scoped_header_rename_reports_scope_changed() {
    let repo = init_repo();
    write(repo.path(), "src/admin.ts", DUP_INTERFACE_TS);
    commit_all(repo.path(), "init");
    run_ok(
        repo.path(),
        &[
            "link",
            "game.status",
            "src/admin.ts:2",
            "--kind",
            "property_signature",
        ],
    );
    commit_all(repo.path(), "link");

    write(repo.path(), "src/admin.ts", DUP_INTERFACE_TS_RENAMED);
    let check = run_check_drift(repo.path(), &["check", "-v"]);
    assert!(check.contains("  changed"), "{check}");
    assert!(check.contains("scope changed"), "{check}");
    assert!(check.contains("interface ScheduledGame"), "{check}");
    assert!(check.contains("interface ScheduledGameRenamed"), "{check}");
    assert!(
        !check.contains("    before:\n      status: string;\n    after:\n      status: string;"),
        "identical leaf snippets must not hide a scope rename:\n{check}"
    );
}

#[test]
fn default_check_catches_committed_edit_without_all() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    commit_all(repo.path(), "link");

    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    commit_all(repo.path(), "edit");

    let plain = run_check_drift(repo.path(), &["check"]);
    assert!(plain.contains("docs/billing.md"), "{plain}");
    assert!(plain.contains("  changed"), "{plain}");

    let verbose = run_check_drift(repo.path(), &["check", "-v"]);
    assert!(verbose.contains("  changed"), "{verbose}");
    assert!(verbose.contains("    before:"), "{verbose}");
    assert!(verbose.contains("    after:"), "{verbose}");
    assert!(
        !verbose.contains("all unchanged"),
        "plain check -v must not claim a clean tree after a committed edit:\n{verbose}"
    );
}

#[test]
fn link_match_binds_node_covering_full_matched_text() {
    let repo = init_repo();
    write(repo.path(), "infra/main.tf", DUP_MODULE_TF);
    commit_all(repo.path(), "init");

    let linked = run_ok(
        repo.path(),
        &[
            "link",
            "tf.timeout",
            "infra/main.tf",
            "--match",
            "timeout = \"3600s\"",
        ],
    );
    assert!(
        linked.contains("  attribute  "),
        "match must bind the attribute covering the full assignment, not an inner literal:\n{linked}"
    );
    assert!(!linked.contains("  template_literal  "), "{linked}");
    let links = read_links(repo.path());
    assert!(links.contains("  attribute  "), "{links}");
    assert!(!links.contains("  template_literal  "), "{links}");
}
