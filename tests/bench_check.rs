//! Reproducible `himo check` timing helper.
//!
//! Run with:
//! `HIMO_GRAMMAR_DIR=tests/grammars HIMO_OFFLINE=1 cargo test --release --test bench_check -- --ignored --nocapture`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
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

fn ts_source(n_funcs: usize, min_lines: usize) -> String {
    let mut lines = vec![
        "export type Status = 'waiting' | 'starting' | 'in_game' | 'done';".to_string(),
        String::new(),
        "export interface Config {".to_string(),
        "  retries: number;".to_string(),
        "  timeoutMs: number;".to_string(),
        "  label: string;".to_string(),
        "}".to_string(),
        String::new(),
    ];
    for i in 0..n_funcs {
        lines.extend([
            format!("export function handler{i}(input: Config): string {{"),
            format!("  const prefix = 'handler-{i}';"),
            format!("  if (input.retries > {}) {{", i % 7),
            "    return prefix + ':' + input.label;".to_string(),
            "  }".to_string(),
            "  return prefix + ':' + String(input.timeoutMs);".to_string(),
            "}".to_string(),
            String::new(),
            format!("export class Service{i} {{"),
            "  constructor(private readonly cfg: Config) {}".to_string(),
            "  run(): string {".to_string(),
            format!("    return handler{i}(this.cfg);"),
            "  }".to_string(),
            "}".to_string(),
            String::new(),
        ]);
    }
    while lines.len() < min_lines {
        let i = lines.len();
        lines.push(format!("export const PAD_{i} = {i};"));
    }
    lines.join("\n") + "\n"
}

fn php_source(min_lines: usize) -> String {
    let mut lines = vec!["<?php".to_string(), "return [".to_string()];
    for i in 0..80 {
        lines.extend([
            format!("    'item_{i}' => ["),
            format!("        'id' => {i},"),
            format!("        'name' => 'name-{i}',"),
            "        'enabled' => true,".to_string(),
            "        'meta' => [".to_string(),
            format!("            'owner' => 'owner-{i}',"),
            format!("            'score' => {},", i * 3),
            "        ],".to_string(),
            "    ],".to_string(),
        ]);
    }
    lines.push("];".to_string());
    while lines.len() < min_lines {
        lines.push(format!("// pad {}", lines.len()));
    }
    lines.join("\n") + "\n"
}

fn link_kind(repo: &Path, tag: &str, target: &str, kind: &str) {
    let output = himo(repo)
        .args(["link", tag, target, "--kind", kind])
        .output()
        .expect("link");
    assert!(
        output.status.success(),
        "link {tag} {target} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn time_check(repo: &Path) -> (u128, String) {
    let start = Instant::now();
    let output = himo(repo).args(["check", "-v"]).output().expect("check");
    let elapsed = start.elapsed().as_millis();
    assert!(
        output.status.success(),
        "check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        elapsed,
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
#[ignore]
fn bench_check_large_files_and_multi_file_repo() {
    let ts_repo = init_repo();
    write(ts_repo.path(), "src/app.ts", &ts_source(80, 2200));
    git(ts_repo.path(), &["add", "-A"]);
    git(ts_repo.path(), &["commit", "-m", "init"]);
    let mut line = 9;
    for i in 0..30 {
        link_kind(
            ts_repo.path(),
            &format!("fn.{i}"),
            &format!("src/app.ts:{line}"),
            "function_declaration",
        );
        line += 15;
    }
    let _ = time_check(ts_repo.path());
    let (ts_ms, ts_out) = time_check(ts_repo.path());
    assert!(ts_out.contains("all unchanged"), "{ts_out}");
    println!("ts 2200-line / 30-link check -v: {ts_ms} ms");

    let php_repo = init_repo();
    write(php_repo.path(), "config.php", &php_source(2200));
    git(php_repo.path(), &["add", "-A"]);
    git(php_repo.path(), &["commit", "-m", "init"]);
    let mut line = 3;
    for i in 0..30 {
        link_kind(
            php_repo.path(),
            &format!("php.{i}"),
            &format!("config.php:{line}"),
            "array_element_initializer",
        );
        line += 9;
    }
    let _ = time_check(php_repo.path());
    let (php_ms, php_out) = time_check(php_repo.path());
    assert!(php_out.contains("all unchanged"), "{php_out}");
    println!("php 2200-line / 30-link check -v: {php_ms} ms");

    let multi = init_repo();
    for f in 0..8 {
        write(multi.path(), &format!("src/mod{f}.ts"), &ts_source(30, 0));
    }
    git(multi.path(), &["add", "-A"]);
    git(multi.path(), &["commit", "-m", "init"]);
    for f in 0..8 {
        let mut line = 9;
        for k in 0..4 {
            link_kind(
                multi.path(),
                &format!("m{f}.{k}"),
                &format!("src/mod{f}.ts:{line}"),
                "function_declaration",
            );
            line += 15;
        }
    }
    let _ = time_check(multi.path());
    let (multi_ms, multi_out) = time_check(multi.path());
    assert!(multi_out.contains("all unchanged"), "{multi_out}");
    println!("multi 8-file / 32-link check -v: {multi_ms} ms");
}
