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

const BILLING: &str = "\
# Billing

## Status
- active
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

const USER_TS: &str = "\
export enum Status {
  Active = \"active\",
  Inactive = \"inactive\",
}
";

#[test]
fn wasm_markdown_parses_list_nodes() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    run_ok(
        repo.path(),
        &["link", "user.status", "docs/billing.md:5", "--kind", "list"],
    );
    let links = fs::read_to_string(repo.path().join("links")).unwrap();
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

    run_ok(
        repo.path(),
        &["link", "user.status", "docs/billing.md:5", "--kind", "list"],
    );
    run_ok(
        repo.path(),
        &["link", "user.status", "docs/screen.md:3", "--kind", "list"],
    );
    commit_all(repo.path(), "link");

    write(
        repo.path(),
        "docs/billing.md",
        "\
# Billing

## Status
- active
- inactive
- pending

## Retry
- retry once
- retry twice
",
    );

    let out = run_ok(repo.path(), &["check"]);
    assert!(out.contains("[user.status]"), "{out}");
    assert!(out.contains("docs/billing.md"), "{out}");
    assert!(out.contains("変更あり"), "{out}");
    assert!(out.contains("docs/screen.md:"), "{out}");
    assert!(out.contains("未変更・要確認"), "{out}");
}

#[test]
fn sibling_outside_tracked_node_is_unmodified() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    run_ok(
        repo.path(),
        &["link", "user.status", "docs/billing.md:5", "--kind", "list"],
    );
    commit_all(repo.path(), "link");

    write(
        repo.path(),
        "docs/billing.md",
        "\
# Billing

## Status
- active
- inactive

## Retry
- retry once
- retry twice

## Extra
- unrelated
",
    );

    let out = run_ok(repo.path(), &["check"]);
    assert!(
        out.trim().is_empty(),
        "expected no checklist (0 false positives), got:\n{out}"
    );
}

#[test]
fn different_tags_on_sibling_list_items() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    run_ok(
        repo.path(),
        &[
            "link",
            "user.status.active",
            "docs/billing.md:4",
            "--kind",
            "list_item",
        ],
    );
    run_ok(
        repo.path(),
        &[
            "link",
            "user.status.inactive",
            "docs/billing.md:5",
            "--kind",
            "list_item",
        ],
    );
    commit_all(repo.path(), "link");

    write(
        repo.path(),
        "docs/billing.md",
        "\
# Billing

## Status
- active
- inactive-updated

## Retry
- retry once
- retry twice
",
    );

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

    run_ok(
        repo.path(),
        &["link", "user.status", "docs/billing.md:5", "--kind", "list"],
    );
    run_ok(
        repo.path(),
        &["link", "user.status", "docs/screen.md:3", "--kind", "list"],
    );
    run_ok(
        repo.path(),
        &[
            "link",
            "user.status",
            "src/domain/user.ts:1",
            "--kind",
            "enum_declaration",
        ],
    );
    commit_all(repo.path(), "link");

    write(
        repo.path(),
        "docs/screen.md",
        "\
# Screen

- active
- inactive
- pending
",
    );

    let default_out = run_ok(repo.path(), &["check"]);
    assert!(
        default_out.contains("[user.status] 要確認 2件"),
        "{default_out}"
    );
    assert!(default_out.contains("docs/screen.md"), "{default_out}");
    assert!(default_out.contains("変更あり"), "{default_out}");
    assert!(default_out.contains("docs/billing.md:"), "{default_out}");
    assert!(default_out.contains("src/domain/user.ts:"), "{default_out}");
    assert!(default_out.contains("未変更・要確認"), "{default_out}");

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
    assert!(all_out.contains("[user.status] 要確認 2件"), "{all_out}");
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
    run_ok(
        repo.path(),
        &["link", "user.status", "docs/billing.md:5", "--kind", "list"],
    );
    run_ok(
        repo.path(),
        &["link", "user.status", "docs/screen.md:3", "--kind", "list"],
    );
    commit_all(repo.path(), "link");

    let before = fs::read_to_string(repo.path().join("links")).unwrap();
    write(
        repo.path(),
        "docs/billing.md",
        "\
# Billing

## Status
- active
- inactive
- pending

## Retry
- retry once
- retry twice
",
    );
    let check_before = run_ok(repo.path(), &["check"]);
    assert!(check_before.contains("変更あり"), "{check_before}");

    let update_out = run_ok(repo.path(), &["update"]);
    assert!(update_out.contains("updated"), "{update_out}");
    let after = fs::read_to_string(repo.path().join("links")).unwrap();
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
    run_ok(
        repo.path(),
        &[
            "link",
            "user.status.active",
            "docs/billing.md:4",
            "--kind",
            "list_item",
        ],
    );
    commit_all(repo.path(), "link");
    let before = fs::read_to_string(repo.path().join("links")).unwrap();

    write(
        repo.path(),
        "docs/billing.md",
        "\
# Billing

## Status
- inactive

## Retry
- retry once
- retry twice
",
    );

    let output = run(repo.path(), &["update"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("manual re-link")
            || stderr.contains("deleted")
            || stderr.contains("re-link"),
        "{stderr}"
    );
    let after = fs::read_to_string(repo.path().join("links")).unwrap();
    assert_eq!(before, after, "links must stay uncorrupted");
}

#[test]
fn update_moved_file_reports_manual_relink() {
    let repo = init_repo();
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");
    run_ok(
        repo.path(),
        &["link", "user.status", "docs/billing.md:5", "--kind", "list"],
    );
    commit_all(repo.path(), "link");
    let before = fs::read_to_string(repo.path().join("links")).unwrap();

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
    let after = fs::read_to_string(repo.path().join("links")).unwrap();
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
    run_ok(
        repo.path(),
        &["link", "notes.block", "docs/screen.md:3", "--kind", "list"],
    );
    let links = fs::read_to_string(repo.path().join("links")).unwrap();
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
    run_ok(
        repo.path(),
        &[
            "link",
            "user.status",
            "src/domain/user.ts:1",
            "--kind",
            "enum_declaration",
        ],
    );
    run_ok(
        repo.path(),
        &[
            "link",
            "billing.retry",
            "docs/billing.md:9",
            "--kind",
            "list",
        ],
    );
    let links = fs::read_to_string(repo.path().join("links")).unwrap();
    let lines: Vec<_> = links.lines().collect();
    let mut sorted = lines.clone();
    sorted.sort();
    assert_eq!(lines, sorted);
    assert!(lines[0].starts_with("billing.retry"));
}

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

#[test]
fn wasm_terraform_link_check_and_update() {
    let repo = init_repo();
    write(repo.path(), "infra/main.tf", MAIN_TF);
    write(repo.path(), "docs/billing.md", BILLING);
    commit_all(repo.path(), "init");

    run_ok(
        repo.path(),
        &["link", "storage.logs", "infra/main.tf:5", "--kind", "block"],
    );
    run_ok(
        repo.path(),
        &[
            "link",
            "storage.logs",
            "docs/billing.md:5",
            "--kind",
            "list",
        ],
    );
    let links = fs::read_to_string(repo.path().join("links")).unwrap();
    assert!(links.contains("infra/main.tf"), "{links}");
    assert!(links.contains("  block  "), "{links}");
    commit_all(repo.path(), "link");

    write(
        repo.path(),
        "infra/main.tf",
        "\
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
",
    );

    let check_before = run_ok(repo.path(), &["check"]);
    assert!(check_before.contains("[storage.logs]"), "{check_before}");
    assert!(check_before.contains("infra/main.tf"), "{check_before}");
    assert!(check_before.contains("変更あり"), "{check_before}");
    assert!(check_before.contains("docs/billing.md:"), "{check_before}");

    let before = fs::read_to_string(repo.path().join("links")).unwrap();
    let update_out = run_ok(repo.path(), &["update"]);
    assert!(update_out.contains("updated"), "{update_out}");
    let after = fs::read_to_string(repo.path().join("links")).unwrap();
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
    run_ok(
        repo.path(),
        &[
            "link",
            "user.status",
            "src/domain/user.ts:1",
            "--kind",
            "enum_declaration",
        ],
    );
    let links = fs::read_to_string(repo.path().join("links")).unwrap();
    assert!(links.contains("enum_declaration"), "{links}");
}
