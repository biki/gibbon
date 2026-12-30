//! Stash.

use super::*;

#[derive(Clone, Debug)]
pub struct Stash {
    pub index: usize,
    /// Its commit. The index of a stash changes, this does not.
    pub sha: String,
    /// The reflog subject: "On main: message" or "WIP on main: abc123 subject".
    pub message: String,
    pub time: i64,
}

impl Stash {
    pub fn refname(&self) -> String {
        format!("stash@{{{}}}", self.index)
    }

    /// The message without git's "On branch:" prefix.
    pub fn title(&self) -> &str {
        let m = self.message.as_str();
        match m.split_once(": ") {
            Some((head, rest)) if head.starts_with("On ") => rest,
            Some((head, rest)) if head.starts_with("WIP on ") => {
                // "abc1234 subject": drop the short sha.
                rest.split_once(' ').map(|(_, s)| s).unwrap_or(rest)
            }
            _ => m,
        }
    }

    /// The branch the stash was made on.
    pub fn branch(&self) -> Option<&str> {
        let head = self.message.split_once(": ")?.0;
        head.strip_prefix("WIP on ")
            .or_else(|| head.strip_prefix("On "))
    }
}

pub fn stashes(repo: &Repo) -> Result<Vec<Stash>> {
    let out = repo.git(&["stash", "list", "--format=%gd%x1f%gs%x1f%ct%x1f%H"])?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\x1f').collect();
            let index = f
                .first()?
                .strip_prefix("stash@{")?
                .strip_suffix('}')?
                .parse()
                .ok()?;
            Some(Stash {
                index,
                message: f.get(1)?.to_string(),
                time: f.get(2)?.parse().unwrap_or(0),
                sha: f.get(3)?.to_string(),
            })
        })
        .collect())
}

/// Stash every change, new files included.
pub fn stash_push(repo: &Repo, message: &str) -> Result<String> {
    let mut args = vec!["stash", "push", "--include-untracked"];
    if !message.trim().is_empty() {
        args.extend(["-m", message.trim()]);
    }
    repo.git(&args)
}

pub fn stash_apply(repo: &Repo, index: usize, pop: bool) -> Result<String> {
    let r = format!("stash@{{{index}}}");
    repo.git(&["stash", if pop { "pop" } else { "apply" }, r.as_str()])
}

pub fn stash_drop(repo: &Repo, index: usize) -> Result<String> {
    let r = format!("stash@{{{index}}}");
    repo.git(&["stash", "drop", r.as_str()])
}

/// A stash as a commit: its message, time and full diff, new files included.
pub fn stash_detail(repo: &Repo, stash: &Stash) -> Result<CommitDetail> {
    // Not by its index: another stash can have it by now.
    let r = &stash.sha;
    let header = repo.git(&["log", "-1", "--format=%H%x1f%an%x1f%ae%x1f%at", r])?;
    let f: Vec<&str> = header.trim_end().splitn(4, '\x1f').collect();
    if f.len() < 4 {
        bail!("unexpected git log output for {r}");
    }
    let patch = repo.git(&[
        "stash",
        "show",
        "-p",
        "--include-untracked",
        "--no-color",
        "-M",
        r,
    ])?;
    let time = f[3].parse().unwrap_or(stash.time);
    Ok(CommitDetail {
        sha: f[0].to_string(),
        parents: vec![],
        author: f[1].to_string(),
        email: f[2].to_string(),
        time,
        committer: f[1].to_string(),
        commit_time: time,
        message: stash.title().to_string(),
        files: parse_patch(&patch),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_util::*;

    #[test]
    fn stash_round_trip() {
        let t = two_hunk_repo("stash");
        let r = &t.0;
        std::fs::write(r.root.join("new.txt"), "fresh\n").unwrap();
        stash_push(r, "half done").unwrap();
        assert!(status(r).unwrap().is_empty());
        let list = stashes(r).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title(), "half done");
        assert_eq!(list[0].branch(), Some("main"));
        let d = stash_detail(r, &list[0]).unwrap();
        let paths: Vec<&str> = d.files.iter().map(|f| f.path.as_str()).collect();
        assert!(
            paths.contains(&"n.txt") && paths.contains(&"new.txt"),
            "{paths:?}"
        );
        assert_eq!(d.sha, list[0].sha);
        stash_apply(r, 0, true).unwrap();
        assert!(stashes(r).unwrap().is_empty());
        assert_eq!(status(r).unwrap().len(), 2);
    }

    #[test]
    fn a_stash_stays_the_same_when_its_index_moves() {
        let t = two_hunk_repo("stash-index");
        let r = &t.0;
        stash_push(r, "first").unwrap();
        let first = stashes(r).unwrap().remove(0);
        std::fs::write(r.root.join("other.txt"), "x\n").unwrap();
        stash_push(r, "second").unwrap();
        // The second stash has index 0 now.
        let d = stash_detail(r, &first).unwrap();
        assert_eq!(d.sha, first.sha);
        assert_eq!(d.files[0].path, "n.txt");
        assert_eq!(stashes(r).unwrap()[1].sha, first.sha);
    }
}
