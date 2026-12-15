//! Branches and remotes.

use super::*;

/// Check out a local branch, or create a tracking branch for a remote one.
pub fn switch(repo: &Repo, branch: &Branch) -> Result<()> {
    match branch.kind {
        RefKind::Local => repo.git(&["switch", branch.name.as_str()]).map(|_| ()),
        RefKind::Remote => {
            let local = branch
                .name
                .split_once('/')
                .map(|(_, b)| b)
                .unwrap_or(&branch.name);
            let exists = repo
                .git(&[
                    "rev-parse",
                    "-q",
                    "--verify",
                    format!("refs/heads/{local}").as_str(),
                ])
                .is_ok();
            if exists {
                repo.git(&["switch", local]).map(|_| ())
            } else {
                repo.git(&["switch", "--track", branch.name.as_str()])
                    .map(|_| ())
            }
        }
        RefKind::Tag => repo
            .git(&["switch", "--detach", branch.name.as_str()])
            .map(|_| ()),
    }
}

/// An error message for a bad branch name, or None when git accepts it.
pub fn check_branch_name(repo: &Repo, name: &str) -> Option<String> {
    if name.trim().is_empty() {
        return Some("Enter a branch name.".into());
    }
    repo.git(&["check-ref-format", "--branch", name])
        .err()
        .map(|_| format!("\"{name}\" is not a valid branch name."))
}

/// Create `name` at `start` (HEAD when None); with `switch`, check it out.
pub fn create_branch(repo: &Repo, name: &str, start: Option<&str>, switch: bool) -> Result<()> {
    let mut args = if switch {
        vec!["switch", "-c", name]
    } else {
        vec!["branch", name]
    };
    args.extend(start);
    repo.git(&args).map(|_| ())
}

pub fn rename_branch(repo: &Repo, old: &str, new: &str) -> Result<()> {
    repo.git(&["branch", "-m", old, new]).map(|_| ())
}

/// Delete a local branch. Without `force`, git refuses unmerged branches.
pub fn delete_branch(repo: &Repo, name: &str, force: bool) -> Result<()> {
    repo.git(&["branch", if force { "-D" } else { "-d" }, name])
        .map(|_| ())
}

/// The local branches whose tips `base` contains, as full ref names: the
/// branches that are merged into it.
pub fn merged_branches(repo: &Repo, base: &str) -> Result<HashSet<String>> {
    let merged = format!("--merged={base}");
    Ok(repo
        .git(&[
            "for-each-ref",
            merged.as_str(),
            "--format=%(refname)",
            "refs/heads",
        ])?
        .lines()
        .map(str::to_string)
        .collect())
}

/// Whether the repository has the commit `oid`.
pub fn has_commit(repo: &Repo, oid: &str) -> bool {
    let spec = format!("{oid}^{{commit}}");
    repo.git(&["cat-file", "-e", spec.as_str()]).is_ok()
}

/// Whether the commit `a` is `b` or one of its ancestors.
pub fn is_ancestor(repo: &Repo, a: &str, b: &str) -> bool {
    repo.git(&["merge-base", "--is-ancestor", a, b]).is_ok()
}

/// How many commits of `sha` the ref `base` does not have.
pub fn commits_not_in(repo: &Repo, sha: &str, base: &str) -> Result<u32> {
    let range = format!("{base}..{sha}");
    let out = repo.git(&["rev-list", "--count", range.as_str()])?;
    Ok(out.trim().parse()?)
}

/// Whether `base` has the changes of `sha` already: a merge of `sha` into
/// `base` changes no file. That is so after a squash merge, a rebase or a
/// cherry-pick, where `base` has other commits with the same changes. The
/// merge runs in memory (Git 2.38 or later) and only writes trees that no
/// ref points at. False on a conflict, and when unsure.
pub fn changes_in(repo: &Repo, sha: &str, base: &str) -> bool {
    let merged = repo.git(&["merge-tree", "--write-tree", base, sha]);
    let base_tree = repo.git(&["rev-parse", format!("{base}^{{tree}}").as_str()]);
    match (merged, base_tree) {
        (Ok(m), Ok(b)) => m.lines().next().map(str::trim) == Some(b.trim()),
        _ => false,
    }
}

/// Delete the local branch `name` for a cleanup, after the worktree that
/// has it checked out (with `force`, also when that worktree has changes).
/// When the branch does not point at `sha` any more, nothing is deleted:
/// a commit since the user saw the list is not lost.
pub fn delete_stale_branch(
    repo: &Repo,
    name: &str,
    sha: &str,
    worktree: Option<(&Path, bool)>,
) -> Result<()> {
    let refname = format!("refs/heads/{name}");
    let now = repo
        .git(&["rev-parse", "-q", "--verify", refname.as_str()])
        .map_err(|_| anyhow!("{name} is gone already."))?;
    if now.trim() != sha {
        bail!("{name} has new commits.");
    }
    if let Some((path, force)) = worktree {
        remove_worktree(repo, path, force)?;
    }
    // Forced: a plain delete compares with HEAD or the upstream, and the
    // caller compared with the base branch.
    delete_branch(repo, name, true)
}

/// The remote and the branch name on it for a remote-tracking ref such as
/// `refs/remotes/origin/feature/x`. Remote names can contain slashes, so the
/// longest remote that matches wins.
pub fn remote_branch(repo: &Repo, refname: &str) -> Result<(String, String)> {
    let rest = refname
        .strip_prefix("refs/remotes/")
        .ok_or_else(|| anyhow!("{refname} is not a remote branch."))?;
    repo.git(&["remote"])?
        .lines()
        .filter_map(|r| Some((r, rest.strip_prefix(r)?.strip_prefix('/')?)))
        .max_by_key(|(r, _)| r.len())
        .map(|(r, b)| (r.to_string(), b.to_string()))
        .ok_or_else(|| anyhow!("No remote of this repository has {rest}."))
}

/// Delete a branch on its remote, and its remote-tracking ref. When the
/// remote has no such branch any more, delete only the stale ref.
pub fn delete_remote_branch(repo: &Repo, refname: &str) -> Result<()> {
    let (remote, branch) = remote_branch(repo, refname)?;
    // The full name, so a tag with the same name cannot make it ambiguous.
    let spec = format!("refs/heads/{branch}");
    match repo.git_net(&["push", remote.as_str(), "--delete", spec.as_str()]) {
        Ok(_) => Ok(()),
        Err(e) if e.to_string().contains("remote ref does not exist") => {
            repo.git(&["update-ref", "-d", refname]).map(|_| ())
        }
        Err(e) => Err(e),
    }
}

/// Remote names with their fetch URLs.
pub fn remotes(repo: &Repo) -> Result<Vec<(String, String)>> {
    let out = repo.git(&["remote", "-v"])?;
    let mut list: Vec<(String, String)> = out
        .lines()
        .filter(|l| l.ends_with("(fetch)"))
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.to_string(), it.next()?.to_string()))
        })
        .collect();
    list.dedup();
    Ok(list)
}

pub fn fetch_refspec(repo: &Repo, remote: &str, spec: &str) -> Result<()> {
    repo.git_net(&["fetch", "--no-tags", remote, spec])
        .map(|_| ())
}

/// The remote of `branch`, else `origin`, else the first remote.
pub(super) fn remote_of(repo: &Repo, branch: Option<&str>) -> Result<String> {
    if let Some(branch) = branch {
        let key = format!("branch.{branch}.remote");
        if let Ok(r) = repo.git(&["config", "--get", key.as_str()]) {
            return Ok(r.trim().to_string());
        }
    }
    let names: Vec<String> = remotes(repo)?.into_iter().map(|(n, _)| n).collect();
    names
        .iter()
        .find(|n| *n == "origin")
        .or(names.first())
        .cloned()
        .ok_or_else(|| anyhow!("This repository has no remote."))
}

/// Push a branch and set its upstream (to the first remote without one).
pub fn push_branch(repo: &Repo, branch: &str) -> Result<()> {
    let remote = remote_of(repo, Some(branch))?;
    repo.git_net(&["push", "-u", remote.as_str(), branch])
        .map(|_| ())
}

/// An error message for a bad or a taken tag name, or None when the name
/// is free.
pub fn check_tag_name(repo: &Repo, name: &str) -> Option<String> {
    if name.trim().is_empty() {
        return Some("Enter a tag name.".into());
    }
    let full = format!("refs/tags/{name}");
    if repo.git(&["check-ref-format", full.as_str()]).is_err() {
        return Some(format!("\"{name}\" is not a valid tag name."));
    }
    repo.git(&["rev-parse", "-q", "--verify", full.as_str()])
        .is_ok()
        .then(|| format!("The tag {name} exists already."))
}

pub fn create_tag(repo: &Repo, name: &str, sha: &str) -> Result<()> {
    repo.git(&["tag", name, sha]).map(|_| ())
}

pub fn delete_tag(repo: &Repo, name: &str) -> Result<()> {
    repo.git(&["tag", "-d", name]).map(|_| ())
}

/// Push a tag to the remote of the checked-out branch, else to `origin`,
/// else to the first remote. Returns the remote.
pub fn push_tag(repo: &Repo, name: &str, head: &HeadInfo) -> Result<String> {
    let remote = remote_of(repo, head.branch.as_deref())?;
    let spec = format!("refs/tags/{name}");
    repo.git_net(&["push", remote.as_str(), spec.as_str()])?;
    Ok(remote)
}

pub fn fetch(repo: &Repo) -> Result<String> {
    repo.git_net(&["fetch", "--all", "--prune"])
}

pub fn pull(repo: &Repo) -> Result<String> {
    repo.git_net(&["pull"])
}

pub fn push(repo: &Repo, head: &HeadInfo) -> Result<String> {
    if head.upstream.is_some() {
        return repo.git_net(&["push"]);
    }
    let remote = repo
        .git(&["remote"])?
        .lines()
        .next()
        .map(str::to_string)
        .ok_or_else(|| anyhow!("This repository has no remote."))?;
    repo.git_net(&["push", "-u", remote.as_str(), "HEAD"])
}

/// The branch that other branches start from: the default branch of a
/// remote (origin first), as the local branch of that name when there is
/// one. Else `main` or `master`. A full ref name.
pub fn base_branch(repo: &Repo) -> Option<String> {
    let exists = |r: &str| repo.git(&["rev-parse", "-q", "--verify", r]).is_ok();
    let mut names: Vec<String> = repo
        .git(&["remote"])
        .map(|s| s.lines().map(str::to_string).collect())
        .unwrap_or_default();
    names.sort_by_key(|n| n != "origin");
    for remote in names {
        let head = format!("refs/remotes/{remote}/HEAD");
        let Ok(target) = repo.git(&["symbolic-ref", "-q", head.as_str()]) else {
            continue;
        };
        let target = target.trim();
        let Some(name) = target.strip_prefix(&format!("refs/remotes/{remote}/")) else {
            continue;
        };
        let local = format!("refs/heads/{name}");
        return Some(if exists(&local) {
            local
        } else {
            target.to_string()
        });
    }
    ["refs/heads/main", "refs/heads/master"]
        .into_iter()
        .find(|r| exists(r))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_util::*;

    #[test]
    fn tags_are_made_checked_pushed_and_deleted() {
        let t = temp_repo("tags");
        let r = &t.0;
        let one = commit_file(r, "a.txt", "one", "one");
        assert!(check_tag_name(r, "v1.0").is_none());
        assert!(check_tag_name(r, "").is_some());
        assert!(check_tag_name(r, "bad..name").is_some());
        create_tag(r, "v1.0", &one).unwrap();
        assert_eq!(
            check_tag_name(r, "v1.0").as_deref(),
            Some("The tag v1.0 exists already.")
        );

        let remote = r.root.with_extension("remote.git");
        let _ = std::fs::remove_dir_all(&remote);
        run_in(&r.root, &["init", "-q", "--bare", remote.to_str().unwrap()]).unwrap();
        r.git(&["remote", "add", "origin", remote.to_str().unwrap()])
            .unwrap();
        assert_eq!(push_tag(r, "v1.0", &head(r)).unwrap(), "origin");
        let pushed = run_in(&remote, &["tag", "--list"]).unwrap();
        let _ = std::fs::remove_dir_all(&remote);
        assert_eq!(pushed.trim(), "v1.0");

        delete_tag(r, "v1.0").unwrap();
        assert!(check_tag_name(r, "v1.0").is_none());
    }

    #[test]
    fn branch_create_rename_delete() {
        let t = temp_repo("branches");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        assert!(check_branch_name(r, "feature/ok").is_none());
        assert!(check_branch_name(r, "bad..name").is_some());
        create_branch(r, "topic", None, true).unwrap();
        assert_eq!(head(r).branch.as_deref(), Some("topic"));
        commit_file(r, "b.txt", "topic", "topic work");
        r.git(&["switch", "-q", "main"]).unwrap();
        rename_branch(r, "topic", "topic2").unwrap();
        // Not merged: a plain delete refuses, a forced one works.
        let err = delete_branch(r, "topic2", false).unwrap_err().to_string();
        assert!(err.contains("not fully merged"), "{err}");
        delete_branch(r, "topic2", true).unwrap();
        assert!(branches(r).unwrap().iter().all(|b| b.name != "topic2"));
    }

    #[test]
    fn delete_remote_branches() {
        let origin = temp_repo("remote-origin");
        let t = temp_repo("remote-clone");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        let url = origin.0.root.to_string_lossy().into_owned();
        r.git(&["remote", "add", "origin", url.as_str()]).unwrap();
        r.git(&["push", "-q", "origin", "main:feature/x", "main:gone"])
            .unwrap();
        r.git(&["fetch", "-q", "origin"]).unwrap();
        let remote_names = |r: &Repo| -> Vec<String> {
            branches(r)
                .unwrap()
                .into_iter()
                .filter(|b| b.kind == RefKind::Remote)
                .map(|b| b.name)
                .collect()
        };
        assert_eq!(
            remote_branch(r, "refs/remotes/origin/feature/x").unwrap(),
            ("origin".into(), "feature/x".into())
        );

        delete_remote_branch(r, "refs/remotes/origin/feature/x").unwrap();
        assert!(
            origin
                .0
                .git(&["rev-parse", "-q", "--verify", "refs/heads/feature/x"])
                .is_err()
        );
        assert_eq!(remote_names(r), ["origin/gone"]);

        // Someone else deleted it already: only the stale ref goes.
        origin.0.git(&["branch", "-D", "gone"]).unwrap();
        delete_remote_branch(r, "refs/remotes/origin/gone").unwrap();
        assert!(remote_names(r).is_empty());
    }

    #[test]
    fn merged_and_gone_branches_and_their_cleanup() {
        let origin = temp_repo("cleanup-origin");
        let t = temp_repo("cleanup");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        let url = origin.0.root.to_string_lossy().into_owned();
        r.git(&["remote", "add", "origin", url.as_str()]).unwrap();
        // merged: its commit is in main now.
        r.git(&["switch", "-q", "-c", "merged"]).unwrap();
        commit_file(r, "b.txt", "merged", "merged work");
        r.git(&["switch", "-q", "main"]).unwrap();
        r.git(&["merge", "-q", "--no-ff", "-m", "merge", "merged"])
            .unwrap();
        // gone: pushed, then its remote branch was deleted (as GitHub does
        // after a squash merge), so main does not have its commit.
        r.git(&["switch", "-q", "-c", "gone"]).unwrap();
        let gone_sha = commit_file(r, "c.txt", "gone", "gone work");
        r.git(&["push", "-q", "-u", "origin", "gone"]).unwrap();
        origin.0.git(&["branch", "-D", "gone"]).unwrap();
        r.git(&["fetch", "-q", "--prune", "origin"]).unwrap();
        // squashed: gone too, and main has its changes in another commit.
        r.git(&["switch", "-q", "-c", "squashed", "main"]).unwrap();
        let squashed_sha = commit_file(r, "e.txt", "squashed", "squashed work");
        r.git(&["push", "-q", "-u", "origin", "squashed"]).unwrap();
        r.git(&["switch", "-q", "main"]).unwrap();
        r.git(&["merge", "-q", "--squash", "squashed"]).unwrap();
        r.git(&["commit", "-q", "-m", "squash"]).unwrap();
        origin.0.git(&["branch", "-D", "squashed"]).unwrap();
        r.git(&["fetch", "-q", "--prune", "origin"]).unwrap();
        // open: work that is not merged anywhere.
        r.git(&["switch", "-q", "-c", "open", "main"]).unwrap();
        commit_file(r, "d.txt", "open", "open work");
        r.git(&["switch", "-q", "main"]).unwrap();

        let list = branches(r).unwrap();
        let get = |n: &str| list.iter().find(|b| b.name == n).unwrap().clone();
        assert!(get("gone").gone);
        assert!(!get("merged").gone && !get("open").gone && !get("main").gone);
        assert_eq!(get("gone").sha, gone_sha);
        let merged = merged_branches(r, "refs/heads/main").unwrap();
        assert!(merged.contains("refs/heads/merged") && merged.contains("refs/heads/main"));
        assert!(!merged.contains("refs/heads/gone") && !merged.contains("refs/heads/open"));
        assert_eq!(commits_not_in(r, &gone_sha, "refs/heads/main").unwrap(), 1);
        assert_eq!(
            commits_not_in(r, &get("merged").sha, "refs/heads/main").unwrap(),
            0
        );
        assert!(get("squashed").gone);
        assert_eq!(
            commits_not_in(r, &squashed_sha, "refs/heads/main").unwrap(),
            1
        );
        assert!(changes_in(r, &squashed_sha, "refs/heads/main"));
        assert!(has_commit(r, &squashed_sha) && !has_commit(r, &"0".repeat(40)));
        assert!(is_ancestor(r, &get("merged").sha, "refs/heads/main"));
        assert!(!is_ancestor(r, &gone_sha, "refs/heads/main"));
        assert!(!changes_in(r, &gone_sha, "refs/heads/main"));
        assert!(!changes_in(r, &get("open").sha, "refs/heads/main"));

        // A branch with a worktree: the worktree goes first.
        let wt_path = r.root.join("merged-wt");
        let wt_arg = wt_path.to_string_lossy().into_owned();
        r.git(&["worktree", "add", "-q", wt_arg.as_str(), "merged"])
            .unwrap();
        delete_stale_branch(r, "merged", &get("merged").sha, Some((&wt_path, false))).unwrap();
        assert!(!wt_path.exists());
        assert_eq!(worktrees(r).unwrap().len(), 1);

        // A branch that moved after the list loaded stays.
        commit_file(r, "a.txt", "more", "main moves");
        r.git(&["switch", "-q", "gone"]).unwrap();
        commit_file(r, "c.txt", "late", "late work");
        r.git(&["switch", "-q", "main"]).unwrap();
        let err = delete_stale_branch(r, "gone", &gone_sha, None).unwrap_err();
        assert!(err.to_string().contains("new commits"), "{err}");
        let late = branches(r)
            .unwrap()
            .into_iter()
            .find(|b| b.name == "gone")
            .unwrap();
        // Forced: git would refuse, as main does not have the commits.
        delete_stale_branch(r, "gone", &late.sha, None).unwrap();
        let names: Vec<String> = branches(r)
            .unwrap()
            .into_iter()
            .filter(|b| b.kind == RefKind::Local)
            .map(|b| b.name)
            .collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&"main".to_string()) && names.contains(&"open".to_string()));
        let config = r
            .git(&["config", "--get-regexp", "^branch\\."])
            .unwrap_or_default();
        assert!(!config.contains("branch.gone."), "{config}");
    }
}
