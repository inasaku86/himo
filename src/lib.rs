pub mod anchor;
pub mod check;
pub mod fallback;
pub mod git;
pub mod grammar;
pub mod hash;
pub mod link;
pub mod links;
pub mod parse;
pub mod relink;
pub mod resolve;
pub mod show;
pub mod sync;
pub mod unlink;
pub mod upgrade;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "himo",
    version,
    about = "AST-anchored spec-link CLI. Track related spec and code locations in a sorted `links` file."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Anchor a tag to an AST node (or `lines:N` window) at `<file>:<line>`. Non-TTY candidate lists are deduplicated and marked `[unique]`, `[unique via scope <kind>]`, or `[N matches]`.
    Link {
        tag: String,
        /// Target as `<file>:<line>` (1-based line).
        target: String,
        /// Select this Tree-sitter `node.type` without prompting.
        #[arg(long)]
        kind: Option<String>,
        /// Use the `lines:N` fallback instead of an AST node.
        #[arg(long)]
        lines: Option<usize>,
        /// Restrict a non-unique `(node_kind, hash)` to this enclosing AST `node.type`.
        #[arg(long)]
        scope: Option<String>,
    },
    /// Print a checklist of related locations after local edits, including duplicated anchors and Git renames.
    Check {
        /// Diff against this Git ref instead of `HEAD`.
        #[arg(long)]
        base: Option<String>,
        /// Scan every file mentioned in `links`.
        #[arg(long)]
        all: bool,
        /// Show before/after snippets for changed anchors. For files not in `HEAD`, also list unclaimed candidate nodes. On a clean run, print a one-line summary.
        #[arg(short = 'v', long = "diff")]
        diff: bool,
    },
    /// Inspect linked locations by tag, `<file>:<line>`, or `<file>`.
    Show {
        /// Tag name, `<file>:<line>`, or `<file>`. Omit to print every tag.
        target: Option<String>,
    },
    /// Refresh hashes for changed anchors. Nodes already matched as unchanged are skipped; a single unclaimed candidate is applied automatically. Git renames rewrite `file` when the recorded hash uniquely matches the new path. Remaining candidates are listed for `himo relink`.
    Sync {
        /// Tags to refresh. Omit to sync every changed link.
        tags: Vec<String>,
    },
    /// Replace the running `himo` binary with the latest GitHub Release, or report whether an upgrade is available.
    Upgrade {
        /// Print whether a newer release exists without modifying the binary.
        #[arg(long)]
        check: bool,
    },
    /// Replace an existing `(tag, file)` record with the anchor at `<file>:<line>`. Inherits `node_kind` when the existing record is unambiguous.
    Relink {
        tag: String,
        /// Target as `<file>:<line>` (1-based line).
        target: String,
        /// Select this Tree-sitter `node.type` instead of inheriting the old kind.
        #[arg(long)]
        kind: Option<String>,
        /// Use the `lines:N` fallback instead of an AST node.
        #[arg(long)]
        lines: Option<usize>,
        /// Restrict a non-unique `(node_kind, hash)` to this enclosing AST `node.type`.
        #[arg(long)]
        scope: Option<String>,
    },
    /// Remove links for a tag, optionally limited to a file or `<file>:<line>`.
    Unlink {
        tag: String,
        /// `<file>` or `<file>:<line>`. Omit to remove every link with `<tag>`.
        target: Option<String>,
        /// Restrict removal to this `node_kind` or `lines:N`. Required when `<file>:<line>` matches more than one record.
        #[arg(long)]
        kind: Option<String>,
    },
}

pub fn run() -> Result<u8> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Link {
            tag,
            target,
            kind,
            lines,
            scope,
        } => {
            link::run(&tag, &target, kind.as_deref(), lines, scope.as_deref())?;
            Ok(0)
        }
        Commands::Check { base, all, diff } => {
            if check::run(base.as_deref(), all, diff)? {
                Ok(1)
            } else {
                Ok(0)
            }
        }
        Commands::Show { target } => {
            show::run(target.as_deref())?;
            Ok(0)
        }
        Commands::Sync { tags } => {
            sync::run(&tags)?;
            Ok(0)
        }
        Commands::Upgrade { check } => {
            upgrade::run(check)?;
            Ok(0)
        }
        Commands::Relink {
            tag,
            target,
            kind,
            lines,
            scope,
        } => {
            relink::run(&tag, &target, kind.as_deref(), lines, scope.as_deref())?;
            Ok(0)
        }
        Commands::Unlink { tag, target, kind } => {
            unlink::run(&tag, target.as_deref(), kind.as_deref())?;
            Ok(0)
        }
    }
}

pub fn links_path(repo_root: &std::path::Path) -> PathBuf {
    repo_root.join("links")
}
