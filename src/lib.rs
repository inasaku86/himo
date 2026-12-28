pub mod anchor;
pub mod check;
pub mod fallback;
pub mod git;
pub mod grammar;
pub mod hash;
pub mod link;
pub mod links;
pub mod parse;
pub mod resolve;
pub mod show;
pub mod unlink;
pub mod update;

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
    /// Anchor a tag to an AST node (or `lines:N` window) at `<file>:<line>`.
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
    },
    /// Print a checklist of related locations after local edits, including duplicated anchors.
    Check {
        /// Diff against this Git ref instead of `HEAD`.
        #[arg(long)]
        base: Option<String>,
        /// Scan every file mentioned in `links`.
        #[arg(long)]
        all: bool,
        /// Show before/after snippets for changed anchors.
        #[arg(short = 'v', long = "diff")]
        diff: bool,
    },
    /// Inspect linked locations by tag, `<file>:<line>`, or `<file>`.
    Show {
        /// Tag name, `<file>:<line>`, or `<file>`. Omit to print every tag.
        target: Option<String>,
    },
    /// Refresh hashes for changed anchors by mapping `HEAD` nodes through `git diff`. Ambiguous duplicates are left for a manual re-link.
    Update {
        /// Tags to refresh. Omit to update every changed link.
        tags: Vec<String>,
    },
    /// Remove links for a tag, optionally limited to a file or `<file>:<line>`.
    Unlink {
        tag: String,
        /// `<file>` or `<file>:<line>`. Omit to remove every link with `<tag>`.
        target: Option<String>,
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
        } => {
            link::run(&tag, &target, kind.as_deref(), lines)?;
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
        Commands::Update { tags } => {
            update::run(&tags)?;
            Ok(0)
        }
        Commands::Unlink { tag, target } => {
            unlink::run(&tag, target.as_deref())?;
            Ok(0)
        }
    }
}

pub fn links_path(repo_root: &std::path::Path) -> PathBuf {
    repo_root.join("links")
}
