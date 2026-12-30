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

/// What the refs, the stashes and the worktrees are, as one value. While it
/// stays the same, a reload shows nothing new: git writes the files of the
/// refs also when it packs them, or for a push of what is there already.
pub fn refs_state(repo: &Repo) -> Result<u64> {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let (refs, stashes, worktrees) = std::thread::scope(|s| {
        let stashes = s.spawn(|| repo.git(&["stash", "list", "--format=%H"]));
        // With the HEAD and the branch of each worktree, this one included.
        let worktrees = s.spawn(|| repo.git(&["worktree", "list", "--porcelain"]));
        let refs = repo.git(&[
            "for-each-ref",
            "--format=%(refname) %(objectname) %(symref) %(upstream)",
        ]);
        (refs, stashes.join(), worktrees.join())
    });
    let failed = |_| anyhow::anyhow!("could not read the refs");
    let mut hash = DefaultHasher::new();
    refs?.hash(&mut hash);
    stashes.map_err(failed)??.hash(&mut hash);
    worktrees.map_err(failed)??.hash(&mut hash);
    Ok(hash.finish())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_util::*;

    #[test]
    fn refs_state_changes_only_when_something_moves() {
        let t = temp_repo("refs-state");
        let r = &t.0;
        commit_file(r, "a.txt", "one", "one");
        let mut last = refs_state(r).unwrap();
        assert_eq!(refs_state(r).unwrap(), last);
        // Git writes the refs again, but they are the same.
        r.git(&["pack-refs", "--all"]).unwrap();
        assert_eq!(refs_state(r).unwrap(), last);
        // Files and the index are not refs.
        std::fs::write(r.root.join("a.txt"), "x\n").unwrap();
        stage(r, &["a.txt".to_string()]).unwrap();
        assert_eq!(refs_state(r).unwrap(), last);

        let mut moved = |what: &str| {
            let now = refs_state(r).unwrap();
            assert_ne!(now, last, "{what}");
            last = now;
        };
        stash_push(r, "first").unwrap();
        moved("a stash");
        std::fs::write(r.root.join("a.txt"), "y\n").unwrap();
        stash_push(r, "second").unwrap();
        moved("another stash");
        // The top stash, which `refs/stash` points at, stays.
        stash_drop(r, 1).unwrap();
        moved("a dropped stash");
        r.git(&["branch", "other"]).unwrap();
        moved("a new branch");
        r.git(&["switch", "-q", "other"]).unwrap();
        moved("a switch to a branch with the same commit");
        commit_file(r, "a.txt", "two", "two");
        moved("a commit");
        let wt = r.root.join("wt").to_string_lossy().into_owned();
        r.git(&["worktree", "add", "-q", "--detach", &wt]).unwrap();
        moved("a new worktree");
    }
}
