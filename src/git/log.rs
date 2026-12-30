//! History.

use super::*;

#[derive(Clone, Debug)]
pub struct RefLabel {
    pub name: String,
    pub kind: RefKind,
    /// HEAD points here (`HEAD -> main`).
    pub head: bool,
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub sha: String,
    pub parents: Vec<String>,
    pub author: String,
    pub time: i64,
    pub subject: String,
    pub refs: Vec<RefLabel>,
    /// In the history of one file: the path of the file in this commit,
    /// which is another path before a rename.
    pub path: Option<String>,
}

impl Commit {
    pub fn short(&self) -> &str {
        &self.sha[..self.sha.len().min(7)]
    }
    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }
}

/// What the history view shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogTarget {
    /// The checked-out branch.
    Head,
    /// Another branch or tag, by full ref name.
    Ref(String),
    /// Every branch, remote and tag.
    All,
}

/// The commits that a log keeps: those that change `paths`. With one path,
/// `follow` keeps the commits from before a rename of that file too.
#[derive(Clone, Copy, Default)]
pub struct PathFilter<'a> {
    pub paths: &'a [String],
    pub follow: bool,
}

impl PathFilter<'_> {
    /// Git follows a file only when the log has one path.
    fn follows(&self) -> bool {
        self.follow && self.paths.len() == 1
    }
}

/// The arguments of `git log` for `target` in `format`, with `limit` as
/// `-n<count>`. With paths, the log has only the commits that change
/// them, and the parents of each are the nearest such commits, as
/// `git log --parents -- <paths>` shows them.
pub(super) fn log_args<'a>(
    target: &'a LogTarget,
    filter: PathFilter<'a>,
    format: &'a str,
    limit: &'a str,
) -> Vec<&'a str> {
    let mut args = vec!["log", "--topo-order", "--no-color", limit, format];
    match target {
        LogTarget::Head => args.push("HEAD"),
        LogTarget::Ref(r) => args.push(r.as_str()),
        LogTarget::All => args.extend(["--branches", "--remotes", "--tags", "HEAD"]),
    }
    if !filter.paths.is_empty() {
        args.push("--parents");
        if filter.follows() {
            args.push("--follow");
        }
        args.push("--");
        args.extend(filter.paths.iter().map(String::as_str));
    }
    args
}

pub fn log(repo: &Repo, target: &LogTarget, filter: PathFilter) -> Result<Vec<Commit>> {
    log_part(repo, target, filter, LOG_LIMIT)
}

/// The first commits of `log`, at most `LOG_START`. Git gives them long
/// before the whole log.
pub fn log_start(repo: &Repo, target: &LogTarget) -> Result<Vec<Commit>> {
    log_part(repo, target, PathFilter::default(), LOG_START)
}

fn log_part(
    repo: &Repo,
    target: &LogTarget,
    filter: PathFilter,
    limit: usize,
) -> Result<Vec<Commit>> {
    let limit = format!("-n{limit}");
    let format = "--format=%H%x1f%P%x1f%an%x1f%at%x1f%D%x1f%s%x1e";
    let mut args = log_args(target, filter, format, &limit);
    args.insert(1, "--decorate=full");
    let out = match repo.git(&args) {
        Ok(out) => out,
        // A new repository has no commits yet.
        Err(e) if e.to_string().contains("does not have any commits") => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut commits: Vec<Commit> = out
        .split('\x1e')
        .filter_map(|rec| {
            let rec = rec.trim_start_matches('\n');
            let f: Vec<&str> = rec.split('\x1f').collect();
            if f.len() < 6 {
                return None;
            }
            Some(Commit {
                sha: f[0].to_string(),
                parents: f[1].split_whitespace().map(str::to_string).collect(),
                author: f[2].to_string(),
                time: f[3].parse().unwrap_or(0),
                refs: parse_decorations(f[4]),
                subject: f[5].to_string(),
                path: None,
            })
        })
        .collect();
    if filter.follows() {
        let paths = followed_paths(repo, target, filter, &limit)?;
        link_followed(&mut commits);
        for c in &mut commits {
            c.path = paths.get(&c.sha).cloned();
        }
    }
    Ok(commits)
}

/// Whether `path` is a file in the tip of `target`, not a folder.
pub fn is_file(repo: &Repo, target: &LogTarget, path: &str) -> bool {
    let tip = match target {
        LogTarget::Ref(r) => r.as_str(),
        LogTarget::Head | LogTarget::All => "HEAD",
    };
    repo.git(&["cat-file", "-t", &format!("{tip}:{path}")])
        .is_ok_and(|kind| kind.trim() == "blob")
}

/// With `--follow`, Git does not rewrite the parents to the commits of the
/// log: the commit of a rename keeps its real parent. Link each commit
/// whose parents are not in the log to the next commit instead.
pub(super) fn link_followed(commits: &mut [Commit]) {
    let shown: HashSet<String> = commits.iter().map(|c| c.sha.clone()).collect();
    let next: Vec<Option<String>> = commits
        .iter()
        .skip(1)
        .map(|c| Some(c.sha.clone()))
        .chain([None])
        .collect();
    for (c, next) in commits.iter_mut().zip(next) {
        c.parents.retain(|p| shown.contains(p));
        if c.parents.is_empty() {
            c.parents.extend(next);
        }
    }
}

/// The path of the followed file in each commit of the log, by SHA.
pub(super) fn followed_paths(
    repo: &Repo,
    target: &LogTarget,
    filter: PathFilter,
    limit: &str,
) -> Result<HashMap<String, String>> {
    let mut args = log_args(target, filter, "--format=%x1e%H", limit);
    args.insert(1, "--name-only");
    let out = repo.git(&args)?;
    Ok(out
        .split('\x1e')
        .filter_map(|rec| {
            let mut lines = rec.lines().filter(|l| !l.is_empty());
            let sha = lines.next()?;
            Some((sha.to_string(), lines.next()?.to_string()))
        })
        .collect())
}

/// The author email and the whole message of each commit of the log that
/// `log` loads with the same arguments, by SHA. A search reads them: the
/// log itself has only the subjects.
pub fn messages(
    repo: &Repo,
    target: &LogTarget,
    filter: PathFilter,
) -> Result<HashMap<String, (String, String)>> {
    let limit = format!("-n{LOG_LIMIT}");
    let args = log_args(target, filter, "--format=%H%x1f%ae%x1f%B%x1e", &limit);
    let out = match repo.git(&args) {
        Ok(out) => out,
        Err(e) if e.to_string().contains("does not have any commits") => return Ok(HashMap::new()),
        Err(e) => return Err(e),
    };
    Ok(out
        .split('\x1e')
        .filter_map(|rec| {
            let mut f = rec.trim_start_matches('\n').splitn(3, '\x1f');
            let (sha, email, message) = (f.next()?, f.next()?, f.next()?);
            Some((sha.to_string(), (email.to_string(), message.to_string())))
        })
        .collect())
}

pub(super) fn parse_decorations(d: &str) -> Vec<RefLabel> {
    let mut out = Vec::new();
    for part in d.split(", ").map(str::trim).filter(|s| !s.is_empty()) {
        let (head, name) = match part.strip_prefix("HEAD -> ") {
            Some(rest) => (true, rest),
            None => (false, part),
        };
        if name == "HEAD" {
            continue;
        }
        let label = if let Some(t) = name.strip_prefix("tag: refs/tags/") {
            RefLabel {
                name: t.to_string(),
                kind: RefKind::Tag,
                head,
            }
        } else if let Some(b) = name.strip_prefix("refs/heads/") {
            RefLabel {
                name: b.to_string(),
                kind: RefKind::Local,
                head,
            }
        } else if let Some(r) = name.strip_prefix("refs/remotes/") {
            if r.ends_with("/HEAD") {
                continue;
            }
            RefLabel {
                name: r.to_string(),
                kind: RefKind::Remote,
                head,
            }
        } else {
            continue;
        };
        out.push(label);
    }
    out
}

/// How a commit of another branch relates to the checked-out branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickState {
    /// Not in HEAD: can be picked.
    Pickable,
    /// Not in HEAD, but HEAD already has the same change (an earlier pick).
    AlreadyPicked,
}

/// For the commits of `refname` that HEAD does not contain: whether HEAD has
/// an equivalent patch. Commits missing from the map are already in HEAD.
pub fn pick_states(repo: &Repo, refname: &str) -> Result<HashMap<String, PickState>> {
    let range = format!("HEAD..{refname}");
    let mut map: HashMap<String, PickState> = repo
        .git(&["rev-list", range.as_str()])?
        .lines()
        .map(|s| (s.trim().to_string(), PickState::Pickable))
        .collect();
    let sym = format!("HEAD...{refname}");
    let marked = repo.git(&[
        "rev-list",
        "--cherry-mark",
        "--right-only",
        "--no-merges",
        sym.as_str(),
    ])?;
    for line in marked.lines() {
        if let Some(sha) = line.strip_prefix('=') {
            map.insert(sha.trim().to_string(), PickState::AlreadyPicked);
        }
    }
    Ok(map)
}

/// Apply `shas` (oldest first) on top of HEAD. With `merges`, merge
/// commits apply their changes against the first parent (`-m 1`); git
/// accepts that for the plain commits in the same list.
pub fn cherry_pick(repo: &Repo, shas: &[String], merges: bool) -> Result<String> {
    let mut args = vec!["cherry-pick", "-x"];
    if merges {
        args.extend(["-m", "1"]);
    }
    args.extend(shas.iter().map(String::as_str));
    repo.git(&args)
}

/// Make a commit on top of HEAD that undoes `sha`. A merge commit is
/// undone against its first parent. The log of a path search can hide the
/// second parent of a merge, so this asks Git.
pub fn revert(repo: &Repo, sha: &str) -> Result<String> {
    let second = format!("{sha}^2");
    let merge = repo
        .git(&["rev-parse", "-q", "--verify", second.as_str()])
        .is_ok();
    let mut args = vec!["revert", "--no-edit"];
    if merge {
        args.extend(["-m", "1"]);
    }
    args.push(sha);
    repo.git(&args)
}

/// What a reset does with the changes of the commits that leave the
/// branch, and with the uncommitted changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    /// Keep them, staged.
    Soft,
    /// Keep them, not staged.
    Mixed,
    /// Throw them away.
    Hard,
}

/// Move the checked-out branch to `sha`.
pub fn reset(repo: &Repo, sha: &str, mode: ResetMode) -> Result<String> {
    let flag = match mode {
        ResetMode::Soft => "--soft",
        ResetMode::Mixed => "--mixed",
        ResetMode::Hard => "--hard",
    };
    repo.git(&["reset", "-q", flag, sha])
}

/// The whole message of the last commit.
pub fn last_message(repo: &Repo) -> Result<String> {
    Ok(repo
        .git(&["log", "-1", "--format=%B"])?
        .trim_end()
        .to_string())
}

/// Replace the last commit with one that has `message` and the staged
/// changes too.
pub fn amend(repo: &Repo, message: &str) -> Result<String> {
    if message.trim().is_empty() {
        bail!("The commit message is empty.");
    }
    run_with_stdin(&repo.root, &["commit", "--amend", "-F", "-"], message)
}

/// An operation that stopped on a conflict and waits for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paused {
    CherryPick,
    Rebase,
    Merge,
    Revert,
}

impl Paused {
    pub fn name(self) -> &'static str {
        match self {
            Paused::CherryPick => "Cherry-pick",
            Paused::Rebase => "Rebase",
            Paused::Merge => "Merge",
            Paused::Revert => "Revert",
        }
    }

    /// Merges have no skip.
    pub fn can_skip(self) -> bool {
        self != Paused::Merge
    }
}

pub fn paused(repo: &Repo) -> Option<Paused> {
    let dir = git_dir(repo).ok()?;
    if dir.join("rebase-merge").exists() || dir.join("rebase-apply").exists() {
        Some(Paused::Rebase)
    } else if dir.join("CHERRY_PICK_HEAD").exists() {
        Some(Paused::CherryPick)
    } else if dir.join("REVERT_HEAD").exists() {
        Some(Paused::Revert)
    } else if dir.join("MERGE_HEAD").exists() {
        Some(Paused::Merge)
    } else {
        None
    }
}

/// Keep the messages git prepared; never open an editor.
pub(super) const NO_EDITOR: &[(&str, &str)] = &[("GIT_EDITOR", "true")];

pub fn continue_paused(repo: &Repo, p: Paused) -> Result<String> {
    let args: &[&str] = match p {
        Paused::CherryPick => &["cherry-pick", "--continue"],
        Paused::Revert => &["revert", "--continue"],
        Paused::Rebase => &["rebase", "--continue"],
        Paused::Merge => &["commit", "--no-edit"],
    };
    run_env(&repo.root, args, NO_EDITOR)
}

pub fn skip_paused(repo: &Repo, p: Paused) -> Result<String> {
    let args: &[&str] = match p {
        Paused::CherryPick => &["cherry-pick", "--skip"],
        Paused::Revert => &["revert", "--skip"],
        Paused::Rebase => &["rebase", "--skip"],
        Paused::Merge => bail!("A merge cannot skip."),
    };
    run_env(&repo.root, args, NO_EDITOR)
}

pub fn abort_paused(repo: &Repo, p: Paused) -> Result<String> {
    let args: &[&str] = match p {
        Paused::CherryPick => &["cherry-pick", "--abort"],
        Paused::Revert => &["revert", "--abort"],
        Paused::Rebase => &["rebase", "--abort"],
        Paused::Merge => &["merge", "--abort"],
    };
    repo.git(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_util::*;

    #[test]
    fn pick_states_and_cherry_pick() {
        let t = temp_repo("pick");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        r.git(&["switch", "-q", "-c", "feature"]).unwrap();
        let f1 = commit_file(r, "b.txt", "one", "feature one");
        let f2 = commit_file(r, "c.txt", "two", "feature two");
        let f3 = commit_file(r, "d.txt", "three", "feature three");
        r.git(&["switch", "-q", "main"]).unwrap();
        // main picked f2 earlier: a different commit with the same patch.
        r.git(&["cherry-pick", &f2]).unwrap();

        let states = pick_states(r, "refs/heads/feature").unwrap();
        assert_eq!(states.get(&f1), Some(&PickState::Pickable));
        assert_eq!(states.get(&f2), Some(&PickState::AlreadyPicked));
        assert_eq!(states.get(&f3), Some(&PickState::Pickable));
        assert_eq!(states.len(), 3, "the shared base is in HEAD");

        // Pick f3 then f1 as the UI orders them: oldest first.
        cherry_pick(r, &[f1, f3], false).unwrap();
        assert_eq!(head(r).branch.as_deref(), Some("main"));
        let subjects: Vec<String> = log(r, &LogTarget::Head, PathFilter::default())
            .unwrap()
            .into_iter()
            .map(|c| c.subject)
            .collect();
        assert_eq!(
            &subjects[..3],
            ["feature three", "feature one", "feature two"]
        );
        let states = pick_states(r, "refs/heads/feature").unwrap();
        assert!(states.values().all(|s| *s == PickState::AlreadyPicked));
    }

    #[test]
    fn log_of_paths_and_messages() {
        let t = temp_repo("search");
        let r = &t.0;
        let a = commit_file(r, "a.txt", "one", "add a");
        commit_file(r, "b.txt", "one", "add b");
        let c = commit_file(r, "a.txt", "two", "change a\n\nWith a body.");

        let paths = ["a.txt".to_string()];
        let filter = PathFilter {
            paths: &paths,
            follow: false,
        };
        let only_a = log(r, &LogTarget::Head, filter).unwrap();
        let shas: Vec<&str> = only_a.iter().map(|c| c.sha.as_str()).collect();
        assert_eq!(shas, [c.as_str(), a.as_str()]);
        assert_eq!(only_a[0].parents, [a], "the parent skips b");

        let m = messages(r, &LogTarget::Head, PathFilter::default()).unwrap();
        assert_eq!(m.len(), 3);
        assert_eq!(m[&c].0, "test@example.com");
        assert!(m[&c].1.contains("With a body."));
    }

    #[test]
    fn revert_and_reset() {
        let t = temp_repo("undo");
        let r = &t.0;
        let one = commit_file(r, "a.txt", "one", "one");
        let two = commit_file(r, "a.txt", "two", "two");
        revert(r, &two).unwrap();
        assert_eq!(subjects(r)[0], "Revert \"two\"");
        assert_eq!(
            std::fs::read_to_string(r.root.join("a.txt")).unwrap(),
            "one\n"
        );

        reset(r, &two, ResetMode::Hard).unwrap();
        assert_eq!(subjects(r), ["two", "one"]);
        reset(r, &one, ResetMode::Soft).unwrap();
        assert_eq!(status(r).unwrap()[0].staged, Some(Change::Modified));
        reset(r, &one, ResetMode::Mixed).unwrap();
        let st = status(r).unwrap();
        assert_eq!(
            (st[0].staged, st[0].unstaged),
            (None, Some(Change::Modified))
        );
    }

    #[test]
    fn amend_the_last_commit() {
        let t = temp_repo("amend");
        let r = &t.0;
        commit_file(r, "a.txt", "one", "one");
        std::fs::write(r.root.join("a.txt"), "one\ntwo\n").unwrap();
        stage(r, &["a.txt".into()]).unwrap();
        assert_eq!(last_message(r).unwrap(), "one");
        amend(r, "one and two\n\nBody.").unwrap();
        assert_eq!(subjects(r), ["one and two"]);
        assert_eq!(last_message(r).unwrap(), "one and two\n\nBody.");
        assert!(status(r).unwrap().is_empty());
        assert!(amend(r, "  ").is_err());
    }

    #[test]
    fn log_of_a_file_follows_its_renames() {
        let t = temp_repo("follow");
        let r = &t.0;
        let a = commit_file(r, "a.txt", "one\ntwo\nthree", "add a");
        commit_file(r, "b.txt", "other", "add b");
        r.git(&["mv", "a.txt", "c.txt"]).unwrap();
        r.git(&["commit", "-q", "-m", "rename a"]).unwrap();
        let c = commit_file(r, "c.txt", "four", "change c");

        let paths = ["c.txt".to_string()];
        let mut filter = PathFilter {
            paths: &paths,
            follow: false,
        };
        assert_eq!(log(r, &LogTarget::Head, filter).unwrap().len(), 2);
        filter.follow = true;
        let list = log(r, &LogTarget::Head, filter).unwrap();
        let subjects: Vec<&str> = list.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(subjects, ["change c", "rename a", "add a"]);
        assert_eq!(list[0].sha, c);
        assert_eq!(list[1].parents, [a], "the rename links to the next commit");
        let files: Vec<Option<&str>> = list.iter().map(|c| c.path.as_deref()).collect();
        assert_eq!(files, [Some("c.txt"), Some("c.txt"), Some("a.txt")]);
    }

    #[test]
    fn conflicting_pick_can_be_aborted() {
        let t = temp_repo("conflict");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        r.git(&["switch", "-q", "-c", "feature"]).unwrap();
        let f = commit_file(r, "a.txt", "feature", "feature edit");
        r.git(&["switch", "-q", "main"]).unwrap();
        commit_file(r, "a.txt", "main", "main edit");

        assert!(cherry_pick(r, &[f], false).is_err());
        assert_eq!(paused(r), Some(Paused::CherryPick));
        let st = status(r).unwrap();
        assert_eq!(st[0].unstaged, Some(Change::Conflicted));
        abort_paused(r, Paused::CherryPick).unwrap();
        assert_eq!(paused(r), None);
        assert!(status(r).unwrap().is_empty());
    }
}
