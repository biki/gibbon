//! Working tree.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

impl Change {
    pub fn letter(self) -> &'static str {
        match self {
            Change::Added => "A",
            Change::Modified => "M",
            Change::Deleted => "D",
            Change::Renamed => "R",
            Change::Untracked => "U",
            Change::Conflicted => "!",
        }
    }
}

#[derive(Clone, Debug)]
pub struct StatusEntry {
    pub path: String,
    /// Change in the index (staged), if any.
    pub staged: Option<Change>,
    /// Change in the working tree (unstaged), if any.
    pub unstaged: Option<Change>,
    /// When the file last changed on disk. None when the file is gone.
    pub modified: Option<SystemTime>,
}

pub(super) fn change_of(c: u8) -> Option<Change> {
    match c {
        b'A' => Some(Change::Added),
        b'M' | b'T' => Some(Change::Modified),
        b'D' => Some(Change::Deleted),
        b'R' | b'C' => Some(Change::Renamed),
        _ => None,
    }
}

pub fn status(repo: &Repo) -> Result<Vec<StatusEntry>> {
    let out = repo.git(&["status", "--porcelain=v2", "-z", "--untracked-files=all"])?;
    let mut entries = Vec::new();
    let mut fields = out.split('\0').peekable();
    while let Some(rec) = fields.next() {
        if rec.is_empty() {
            continue;
        }
        let kind = rec.as_bytes()[0];
        match kind {
            b'1' | b'2' => {
                // 1 XY sub mH mI mW hH hI path
                // 2 XY sub mH mI mW hH hI Xscore path \0 origPath
                let n = if kind == b'1' { 9 } else { 10 };
                let parts: Vec<&str> = rec.splitn(n, ' ').collect();
                let xy = parts.get(1).map(|s| s.as_bytes()).unwrap_or(b"..");
                let path = parts.last().copied().unwrap_or_default().to_string();
                // A rename carries its old path as the next field.
                if kind == b'2' {
                    fields.next();
                }
                entries.push(StatusEntry {
                    path,
                    staged: change_of(xy[0]),
                    unstaged: change_of(xy[1]),
                    modified: None,
                });
            }
            b'u' => {
                let parts: Vec<&str> = rec.splitn(11, ' ').collect();
                entries.push(StatusEntry {
                    path: parts.last().copied().unwrap_or_default().to_string(),
                    staged: None,
                    unstaged: Some(Change::Conflicted),
                    modified: None,
                });
            }
            b'?' => entries.push(StatusEntry {
                path: rec[2..].to_string(),
                staged: None,
                unstaged: Some(Change::Untracked),
                modified: None,
            }),
            _ => {}
        }
    }
    // Git reads the times of the tracked files for the status anyway, so
    // this costs little next to it. A link is its own content, as for Git.
    for e in &mut entries {
        e.modified = std::fs::symlink_metadata(repo.root.join(&e.path))
            .and_then(|m| m.modified())
            .ok();
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

/// The diff of one working-tree file, staged or unstaged.
pub fn file_diff(repo: &Repo, entry: &StatusEntry, staged: bool) -> Result<Option<FileDiff>> {
    let path = entry.path.as_str();
    let text = if staged {
        repo.git(&["diff", "--cached", "--no-color", "-M", "--", path])?
    } else if entry.unstaged == Some(Change::Untracked) {
        // `--no-index` exits 1 when the files differ, which is always here.
        let out = command(
            &repo.root,
            &["diff", "--no-color", "--no-index", "--", "/dev/null", path],
        )
        .output()?;
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        repo.git(&["diff", "--no-color", "--", path])?
    };
    Ok(parse_patch(&text).into_iter().next())
}

/// The size of a blob in bytes. `id` can be short.
pub fn blob_size(repo: &Repo, id: &str) -> Result<u64> {
    Ok(repo.git(&["cat-file", "-s", id])?.trim().parse()?)
}

/// The content of a blob, as Git stores it. `id` can be short.
pub fn blob(repo: &Repo, id: &str) -> Result<Vec<u8>> {
    let out = command(&repo.root, &["cat-file", "blob", id])
        .output()
        .context("could not start git cat-file")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

pub fn stage(repo: &Repo, paths: &[String]) -> Result<()> {
    let mut args = vec!["add", "-A", "--"];
    args.extend(paths.iter().map(String::as_str));
    repo.git(&args).map(|_| ())
}

pub fn unstage(repo: &Repo, paths: &[String]) -> Result<()> {
    let has_head = repo.git(&["rev-parse", "-q", "--verify", "HEAD"]).is_ok();
    let mut args = if has_head {
        vec!["restore", "--staged", "--"]
    } else {
        vec!["rm", "--cached", "-r", "-q", "--"]
    };
    args.extend(paths.iter().map(String::as_str));
    repo.git(&args).map(|_| ())
}

pub fn stage_all(repo: &Repo) -> Result<()> {
    repo.git(&["add", "-A"]).map(|_| ())
}

pub fn unstage_all(repo: &Repo) -> Result<()> {
    if repo.git(&["rev-parse", "-q", "--verify", "HEAD"]).is_ok() {
        repo.git(&["reset", "-q"]).map(|_| ())
    } else {
        repo.git(&["rm", "--cached", "-r", "-q", "."]).map(|_| ())
    }
}

pub fn commit(repo: &Repo, message: &str) -> Result<String> {
    if message.trim().is_empty() {
        bail!("The commit message is empty.");
    }
    run_with_stdin(&repo.root, &["commit", "-F", "-"], message)
}

pub(super) fn run_with_stdin(dir: &Path, args: &[&str], input: &str) -> Result<String> {
    use std::io::Write as _;
    let mut child = command(dir, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not start git {}", args.join(" ")))?;
    child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("no stdin"))?
        .write_all(input.as_bytes())?;
    let out = child.wait_with_output()?;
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

/// Which way a partial patch goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchOp {
    /// Unstaged diff → index.
    Stage,
    /// Staged diff → back out of the index.
    Unstage,
    /// Unstaged diff → back out of the working tree.
    Discard,
}

/// Whether hunks and lines of this file can be staged one by one.
pub fn supports_partial(file: &FileDiff) -> bool {
    !file.binary && matches!(file.change, FileChange::Modified | FileChange::Renamed)
}

/// A patch with only the `chosen` lines (indexes into `file.lines`) of
/// `file`. Stage applies it forward to the index; Unstage and Discard
/// apply it in reverse, so their unchosen lines keep the other side's text.
pub fn partial_patch(
    file: &FileDiff,
    chosen: &std::collections::HashSet<usize>,
    op: PatchOp,
) -> Option<String> {
    let reverse = op != PatchOp::Stage;
    let mut out = String::new();
    for h in &file.header {
        out.push_str(h);
        out.push('\n');
    }
    let mut any = false;
    // new side minus old side of the hunks written so far
    let mut delta: i64 = 0;
    let lines = &file.lines;
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != LineKind::Hunk {
            i += 1;
            continue;
        }
        let (old_start, new_start) = (
            lines[i].old_no.unwrap_or(0) as i64,
            lines[i].new_no.unwrap_or(0) as i64,
        );
        let mut body = String::new();
        let (mut old_n, mut new_n) = (0i64, 0i64);
        let mut changed = false;
        // The "\ No newline" note follows the line it belongs to.
        let mut last_kept = false;
        i += 1;
        while i < lines.len() && lines[i].kind != LineKind::Hunk {
            let l = &lines[i];
            let pick = chosen.contains(&i);
            let emit = |body: &mut String, prefix: char| {
                body.push(prefix);
                body.push_str(&l.text);
                body.push('\n');
            };
            match l.kind {
                LineKind::Context => {
                    emit(&mut body, ' ');
                    (old_n, new_n, last_kept) = (old_n + 1, new_n + 1, true);
                }
                LineKind::Del if pick => {
                    emit(&mut body, '-');
                    (old_n, changed, last_kept) = (old_n + 1, true, true);
                }
                LineKind::Add if pick => {
                    emit(&mut body, '+');
                    (new_n, changed, last_kept) = (new_n + 1, true, true);
                }
                // An unchosen line stays as it is on the side the patch
                // applies to: the old side forward, the new side in reverse.
                LineKind::Del if !reverse => {
                    emit(&mut body, ' ');
                    (old_n, new_n, last_kept) = (old_n + 1, new_n + 1, true);
                }
                LineKind::Add if reverse => {
                    emit(&mut body, ' ');
                    (old_n, new_n, last_kept) = (old_n + 1, new_n + 1, true);
                }
                LineKind::Del | LineKind::Add => last_kept = false,
                LineKind::Note => {
                    if last_kept {
                        body.push_str(&l.text);
                        body.push('\n');
                    }
                }
                LineKind::Hunk => {}
            }
            i += 1;
        }
        if !changed {
            continue;
        }
        // Forward, the old side is the real target; in reverse, the new side.
        let (os, ns) = if reverse {
            (new_start - delta, new_start)
        } else {
            (old_start, old_start + delta)
        };
        out.push_str(&format!("@@ -{os},{old_n} +{ns},{new_n} @@\n"));
        out.push_str(&body);
        delta += new_n - old_n;
        any = true;
    }
    any.then_some(out)
}

pub fn apply_patch(repo: &Repo, patch: &str, op: PatchOp) -> Result<()> {
    let mut args = vec!["apply", "--recount", "--whitespace=nowarn"];
    match op {
        PatchOp::Stage => args.push("--cached"),
        PatchOp::Unstage => args.extend(["--cached", "-R"]),
        PatchOp::Discard => args.push("-R"),
    }
    args.push("-");
    run_with_stdin(&repo.root, &args, patch).map(|_| ())
}

/// Throw away the unstaged changes of files. Untracked files are deleted.
pub fn discard(repo: &Repo, entries: &[StatusEntry]) -> Result<()> {
    let tracked: Vec<&str> = entries
        .iter()
        .filter(|e| e.unstaged.is_some() && e.unstaged != Some(Change::Untracked))
        .map(|e| e.path.as_str())
        .collect();
    if !tracked.is_empty() {
        let mut args = vec!["restore", "--worktree", "--"];
        args.extend(tracked);
        repo.git(&args)?;
    }
    for e in entries
        .iter()
        .filter(|e| e.unstaged == Some(Change::Untracked))
    {
        let path = repo.root.join(&e.path);
        std::fs::remove_file(&path).with_context(|| format!("could not delete {}", e.path))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_util::*;

    #[test]
    fn status_and_staging() {
        let t = temp_repo("status");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        std::fs::write(r.root.join("a.txt"), "changed\n").unwrap();
        std::fs::write(r.root.join("new.txt"), "new\n").unwrap();
        let st = status(r).unwrap();
        assert_eq!(st.len(), 2);
        assert_eq!(st[0].unstaged, Some(Change::Modified));
        assert_eq!(st[1].unstaged, Some(Change::Untracked));

        let untracked = file_diff(r, &st[1], false).unwrap().unwrap();
        assert_eq!(untracked.change, FileChange::Added);
        assert_eq!(untracked.additions, 1);

        stage(r, &["a.txt".into()]).unwrap();
        let st = status(r).unwrap();
        assert_eq!(st[0].staged, Some(Change::Modified));
        assert_eq!(st[0].unstaged, None);
        let d = file_diff(r, &st[0], true).unwrap().unwrap();
        assert_eq!((d.additions, d.deletions), (1, 1));

        commit(r, "edit a").unwrap();
        let st = status(r).unwrap();
        assert_eq!(st.len(), 1, "only the untracked file is left");
    }

    #[test]
    fn blobs_of_a_binary_file() {
        let t = temp_repo("blobs");
        let r = &t.0;
        let (old, new) = (b"\x89PNG\0old".to_vec(), b"\x89PNG\0new!".to_vec());
        std::fs::write(r.root.join("a.png"), &old).unwrap();
        stage(r, &["a.png".into()]).unwrap();
        let st = status(r).unwrap();
        let added = file_diff(r, &st[0], true).unwrap().unwrap();
        assert!(added.binary);
        let (none, id) = added.blob_ids();
        assert_eq!(none, None, "an added file has no old side");
        assert_eq!(blob(r, id.unwrap()).unwrap(), old);
        assert_eq!(blob_size(r, id.unwrap()).unwrap(), old.len() as u64);

        commit(r, "add a.png").unwrap();
        std::fs::write(r.root.join("a.png"), &new).unwrap();
        let st = status(r).unwrap();
        let changed = file_diff(r, &st[0], false).unwrap().unwrap();
        let (was, _) = changed.blob_ids();
        assert_eq!(was, id, "the old side is the committed blob");
    }

    #[test]
    fn stage_one_hunk_then_unstage_one_line() {
        let t = two_hunk_repo("hunks");
        let r = &t.0;
        let d = unstaged(r);
        assert!(supports_partial(&d));
        // Stage the second change only: "9" → "nine".
        let chosen: std::collections::HashSet<usize> = [
            lines_where(&d, LineKind::Del, "9"),
            lines_where(&d, LineKind::Add, "nine"),
        ]
        .into();
        let patch = partial_patch(&d, &chosen, PatchOp::Stage).unwrap();
        apply_patch(r, &patch, PatchOp::Stage).unwrap();
        let index = r.git(&["show", ":n.txt"]).unwrap();
        assert!(index.contains("\n2\n") && index.contains("nine"), "{index}");

        // Unstage only the removal of "9": the index keeps "9" and "nine".
        let s = staged(r);
        let chosen: std::collections::HashSet<usize> = [lines_where(&s, LineKind::Del, "9")].into();
        let patch = partial_patch(&s, &chosen, PatchOp::Unstage).unwrap();
        apply_patch(r, &patch, PatchOp::Unstage).unwrap();
        let index = r.git(&["show", ":n.txt"]).unwrap();
        assert!(index.contains("\n9\nnine\n"), "{index}");
        // The working tree never changed.
        let wt = std::fs::read_to_string(r.root.join("n.txt")).unwrap();
        assert!(wt.contains("two") && wt.contains("nine") && !wt.contains("\n9\n"));
    }

    #[test]
    fn discard_one_hunk() {
        let t = two_hunk_repo("discard");
        let r = &t.0;
        let d = unstaged(r);
        let chosen: std::collections::HashSet<usize> = [
            lines_where(&d, LineKind::Del, "2"),
            lines_where(&d, LineKind::Add, "two"),
        ]
        .into();
        let patch = partial_patch(&d, &chosen, PatchOp::Discard).unwrap();
        apply_patch(r, &patch, PatchOp::Discard).unwrap();
        let wt = std::fs::read_to_string(r.root.join("n.txt")).unwrap();
        assert!(wt.contains("\n2\n") && wt.contains("nine"), "{wt}");
    }

    #[test]
    fn discard_whole_files() {
        let t = two_hunk_repo("discard-files");
        let r = &t.0;
        std::fs::write(r.root.join("new.txt"), "x\n").unwrap();
        let entries = status(r).unwrap();
        discard(r, &entries).unwrap();
        assert!(status(r).unwrap().is_empty());
        assert!(!r.root.join("new.txt").exists());
    }
}
