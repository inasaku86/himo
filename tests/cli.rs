use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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

fn assert_check_clean(out: &str) {
    assert!(
        out.trim().is_empty(),
        "expected no checklist (0 false positives), got:\n{out}"
    );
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

    let out = run_ok(repo.path(), &["check"]);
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

    let out = run_ok(repo.path(), &["check"]);
    assert_check_clean(&out);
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

    let out = run_ok(repo.path(), &["check"]);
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

    let default_out = run_ok(repo.path(), &["check"]);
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
    let base_out = run_ok(repo.path(), &["check", "--base", &base]);
    assert!(base_out.contains("[user.status]"), "{base_out}");

    let all_out = run_ok(repo.path(), &["check", "--all"]);
    assert!(all_out.contains("[user.status]"), "{all_out}");
    assert!(
        all_out.contains("src/domain/user.ts:1-4") || all_out.contains("src/domain/user.ts:1-"),
        "{all_out}"
    );
}

#[test]
fn update_rewrites_hash_after_edit() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    write(repo.path(), "docs/screen.md", SCREEN);
    commit_all(repo.path(), "init");
    link_kind(repo.path(), "user.status", "docs/billing.md:5", "list");
    link_kind(repo.path(), "user.status", "docs/screen.md:3", "list");
    commit_all(repo.path(), "link");

    let before = read_links(repo.path());
    write(repo.path(), "docs/billing.md", BILLING_PENDING);
    let check_before = run_ok(repo.path(), &["check"]);
    assert!(check_before.contains("  changed"), "{check_before}");

    let update_out = run_ok(repo.path(), &["update"]);
    assert!(update_out.contains("updated"), "{update_out}");
    let after = read_links(repo.path());
    assert_ne!(before, after);

    let check_after = run_ok(repo.path(), &["check"]);
    assert!(
        check_after.trim().is_empty(),
        "expected clean check after update, got:\n{check_after}"
    );
}

#[test]
fn update_deleted_node_leaves_links_and_reports() {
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

    let output = run(repo.path(), &["update"]);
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
fn update_moved_file_reports_manual_relink() {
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

    let output = run(repo.path(), &["update"]);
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
    let out = run_ok(repo.path(), &["check"]);
    assert!(out.contains("[notes.block]"), "{out}");
    assert!(out.contains("notes/contract.txt"), "{out}");
    assert!(out.contains("docs/screen.md:"), "{out}");

    run_ok(repo.path(), &["update"]);
    let after = run_ok(repo.path(), &["check"]);
    assert!(after.trim().is_empty(), "{after}");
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
fn wasm_terraform_link_check_and_update() {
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

    let check_before = run_ok(repo.path(), &["check"]);
    assert!(check_before.contains("[storage.logs]"), "{check_before}");
    assert!(check_before.contains("infra/main.tf"), "{check_before}");
    assert!(check_before.contains("  changed"), "{check_before}");
    assert!(check_before.contains("docs/billing.md:"), "{check_before}");

    let before = read_links(repo.path());
    let update_out = run_ok(repo.path(), &["update"]);
    assert!(update_out.contains("updated"), "{update_out}");
    let after = read_links(repo.path());
    assert_ne!(before, after);
    assert!(after.contains("  block  "), "{after}");

    let check_after = run_ok(repo.path(), &["check"]);
    assert!(
        check_after.trim().is_empty(),
        "expected clean check after terraform update, got:\n{check_after}"
    );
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
  docs/billing.md         changed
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
