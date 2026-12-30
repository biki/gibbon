//! Diffs.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Add,
    Del,
    Hunk,
    /// "\ No newline at end of file" and similar notes.
    Note,
}

#[derive(Clone, Debug)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileChange {
    Added,
    Deleted,
    Modified,
    Renamed,
}

#[derive(Clone, Debug)]
pub struct FileDiff {
    /// `diff --git` up to the first hunk, for building partial patches.
    pub header: Vec<String>,
    pub path: String,
    pub old_path: Option<String>,
    pub change: FileChange,
    pub binary: bool,
    pub additions: u32,
    pub deletions: u32,
    pub lines: Vec<DiffLine>,
    pub truncated: bool,
}

impl FileDiff {
    /// The blob ids of the old and the new side, from the `index` line.
    /// Git can shorten them. None for a side that does not exist, and for
    /// both sides when the diff has no `index` line (a pure rename).
    pub fn blob_ids(&self) -> (Option<&str>, Option<&str>) {
        fn present(id: &str) -> Option<&str> {
            (!id.bytes().all(|b| b == b'0')).then_some(id)
        }
        self.header
            .iter()
            .find_map(|l| l.strip_prefix("index "))
            .and_then(|rest| rest.split(' ').next()?.split_once(".."))
            .map_or((None, None), |(old, new)| (present(old), present(new)))
    }
}

#[derive(Clone, Debug)]
pub struct CommitDetail {
    pub sha: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub committer: String,
    pub commit_time: i64,
    pub message: String,
    pub files: Vec<FileDiff>,
}

pub fn commit_detail(repo: &Repo, sha: &str) -> Result<CommitDetail> {
    let header = repo.git(&[
        "show",
        "-s",
        "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ct%x1f%B",
        sha,
    ])?;
    let f: Vec<&str> = header.splitn(8, '\x1f').collect();
    if f.len() < 8 {
        bail!("unexpected git show output for {sha}");
    }
    let patch = repo.git(&[
        "show",
        "--format=",
        "--no-color",
        "--patch",
        "-M",
        "--diff-merges=first-parent",
        sha,
    ])?;
    Ok(CommitDetail {
        sha: f[0].to_string(),
        parents: f[1].split_whitespace().map(str::to_string).collect(),
        author: f[2].to_string(),
        email: f[3].to_string(),
        time: f[4].parse().unwrap_or(0),
        committer: f[5].to_string(),
        commit_time: f[6].parse().unwrap_or(0),
        message: f[7].trim_end().to_string(),
        files: parse_patch(&patch),
    })
}

/// Parse `git diff` / `git show` output into files and lines.
pub fn parse_patch(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let (mut old_no, mut new_no) = (0u32, 0u32);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let path = rest
                .rsplit_once(" b/")
                .map(|(_, b)| b.to_string())
                .unwrap_or_else(|| rest.to_string());
            files.push(FileDiff {
                header: vec![line.to_string()],
                path,
                old_path: None,
                change: FileChange::Modified,
                binary: false,
                additions: 0,
                deletions: 0,
                lines: Vec::new(),
                truncated: false,
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        let in_hunk = !file.lines.is_empty();
        if !in_hunk {
            if line.starts_with("new file mode") {
                file.change = FileChange::Added;
            } else if line.starts_with("deleted file mode") {
                file.change = FileChange::Deleted;
            } else if let Some(from) = line.strip_prefix("rename from ") {
                file.change = FileChange::Renamed;
                file.old_path = Some(from.to_string());
            } else if let Some(to) = line.strip_prefix("rename to ") {
                file.path = to.to_string();
            } else if line.starts_with("Binary files ") {
                file.binary = true;
            }
            if !line.starts_with("@@") {
                file.header.push(line.to_string());
                continue;
            }
        }
        if file.lines.len() >= DIFF_LINE_LIMIT {
            file.truncated = true;
            continue;
        }
        if line.starts_with("@@") {
            // @@ -a,b +c,d @@ context
            let mut it = line.split_whitespace().skip(1);
            let parse = |s: Option<&str>| {
                s.and_then(|s| s[1..].split(',').next()?.parse::<u32>().ok())
                    .unwrap_or(0)
            };
            old_no = parse(it.next());
            new_no = parse(it.next());
            // A hunk row carries the hunk's start lines.
            file.lines.push(DiffLine {
                kind: LineKind::Hunk,
                old_no: Some(old_no),
                new_no: Some(new_no),
                text: line.to_string(),
            });
            continue;
        }
        let (kind, body) = match line.as_bytes().first() {
            Some(b'+') => (LineKind::Add, &line[1..]),
            Some(b'-') => (LineKind::Del, &line[1..]),
            Some(b' ') => (LineKind::Context, &line[1..]),
            Some(b'\\') => (LineKind::Note, line),
            _ => (LineKind::Context, line),
        };
        let text = body.replace('\t', "    ");
        let dl = match kind {
            LineKind::Add => {
                file.additions += 1;
                new_no += 1;
                DiffLine {
                    kind,
                    old_no: None,
                    new_no: Some(new_no - 1),
                    text,
                }
            }
            LineKind::Del => {
                file.deletions += 1;
                old_no += 1;
                DiffLine {
                    kind,
                    old_no: Some(old_no - 1),
                    new_no: None,
                    text,
                }
            }
            LineKind::Context => {
                old_no += 1;
                new_no += 1;
                DiffLine {
                    kind,
                    old_no: Some(old_no - 1),
                    new_no: Some(new_no - 1),
                    text,
                }
            }
            _ => DiffLine {
                kind,
                old_no: None,
                new_no: None,
                text,
            },
        };
        file.lines.push(dl);
    }
    files
}

/// New files that a review of a worktree shows at most. An agent can make
/// thousands, for example when a build folder is not ignored.
pub(super) const REVIEW_NEW_FILES: usize = 500;

/// What a branch changed since it left its base.
#[derive(Clone, Debug)]
pub struct BranchDiff {
    /// The last commit that the branch and the base share.
    pub merge_base: String,
    /// Commits of the branch that the base does not have.
    pub commits: usize,
    pub files: Vec<FileDiff>,
    /// New files past `REVIEW_NEW_FILES` that the diff leaves out.
    pub more_new_files: usize,
}

/// The combined change of `target` since it left `base`, as in
/// `git diff base...target`. With `worktree` (a folder that has `target`
/// checked out), the diff runs to that folder's files instead, so
/// uncommitted changes and new files count too.
pub fn branch_diff(
    repo: &Repo,
    base: &str,
    target: &str,
    worktree: Option<&Path>,
) -> Result<BranchDiff> {
    let merge_base = repo
        .git(&["merge-base", base, target])
        .map_err(|_| anyhow!("{target} and {base} have no commit in common."))?
        .trim()
        .to_string();
    let range = format!("{base}..{target}");
    let commits = repo
        .git(&["rev-list", "--count", range.as_str()])?
        .trim()
        .parse()
        .unwrap_or(0);
    let mut more_new_files = 0;
    let files = match worktree {
        None => {
            parse_patch(&repo.git(&["diff", "--no-color", "-M", merge_base.as_str(), target])?)
        }
        Some(dir) => {
            let out = run_in(dir, &["ls-files", "--others", "--exclude-standard", "-z"])?;
            // A folder is another repository, such as a worktree in this one.
            let mut new: Vec<&str> = out
                .split('\0')
                .filter(|p| !p.is_empty() && !p.ends_with('/'))
                .collect();
            more_new_files = new.len().saturating_sub(REVIEW_NEW_FILES);
            new.truncate(REVIEW_NEW_FILES);
            let whole = if new.is_empty() {
                None
            } else {
                diff_with_new(dir, &merge_base, &new).ok()
            };
            match whole {
                Some(patch) => parse_patch(&patch),
                None => diff_new_apart(dir, &merge_base, &new)?,
            }
        }
    };
    Ok(BranchDiff {
        merge_base,
        commits,
        files,
        more_new_files,
    })
}

/// A folder in the temp folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<TempDir> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("gibbon-index-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(TempDir(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The diff from `base` to the files in `dir`, with its untracked files
/// `new`, in one `git diff`. Git compares only the files of the index, so
/// this adds the new ones to a copy of it. The repository stays as it is:
/// the copy and the object that `git add` writes go into a temp folder.
fn diff_with_new(dir: &Path, base: &str, new: &[&str]) -> Result<String> {
    let paths = run_in(
        dir,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "index",
            "--git-path",
            "objects",
        ],
    )?;
    let (index, objects) = paths
        .trim_end()
        .split_once('\n')
        .ok_or_else(|| anyhow!("unexpected git rev-parse output"))?;
    let temp = TempDir::new()?;
    let copy = temp.0.join("index");
    // A clone on APFS, so a large index costs nothing.
    std::fs::copy(index, &copy)?;
    let copy = copy.to_string_lossy();
    let temp_objects = temp.0.join("objects");
    std::fs::create_dir_all(&temp_objects)?;
    let mut args = vec!["--literal-pathspecs", "add", "--intent-to-add", "--"];
    args.extend(new);
    run_env(
        dir,
        &args,
        &[
            ("GIT_INDEX_FILE", &copy),
            ("GIT_OBJECT_DIRECTORY", &temp_objects.to_string_lossy()),
            ("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects),
        ],
    )?;
    run_env(
        dir,
        &["diff", "--no-color", "-M", base],
        &[("GIT_INDEX_FILE", &copy)],
    )
}

/// As `diff_with_new`, with a `git diff` for each new file. It is slow, and
/// it works when git cannot add one of the files or read it.
fn diff_new_apart(dir: &Path, base: &str, new: &[&str]) -> Result<Vec<FileDiff>> {
    let mut files = parse_patch(&run_in(dir, &["diff", "--no-color", "-M", base])?);
    for path in new {
        // `--no-index` exits 1 when the files differ, which is always here.
        let out = command(
            dir,
            &["diff", "--no-color", "--no-index", "--", "/dev/null", path],
        )
        .output()?;
        files.extend(parse_patch(&String::from_utf8_lossy(&out.stdout)));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_util::*;

    #[test]
    fn branch_diff_shows_only_the_branch() {
        let t = temp_repo("branch-diff");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        r.git(&["switch", "-q", "-c", "feature"]).unwrap();
        commit_file(r, "b.txt", "one", "feature one");
        commit_file(r, "b.txt", "two", "feature two");
        r.git(&["switch", "-q", "main"]).unwrap();
        // main moves on: its change is not part of the review.
        commit_file(r, "a.txt", "main", "main edit");

        let d = branch_diff(r, "refs/heads/main", "refs/heads/feature", None).unwrap();
        assert_eq!(d.commits, 2);
        let paths: Vec<&str> = d.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["b.txt"]);
        assert_eq!((d.files[0].additions, d.files[0].deletions), (2, 0));

        // In a worktree: an uncommitted edit and a new file count too.
        let wt = r.root.join("wt");
        let wt_arg = wt.to_string_lossy().into_owned();
        r.git(&["worktree", "add", "-q", wt_arg.as_str(), "feature"])
            .unwrap();
        std::fs::write(wt.join("b.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(wt.join("new.txt"), "fresh\n").unwrap();
        let d = branch_diff(r, "refs/heads/main", "refs/heads/feature", Some(&wt)).unwrap();
        let paths: Vec<&str> = d.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["b.txt", "new.txt"]);
        assert_eq!(d.files[0].additions, 3);
        assert_eq!(d.files[1].change, FileChange::Added);
        assert_eq!(d.more_new_files, 0);

        let err = branch_diff(r, "refs/heads/main", "refs/heads/nope", None).unwrap_err();
        assert!(err.to_string().contains("no commit in common"), "{err}");
    }

    /// Every file under `dir`, with its size and time.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
        let mut all = vec![];
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                all.extend(snapshot(&e.path()));
            } else {
                all.push((e.path(), m.len(), m.modified().unwrap()));
            }
        }
        all.sort();
        all
    }

    #[test]
    fn new_files_show_in_one_diff_and_change_nothing() {
        let t = temp_repo("diff-new");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        commit_file(r, "gone.txt", "a line that moves to another file", "gone");
        let write = |name: &str, text: &[u8]| std::fs::write(r.root.join(name), text).unwrap();
        write("a.txt", b"base\nedit\n");
        let new = [
            "[x] *.txt",
            "bin.dat",
            "empty.txt",
            "it's \"new\".txt",
            "\u{fc}.txt",
        ];
        write(new[0], b"one\ntwo\n");
        write(new[1], b"\0\x01\x02");
        write(new[2], b"");
        write(new[3], b"no newline");
        write(new[4], b"x\n");

        let git = r.root.join(".git");
        let before = snapshot(&git);
        let whole = parse_patch(&diff_with_new(&r.root, "HEAD", &new).unwrap());
        assert_eq!(snapshot(&git), before);

        // The same files, lines and ids as with one diff for each file.
        let key = |f: &FileDiff| {
            let lines: Vec<_> = f.lines.iter().map(|l| (l.kind, l.text.clone())).collect();
            let ids = f.blob_ids();
            let ids = (ids.0.map(str::to_string), ids.1.map(str::to_string));
            (f.path.clone(), f.change, f.binary, lines, ids)
        };
        let mut whole: Vec<_> = whole.iter().map(key).collect();
        let apart = diff_new_apart(&r.root, "HEAD", &new).unwrap();
        let mut apart: Vec<_> = apart.iter().map(key).collect();
        whole.sort_by(|a, b| a.0.cmp(&b.0));
        apart.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(whole, apart);
        assert_eq!(whole.len(), 6);

        // A moved file is a rename, as after a commit.
        std::fs::rename(r.root.join("gone.txt"), r.root.join("moved.txt")).unwrap();
        let d = branch_diff(r, "HEAD", "HEAD", Some(&r.root)).unwrap();
        let moved = d.files.iter().find(|f| f.path == "moved.txt").unwrap();
        assert_eq!(moved.change, FileChange::Renamed);
        assert_eq!(d.files.len(), 7);
    }

    #[test]
    fn a_review_with_a_file_that_git_cannot_add_still_shows() {
        use std::os::unix::fs::PermissionsExt as _;
        let t = temp_repo("diff-unreadable");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        std::fs::write(r.root.join("new.txt"), "x\n").unwrap();
        let locked = r.root.join("locked.txt");
        std::fs::write(&locked, "x\n").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // A repository in this one.
        let inner = r.root.join("inner").to_string_lossy().into_owned();
        r.git(&["init", "-q", &inner]).unwrap();
        let d = branch_diff(r, "HEAD", "HEAD", Some(&r.root)).unwrap();
        let paths: Vec<&str> = d.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["new.txt"]);
    }

    #[test]
    fn parse_patch_numbers_lines() {
        let text = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n\
                    @@ -1,3 +1,3 @@\n keep\n-old\n+new\n keep2\n";
        let files = parse_patch(text);
        assert_eq!(files.len(), 1);
        let l = &files[0].lines;
        assert_eq!(l[0].kind, LineKind::Hunk);
        assert_eq!((l[1].old_no, l[1].new_no), (Some(1), Some(1)));
        assert_eq!(
            (l[2].kind, l[2].old_no, l[2].new_no),
            (LineKind::Del, Some(2), None)
        );
        assert_eq!(
            (l[3].kind, l[3].old_no, l[3].new_no),
            (LineKind::Add, None, Some(2))
        );
        assert_eq!((l[4].old_no, l[4].new_no), (Some(3), Some(3)));
    }
}
