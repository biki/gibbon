//! Helpers for the tests of the git modules: a repository in a temp
//! folder, and commits in it.

use super::*;

/// A repository in a fresh temp folder, removed on drop.
pub(crate) struct TempRepo(pub(crate) Repo);

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0.root);
    }
}

pub(crate) fn temp_repo(name: &str) -> TempRepo {
    let root = std::env::temp_dir().join(format!("gibbon-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let repo = Repo {
        root,
        name: name.into(),
    };
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["config", "user.name", "Test"],
        &["config", "user.email", "test@example.com"],
        &["config", "commit.gpgsign", "false"],
        // A commit starts it in the background, where it writes to `.git`
        // while the test goes on.
        &["config", "maintenance.auto", "false"],
    ] {
        repo.git(args).unwrap();
    }
    TempRepo(repo)
}

pub(crate) fn commit_file(repo: &Repo, file: &str, line: &str, msg: &str) -> String {
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(repo.root.join(file))
        .unwrap();
    writeln!(f, "{line}").unwrap();
    repo.git(&["add", "-A"]).unwrap();
    repo.git(&["commit", "-q", "-m", msg]).unwrap();
    repo.git(&["rev-parse", "HEAD"]).unwrap().trim().to_string()
}

pub(crate) fn lines_where(f: &FileDiff, kind: LineKind, text: &str) -> usize {
    f.lines
        .iter()
        .position(|l| l.kind == kind && l.text == text)
        .unwrap()
}

/// base: 1..=10, one per line. Worktree: 2 → two, 9 → nine.
pub(crate) fn two_hunk_repo(name: &str) -> TempRepo {
    let t = temp_repo(name);
    let r = &t.0;
    let base: String = (1..=10).map(|n| format!("{n}\n")).collect();
    std::fs::write(r.root.join("n.txt"), &base).unwrap();
    r.git(&["add", "-A"]).unwrap();
    r.git(&["commit", "-q", "-m", "base"]).unwrap();
    let changed = base.replace("2\n", "two\n").replace("9\n", "nine\n");
    std::fs::write(r.root.join("n.txt"), changed).unwrap();
    t
}

pub(crate) fn unstaged(r: &Repo) -> FileDiff {
    let e = status(r).unwrap().remove(0);
    file_diff(r, &e, false).unwrap().unwrap()
}

pub(crate) fn staged(r: &Repo) -> FileDiff {
    let e = status(r).unwrap().remove(0);
    file_diff(r, &e, true).unwrap().unwrap()
}

pub(crate) fn subjects(r: &Repo) -> Vec<String> {
    log(r, &LogTarget::Head, PathFilter::default())
        .unwrap()
        .into_iter()
        .map(|c| c.subject)
        .collect()
}
