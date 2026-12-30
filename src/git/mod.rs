//! Git backend: every operation runs the `git` CLI, so hooks, signing,
//! credential helpers and SSH keys behave exactly as in the terminal.
//! Everything here blocks; the UI calls it on the background executor.
//!
//! This file runs git. Each topic has a file of its own, and its items are
//! re-exported here, so callers write `git::stage`, not `git::status::stage`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use anyhow::{Context as _, Result, anyhow, bail};

mod blame;
mod branches;
mod diff;
mod log;
mod rebase;
mod reflog;
mod refs;
mod stash;
mod status;
#[cfg(test)]
mod test_util;
mod worktrees;

pub use blame::*;
pub use branches::*;
pub use diff::*;
pub use log::*;
pub use rebase::*;
pub use reflog::*;
pub use refs::*;
pub use stash::*;
pub use status::*;
pub use worktrees::*;

/// Commits the history view loads at most.
pub const LOG_LIMIT: usize = 20_000;
/// Commits that show while a long log still loads: more than a window fits.
const LOG_START: usize = 300;
/// Diff lines per file before the rest is cut off.
const DIFF_LINE_LIMIT: usize = 20_000;

#[derive(Clone, Debug)]
pub struct Repo {
    pub root: PathBuf,
    pub name: String,
}

impl Repo {
    /// The repository that contains `path`.
    pub fn discover(path: &Path) -> Result<Repo> {
        let out = run_in(path, &["rev-parse", "--show-toplevel"])?;
        let root = PathBuf::from(out.trim());
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        Ok(Repo { root, name })
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        run_in(&self.root, args)
    }

    /// A git command that talks to a remote: it has a time limit, and
    /// `stop_network` ends it.
    fn git_net(&self, args: &[&str]) -> Result<String> {
        let out = crate::process::output(command(&self.root, args), &self.root, NET_LIMIT)
            .with_context(|| format!("git {}", args.join(" ")))?;
        finish(&out)
    }
}

/// A fetch, pull or push that runs longer than this stops: the remote does
/// not answer.
const NET_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);

/// Stop the fetch, pull or push that runs in `repo`. Returns whether one
/// ran.
pub fn stop_network(repo: &Repo) -> bool {
    crate::process::stop_in(&repo.root)
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .args(args)
        // Never wait for a password on a terminal nobody sees.
        .env("GIT_TERMINAL_PROMPT", "0")
        // Reads such as `status` must not rewrite the index: the file
        // watcher would see the write and reload again.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    cmd
}

fn run_in(dir: &Path, args: &[&str]) -> Result<String> {
    run_env(dir, args, &[])
}

fn run_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<String> {
    let mut cmd = command(dir, args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .output()
        .with_context(|| format!("could not start git {}", args.join(" ")))?;
    finish(&out)
}

/// The standard output of a git command, or its error message.
fn finish(out: &std::process::Output) -> Result<String> {
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if err.is_empty() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            err
        };
        bail!("{msg}");
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The repository's `.git` folder (a different place for linked worktrees).
pub fn git_dir(repo: &Repo) -> Result<PathBuf> {
    Ok(PathBuf::from(
        repo.git(&["rev-parse", "--absolute-git-dir"])?.trim(),
    ))
}
