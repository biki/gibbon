//! Watches a repository (FSEvents through `notify`) and reports what kind
//! of change happened, so the app reloads only what it must.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// What changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Files or the index of another worktree, by its folder.
    Worktree(PathBuf),
    /// The index of this worktree.
    Index,
    /// Files of this worktree.
    Files,
    /// HEAD or refs, or the HEAD of another worktree. Git also writes these
    /// files when nothing moved, so the app compares before it reloads.
    Refs,
}

/// The folders of the watched worktree and of its repository.
pub struct Dirs {
    pub root: PathBuf,
    /// The `.git` folder of this worktree.
    pub git_dir: PathBuf,
    /// The `.git` folder with the refs. It is `git_dir` in the main worktree.
    pub common_dir: PathBuf,
    /// The folders of the other worktrees.
    pub others: Vec<PathBuf>,
}

pub struct RepoWatcher {
    _watcher: RecommendedWatcher,
}

pub fn watch(dirs: &Dirs) -> notify::Result<(RepoWatcher, UnboundedReceiver<Change>)> {
    let (tx, rx) = unbounded();
    let filter = Filter::new(dirs);
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(event) = res else { return };
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        for change in event.paths.iter().filter_map(|p| filter.classify(p)) {
            let _ = tx.unbounded_send(change);
        }
    })?;
    watcher.watch(&dirs.root, RecursiveMode::Recursive)?;
    let mut watched = vec![dirs.root.clone()];
    let extra = [&dirs.git_dir, &dirs.common_dir]
        .into_iter()
        .chain(&dirs.others);
    for dir in extra {
        if watched.iter().any(|w| dir.starts_with(w)) {
            continue;
        }
        // A folder that is gone (a pruned worktree) is no reason to stop.
        if dir.is_dir() && watcher.watch(dir, RecursiveMode::Recursive).is_ok() {
            watched.push(dir.clone());
        }
    }
    Ok((RepoWatcher { _watcher: watcher }, rx))
}

struct Filter {
    git_dir: PathBuf,
    common_dir: PathBuf,
    /// This worktree first, then the others, each with its ignore rules.
    roots: Vec<(PathBuf, Gitignore)>,
    /// The other worktrees by the name of their folder in `.git/worktrees`.
    /// None is the main worktree.
    names: HashMap<Option<OsString>, PathBuf>,
}

impl Filter {
    fn new(dirs: &Dirs) -> Filter {
        let rules = |root: &Path| {
            let mut b = GitignoreBuilder::new(root);
            // Missing files are fine: add() reports them and we move on.
            let _ = b.add(root.join(".gitignore"));
            let _ = b.add(dirs.common_dir.join("info").join("exclude"));
            b.build().unwrap_or_else(|_| Gitignore::empty())
        };
        Filter {
            git_dir: dirs.git_dir.clone(),
            common_dir: dirs.common_dir.clone(),
            roots: std::iter::once(&dirs.root)
                .chain(&dirs.others)
                .map(|root| (root.clone(), rules(root)))
                .collect(),
            names: dirs
                .others
                .iter()
                .map(|root| (admin_name(root), root.clone()))
                .collect(),
        }
    }

    fn classify(&self, path: &Path) -> Option<Change> {
        if let Ok(rel) = path.strip_prefix(&self.git_dir) {
            return self.git_dir_change(rel);
        }
        if let Ok(rel) = path.strip_prefix(&self.common_dir) {
            // This worktree is a linked one.
            return self
                .worktrees_change(rel)
                .unwrap_or_else(|| self.other_change(None, &rel.to_string_lossy()));
        }
        // A worktree can be inside another one: the deepest root wins.
        let (ix, (root, ignore)) = self
            .roots
            .iter()
            .enumerate()
            .filter(|(_, (root, _))| path.starts_with(root))
            .max_by_key(|(_, (root, _))| root.as_os_str().len())?;
        let rel = path.strip_prefix(root).ok()?;
        if ignore
            .matched_path_or_any_parents(rel, path.is_dir())
            .is_ignore()
        {
            return None;
        }
        Some(if ix == 0 {
            Change::Files
        } else {
            Change::Worktree(root.clone())
        })
    }

    /// Which files inside this worktree's `.git` folder matter, and how
    /// much. In the main worktree, that folder also holds the other
    /// worktrees' data.
    fn git_dir_change(&self, rel: &Path) -> Option<Change> {
        if let Some(change) = self.worktrees_change(rel) {
            return change;
        }
        Some(match git_file(&rel.to_string_lossy())? {
            GitFile::Refs => Change::Refs,
            GitFile::Index => Change::Index,
            GitFile::Paused => Change::Files,
        })
    }

    /// The change of a file in `.git/worktrees`. None for other files.
    fn worktrees_change(&self, rel: &Path) -> Option<Option<Change>> {
        let rel = rel.strip_prefix("worktrees").ok()?;
        let mut parts = rel.components();
        let name = parts.next().map(|c| c.as_os_str().to_os_string());
        let file = parts.as_path().to_string_lossy().into_owned();
        // The folder itself comes and goes with its worktree, and `gitdir`
        // changes when the worktree moves.
        if name.is_none() || file.is_empty() || file == "gitdir" {
            return Some(Some(Change::Refs));
        }
        Some(self.other_change(name, &file))
    }

    /// The change of `file` in the git folder of another worktree.
    fn other_change(&self, name: Option<OsString>, file: &str) -> Option<Change> {
        match git_file(file)? {
            GitFile::Refs => Some(Change::Refs),
            // A worktree that is not known yet is in the list after a reload.
            GitFile::Index | GitFile::Paused => Some(match self.names.get(&name) {
                Some(root) => Change::Worktree(root.clone()),
                None => Change::Refs,
            }),
        }
    }
}

/// What a file of a `.git` folder tells about the worktree of that folder.
enum GitFile {
    Refs,
    Index,
    /// A merge, a pick or a rebase that stopped.
    Paused,
}

fn git_file(rel: &str) -> Option<GitFile> {
    if rel.ends_with(".lock") {
        return None;
    }
    match rel.split('/').next().unwrap_or("") {
        // Not FETCH_HEAD: each fetch writes it, and the refs that a fetch
        // moves change on their own.
        "HEAD" | "ORIG_HEAD" | "packed-refs" | "refs" | "reftable" => Some(GitFile::Refs),
        "index" => Some(GitFile::Index),
        "CHERRY_PICK_HEAD" | "MERGE_HEAD" | "REBASE_HEAD" | "rebase-merge" | "rebase-apply" => {
            Some(GitFile::Paused)
        }
        _ => None,
    }
}

/// The name of the folder in `<common_dir>/worktrees` that belongs to the
/// worktree `root`. Its `.git` file has the path. None for the main
/// worktree, whose `.git` is a folder.
fn admin_name(root: &Path) -> Option<OsString> {
    let link = std::fs::read_to_string(root.join(".git")).ok()?;
    let dir = Path::new(link.strip_prefix("gitdir:")?.trim());
    dir.file_name().map(OsStr::to_os_string)
}

#[cfg(test)]
mod tests {
    use super::{Change, Dirs, Filter};
    use std::path::{Path, PathBuf};

    fn worktree(root: &str) -> Option<Change> {
        Some(Change::Worktree(PathBuf::from(root)))
    }

    /// The main worktree at /r, an agent's worktree inside it.
    fn main_filter() -> Filter {
        let mut f = Filter::new(&Dirs {
            root: PathBuf::from("/r"),
            git_dir: PathBuf::from("/r/.git"),
            common_dir: PathBuf::from("/r/.git"),
            others: vec![PathBuf::from("/r/.agents/one")],
        });
        // On disk, the `.git` file of the worktree has this name.
        f.names = [(Some("one".into()), "/r/.agents/one".into())].into();
        f
    }

    /// The same repository, seen from the agent's worktree.
    fn agent_filter() -> Filter {
        let mut f = Filter::new(&Dirs {
            root: PathBuf::from("/r/.agents/one"),
            git_dir: PathBuf::from("/r/.git/worktrees/one"),
            common_dir: PathBuf::from("/r/.git"),
            others: vec![PathBuf::from("/r"), PathBuf::from("/two")],
        });
        f.names = [(None, "/r".into()), (Some("two".into()), "/two".into())].into();
        f
    }

    #[test]
    fn git_dir_paths() {
        let f = main_filter();
        let at = |p: &str| f.classify(&Path::new("/r/.git").join(p));
        assert_eq!(at("HEAD"), Some(Change::Refs));
        assert_eq!(at("refs/heads/main"), Some(Change::Refs));
        assert_eq!(at("refs/heads/main.lock"), None);
        assert_eq!(at("packed-refs"), Some(Change::Refs));
        assert_eq!(at("index"), Some(Change::Index));
        assert_eq!(at("index.lock"), None);
        assert_eq!(at("MERGE_HEAD"), Some(Change::Files));
        assert_eq!(at("objects/ab/cdef"), None);
        assert_eq!(at("logs/HEAD"), None);
        // Each fetch writes it, also one without news.
        assert_eq!(at("FETCH_HEAD"), None);
    }

    #[test]
    fn a_change_names_its_worktree() {
        let main = main_filter();
        let at = |p: &str| main.classify(Path::new(p));
        assert_eq!(at("/r/src/a.rs"), Some(Change::Files));
        assert_eq!(at("/r/.agents/one/b.rs"), worktree("/r/.agents/one"));
        assert_eq!(
            at("/r/.git/worktrees/one/index"),
            worktree("/r/.agents/one")
        );
        assert_eq!(at("/r/.git/worktrees/one/logs/HEAD"), None);
        // Another branch there, a commit there.
        assert_eq!(at("/r/.git/worktrees/one/HEAD"), Some(Change::Refs));
        assert_eq!(at("/r/.git/refs/heads/one"), Some(Change::Refs));

        let agent = agent_filter();
        let at = |p: &str| agent.classify(Path::new(p));
        assert_eq!(at("/r/.agents/one/b.rs"), Some(Change::Files));
        assert_eq!(at("/r/src/a.rs"), worktree("/r"));
        assert_eq!(at("/r/.git/worktrees/one/index"), Some(Change::Index));
        assert_eq!(at("/r/.git/worktrees/one/HEAD"), Some(Change::Refs));
        assert_eq!(at("/r/.git/refs/heads/one"), Some(Change::Refs));
        assert_eq!(at("/r/.git/index"), worktree("/r"));
        assert_eq!(at("/r/.git/HEAD"), Some(Change::Refs));
        assert_eq!(at("/r/.git/worktrees/two/index"), worktree("/two"));
    }

    #[test]
    fn a_new_or_removed_worktree_reloads_the_list() {
        let f = main_filter();
        let at = |p: &str| f.classify(&Path::new("/r/.git/worktrees").join(p));
        assert_eq!(at("new"), Some(Change::Refs));
        assert_eq!(at("new/index"), Some(Change::Refs));
        assert_eq!(at("one"), Some(Change::Refs));
        assert_eq!(at("one/gitdir"), Some(Change::Refs));
        assert_eq!(
            f.classify(Path::new("/r/.git/worktrees")),
            Some(Change::Refs)
        );
    }
}
