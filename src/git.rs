use anyhow::{anyhow, bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .with_context(|| format!("run git {}", args.join(" ")))?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn repo_root() -> Result<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .context("run git rev-parse --show-toplevel")?;
    if !output.status.success() {
        bail!("not inside a git repository");
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(PathBuf::from(root))
}

/// Git's well-known empty tree. Used as the diff base on an unborn branch.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn git_paths(out: &str) -> Vec<String> {
    out.lines()
        .map(|l| l.trim().replace('\\', "/"))
        .filter(|l| !l.is_empty())
        .collect()
}

/// True when `HEAD` resolves to a commit. False on a freshly `git init`'d
/// repository whose current branch is still unborn.
pub fn head_exists(repo: &Path) -> Result<bool> {
    let output = Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", "HEAD"])
        .current_dir(repo)
        .output()
        .context("run git rev-parse --verify --quiet HEAD")?;
    Ok(output.status.success())
}

pub fn changed_files(repo: &Path, base: Option<&str>) -> Result<Vec<String>> {
    let mut files = match base {
        // An explicit `--base <ref>` must still fail when that ref is missing.
        Some(spec) => git_paths(&git(repo, &["diff", "--name-only", spec])?),
        None if head_exists(repo)? => git_paths(&git(repo, &["diff", "--name-only", "HEAD"])?),
        None => {
            // Unborn HEAD: `git diff HEAD` fails, and staged paths are absent
            // from `ls-files --others`. Treat every indexed path as changed.
            git_paths(&git(repo, &["ls-files"])?)
        }
    };
    // `git diff` ignores untracked files; include them so `himo check` sees
    // linked files that were never added, or were added after the last commit.
    files.extend(git_paths(&git(
        repo,
        &["ls-files", "--others", "--exclude-standard"],
    )?));
    files.sort();
    files.dedup();
    Ok(files)
}

pub fn show_head(repo: &Path, file: &str) -> Result<Option<String>> {
    // Unborn HEAD has no committed blobs; callers treat this as "not in HEAD".
    if !head_exists(repo)? {
        return Ok(None);
    }
    let output = Command::new("git")
        .args(["show", &format!("HEAD:{file}")])
        .current_dir(repo)
        .output()
        .with_context(|| format!("git show HEAD:{file}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
}

pub fn diff_file(repo: &Path, file: &str) -> Result<String> {
    let spec = if head_exists(repo)? {
        "HEAD"
    } else {
        EMPTY_TREE
    };
    git(repo, &["diff", "-U0", spec, "--", file])
}

#[derive(Clone, Debug)]
pub struct Hunk {
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
}

pub fn parse_hunks(diff: &str) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    for line in diff.lines() {
        if let Some(h) = parse_hunk_header(line) {
            hunks.push(h);
        }
    }
    hunks
}

fn parse_hunk_header(line: &str) -> Option<Hunk> {
    // @@ -old_start,old_count +new_start,new_count @@
    let rest = line.strip_prefix("@@ ")?;
    let rest = rest.split(" @@").next()?;
    let mut parts = rest.split_whitespace();
    let old = parts.next()?.strip_prefix('-')?;
    let new = parts.next()?.strip_prefix('+')?;
    let (old_start, old_count) = parse_range(old)?;
    let (new_start, new_count) = parse_range(new)?;
    Some(Hunk {
        old_start,
        old_count,
        new_start,
        new_count,
    })
}

fn parse_range(spec: &str) -> Option<(usize, usize)> {
    if let Some((a, b)) = spec.split_once(',') {
        Some((a.parse().ok()?, b.parse().ok()?))
    } else {
        Some((spec.parse().ok()?, 1))
    }
}

/// Map a 1-based old line through unified-diff hunks onto the new file.
/// Returns `None` when the line sat inside a deletion-only hunk.
pub fn map_line(old_line: usize, hunks: &[Hunk]) -> Option<usize> {
    let mut delta: isize = 0;
    for hunk in hunks {
        let old_end = hunk.old_start + hunk.old_count;
        if hunk.old_count == 0 {
            // Unified diff `-U0` `@@ -k,0 +m,n @@` inserts n lines *after* old
            // line k (`k == 0` means before line 1). Only later old lines shift.
            if old_line > hunk.old_start {
                delta += hunk.new_count as isize;
            }
            continue;
        }
        if old_line < hunk.old_start {
            return Some(((old_line as isize) + delta) as usize);
        }
        if old_line < old_end {
            if hunk.new_count == 0 {
                return None;
            }
            let offset = old_line - hunk.old_start;
            let mapped = hunk.new_start + offset.min(hunk.new_count - 1);
            return Some(mapped);
        }
        delta += hunk.new_count as isize - hunk.old_count as isize;
    }
    let mapped = old_line as isize + delta;
    if mapped < 1 {
        None
    } else {
        Some(mapped as usize)
    }
}

pub fn map_span(start: usize, end: usize, hunks: &[Hunk]) -> Option<(usize, usize)> {
    let mut new_start = map_line(start, hunks)?;
    let mut new_end = map_line(end, hunks).unwrap_or(new_start);
    if new_start > new_end {
        std::mem::swap(&mut new_start, &mut new_end);
    }
    // A replacement that grew (insert + edit in one `-U0` hunk) maps the old
    // start onto the first new line. Expand the span to the hunk's new range
    // so overlapping sibling candidates stay visible to the updater.
    for hunk in hunks {
        if hunk.old_count == 0 || hunk.new_count == 0 {
            continue;
        }
        let old_end = hunk.old_start + hunk.old_count - 1;
        if start <= old_end && end >= hunk.old_start {
            let hunk_new_end = hunk.new_start + hunk.new_count - 1;
            new_start = new_start.min(hunk.new_start);
            new_end = new_end.max(hunk_new_end);
        }
    }
    Some((new_start, new_end))
}

/// True when a replacement hunk overlapping `[start, end]` changed line counts.
pub fn replacement_changed_line_count(start: usize, end: usize, hunks: &[Hunk]) -> bool {
    hunks.iter().any(|hunk| {
        if hunk.old_count == 0 || hunk.new_count == hunk.old_count {
            return false;
        }
        let old_end = hunk.old_start + hunk.old_count - 1;
        start <= old_end && end >= hunk.old_start
    })
}

pub fn read_worktree(repo: &Path, file: &str) -> Result<Option<String>> {
    let path = repo.join(file);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| anyhow!("{file} is not valid UTF-8"))
}

/// Normalize `file` to a repo-relative path using `/` separators.
pub fn repo_relative(repo: &Path, file: &str) -> Result<String> {
    let path = PathBuf::from(file);
    let abs = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()?.join(path)
    };
    let abs = abs.canonicalize().unwrap_or(abs);
    let repo = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    let rel = abs
        .strip_prefix(&repo)
        .with_context(|| format!("{} is outside the repository", abs.display()))?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_line_after_insertion() {
        let hunks = parse_hunks("@@ -2,0 +3,2 @@\n+added\n+lines\n");
        // insertion with old_count 0 at old line 2 means insert after line 2
        assert_eq!(map_line(1, &hunks), Some(1));
        assert_eq!(map_line(2, &hunks), Some(2));
        assert_eq!(map_line(3, &hunks), Some(5));
    }

    #[test]
    fn maps_insertion_before_line_1() {
        let hunks = parse_hunks("@@ -0,0 +1,2 @@\n+one\n+two\n");
        assert_eq!(map_line(1, &hunks), Some(3));
        assert_eq!(map_line(2, &hunks), Some(4));
        assert_eq!(map_span(1, 2, &hunks), Some((3, 4)));
    }

    #[test]
    fn maps_insertion_immediately_before_line_5() {
        let hunks = parse_hunks("@@ -4,0 +5,1 @@\n+pending\n");
        assert_eq!(map_line(4, &hunks), Some(4));
        assert_eq!(map_line(5, &hunks), Some(6));
        assert_eq!(map_line(6, &hunks), Some(7));
        assert_eq!(map_span(5, 5, &hunks), Some((6, 6)));
    }

    #[test]
    fn maps_insertion_immediately_after_line_5() {
        let hunks = parse_hunks("@@ -5,0 +6,1 @@\n+pending\n");
        assert_eq!(map_line(4, &hunks), Some(4));
        assert_eq!(map_line(5, &hunks), Some(5));
        assert_eq!(map_line(6, &hunks), Some(7));
        assert_eq!(map_span(5, 5, &hunks), Some((5, 5)));
    }

    #[test]
    fn maps_replacement_of_line_5_with_two_lines() {
        let hunks = parse_hunks("@@ -5,1 +5,2 @@\n-old\n+new-a\n+new-b\n");
        assert_eq!(map_line(4, &hunks), Some(4));
        assert_eq!(map_line(5, &hunks), Some(5));
        assert_eq!(map_line(6, &hunks), Some(7));
        assert_eq!(map_span(5, 5, &hunks), Some((5, 6)));
        assert!(replacement_changed_line_count(5, 5, &hunks));
    }

    #[test]
    fn parses_omitted_hunk_counts_as_one() {
        let hunks = parse_hunks("@@ -5 +5,2 @@\n@@ -4,0 +5 @@\n");
        assert_eq!(hunks[0].old_start, 5);
        assert_eq!(hunks[0].old_count, 1);
        assert_eq!(hunks[0].new_count, 2);
        assert_eq!(hunks[1].old_start, 4);
        assert_eq!(hunks[1].old_count, 0);
        assert_eq!(hunks[1].new_count, 1);
    }

    #[test]
    fn maps_line_inside_replacement() {
        let hunks = parse_hunks("@@ -4,3 +4,4 @@\n");
        assert_eq!(map_line(4, &hunks), Some(4));
        assert_eq!(map_line(6, &hunks), Some(6));
        assert_eq!(map_line(7, &hunks), Some(8));
    }

    #[test]
    fn deleted_line_maps_to_none() {
        let hunks = parse_hunks("@@ -5,2 +5,0 @@\n");
        assert_eq!(map_line(5, &hunks), None);
        assert_eq!(map_line(7, &hunks), Some(5));
    }
}
