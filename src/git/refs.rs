//! Refs.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    Local,
    Remote,
    Tag,
}

#[derive(Clone, Debug)]
pub struct Branch {
    /// Full ref name, `refs/heads/main`.
    pub refname: String,
    /// Short name, `main` or `origin/main`.
    pub name: String,
    pub kind: RefKind,
    /// The commit it points at.
    pub sha: String,
    pub ahead: u32,
    pub behind: u32,
    /// It has an upstream, and the upstream is gone: someone deleted the
    /// remote branch, often when its pull request merged.
    pub gone: bool,
    pub is_head: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HeadInfo {
    /// Branch name, None when detached.
    pub branch: Option<String>,
    pub sha: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

pub fn head(repo: &Repo) -> HeadInfo {
    let branch = repo
        .git(&["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let sha = repo
        .git(&["rev-parse", "-q", "--verify", "HEAD"])
        .ok()
        .map(|s| s.trim().to_string());
    let mut info = HeadInfo {
        branch,
        sha,
        ..Default::default()
    };
    if let Ok(up) = repo.git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]) {
        let up = up.trim().to_string();
        if let Ok(counts) = repo.git(&["rev-list", "--left-right", "--count", "HEAD...@{u}"]) {
            let mut it = counts.split_whitespace();
            info.ahead = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            info.behind = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        }
        info.upstream = Some(up);
    }
    info
}

pub fn branches(repo: &Repo) -> Result<Vec<Branch>> {
    let out = repo.git(&[
        "for-each-ref",
        "--sort=-committerdate",
        "--format=%(refname)%1f%(refname:short)%1f%(upstream:track,nobracket)%1f%(HEAD)%1f%(objectname)",
        "refs/heads",
        "refs/remotes",
        "refs/tags",
    ])?;
    let mut list = Vec::new();
    for line in out.lines() {
        let f: Vec<&str> = line.split('\x1f').collect();
        if f.len() < 5 {
            continue;
        }
        let refname = f[0].to_string();
        let kind = if refname.starts_with("refs/heads/") {
            RefKind::Local
        } else if refname.starts_with("refs/remotes/") {
            // `origin/HEAD` is an alias, not a branch.
            if refname.ends_with("/HEAD") {
                continue;
            }
            RefKind::Remote
        } else {
            RefKind::Tag
        };
        let (mut ahead, mut behind) = (0, 0);
        for part in f[2].split(',') {
            let part = part.trim();
            if let Some(n) = part.strip_prefix("ahead ") {
                ahead = n.parse().unwrap_or(0);
            } else if let Some(n) = part.strip_prefix("behind ") {
                behind = n.parse().unwrap_or(0);
            }
        }
        list.push(Branch {
            refname,
            name: f[1].to_string(),
            kind,
            sha: f[4].to_string(),
            ahead,
            behind,
            gone: f[2].trim() == "gone",
            is_head: f[3] == "*",
        });
    }
    Ok(list)
}
