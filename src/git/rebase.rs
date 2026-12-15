//! Interactive rebase.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebaseAction {
    Pick,
    Reword,
    Squash,
    Fixup,
    Drop,
}

impl RebaseAction {
    pub const ALL: [RebaseAction; 5] = [
        RebaseAction::Pick,
        RebaseAction::Reword,
        RebaseAction::Squash,
        RebaseAction::Fixup,
        RebaseAction::Drop,
    ];

    pub fn name(self) -> &'static str {
        match self {
            RebaseAction::Pick => "pick",
            RebaseAction::Reword => "reword",
            RebaseAction::Squash => "squash",
            RebaseAction::Fixup => "fixup",
            RebaseAction::Drop => "drop",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            RebaseAction::Pick => "Keep the commit",
            RebaseAction::Reword => "Keep the commit, change its message",
            RebaseAction::Squash => "Join into the commit above, keep both messages",
            RebaseAction::Fixup => "Join into the commit above, drop this message",
            RebaseAction::Drop => "Remove the commit",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RebaseStep {
    pub sha: String,
    pub subject: String,
    pub body: String,
    pub action: RebaseAction,
    /// The new subject of a Reword step.
    pub new_subject: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RebasePlan {
    /// The commit the steps go on top of; None rewrites from the root.
    pub base: Option<String>,
    /// Oldest first, like git's todo list.
    pub steps: Vec<RebaseStep>,
    /// Merge commits in the range; the rebase flattens them.
    pub merges: usize,
}

/// The commits from `from` (included) to HEAD.
pub fn rebase_plan(repo: &Repo, from: &str) -> Result<RebasePlan> {
    let parent = format!("{from}^");
    let base = repo
        .git(&["rev-parse", "-q", "--verify", parent.as_str()])
        .ok()
        .map(|s| s.trim().to_string());
    let range = match &base {
        Some(b) => format!("{b}..HEAD"),
        None => "HEAD".to_string(),
    };
    let out = repo.git(&[
        "log",
        "--reverse",
        "--topo-order",
        "--no-merges",
        "--format=%H%x1f%s%x1f%b%x1e",
        range.as_str(),
    ])?;
    let steps = out
        .split('\x1e')
        .filter_map(|rec| {
            let f: Vec<&str> = rec.trim_start_matches('\n').splitn(3, '\x1f').collect();
            (f.len() == 3).then(|| RebaseStep {
                sha: f[0].to_string(),
                subject: f[1].to_string(),
                body: f[2].trim_end().to_string(),
                action: RebaseAction::Pick,
                new_subject: None,
            })
        })
        .collect();
    let merges = repo
        .git(&["rev-list", "--count", "--merges", range.as_str()])
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    Ok(RebasePlan {
        base,
        steps,
        merges,
    })
}

/// A problem that stops the plan from running, if any.
pub fn check_plan(plan: &RebasePlan) -> Option<&'static str> {
    match plan
        .steps
        .iter()
        .find(|s| s.action != RebaseAction::Drop)
        .map(|s| s.action)
    {
        None => Some("Every commit is dropped. Keep at least one."),
        Some(RebaseAction::Squash | RebaseAction::Fixup) => {
            Some("The first kept commit cannot squash: nothing comes before it.")
        }
        _ => None,
    }
}

pub(super) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Run the plan with `git rebase -i`, writing git's todo list for it.
/// Uncommitted changes are stashed before and restored after.
pub fn rebase_run(repo: &Repo, plan: &RebasePlan) -> Result<String> {
    if let Some(problem) = check_plan(plan) {
        bail!("{problem}");
    }
    // Inside .git: a paused rebase still needs the message files.
    let dir = git_dir(repo)?.join("gibbon-rebase");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut todo = String::new();
    for (i, st) in plan.steps.iter().enumerate() {
        let verb = match st.action {
            RebaseAction::Pick | RebaseAction::Reword => "pick",
            RebaseAction::Squash => "squash",
            RebaseAction::Fixup => "fixup",
            RebaseAction::Drop => "drop",
        };
        todo.push_str(&format!("{verb} {} {}\n", st.sha, st.subject));
        if st.action == RebaseAction::Reword {
            let subject = st.new_subject.as_deref().unwrap_or(&st.subject).trim();
            let msg = if st.body.trim().is_empty() {
                format!("{subject}\n")
            } else {
                format!("{subject}\n\n{}\n", st.body.trim_end())
            };
            let file = dir.join(format!("message-{i}"));
            std::fs::write(&file, msg)?;
            todo.push_str(&format!(
                "exec git commit --amend --allow-empty --no-verify -F {}\n",
                sh_quote(&file.to_string_lossy())
            ));
        }
    }
    let todo_file = dir.join("todo");
    std::fs::write(&todo_file, todo)?;
    let editor = format!("cp {}", sh_quote(&todo_file.to_string_lossy()));
    let mut args = vec!["rebase", "-i", "--autostash"];
    match &plan.base {
        Some(b) => args.push(b.as_str()),
        None => args.push("--root"),
    }
    run_env(
        &repo.root,
        &args,
        &[
            ("GIT_SEQUENCE_EDITOR", editor.as_str()),
            ("GIT_EDITOR", "true"),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_util::*;

    #[test]
    fn interactive_rebase_plan() {
        let t = temp_repo("rebase");
        let r = &t.0;
        commit_file(r, "a.txt", "base", "base");
        let one = commit_file(r, "b.txt", "one", "one");
        commit_file(r, "c.txt", "two", "two");
        commit_file(r, "d.txt", "three", "three");
        commit_file(r, "e.txt", "four", "four");
        // Dirty tree: the rebase stashes it and puts it back.
        std::fs::write(r.root.join("a.txt"), "local edit\n").unwrap();

        let mut plan = rebase_plan(r, &one).unwrap();
        let names: Vec<&str> = plan.steps.iter().map(|s| s.subject.as_str()).collect();
        assert_eq!(names, ["one", "two", "three", "four"]);
        // four first, reword one, squash two into one, drop three.
        let four = plan.steps.pop().unwrap();
        plan.steps.insert(0, four);
        plan.steps[1].action = RebaseAction::Reword;
        plan.steps[1].new_subject = Some("one, reworded".into());
        plan.steps[2].action = RebaseAction::Fixup;
        plan.steps[3].action = RebaseAction::Drop;
        rebase_run(r, &plan).unwrap();

        assert_eq!(subjects(r), ["one, reworded", "four", "base"]);
        assert!(r.root.join("c.txt").exists(), "fixup keeps the change");
        assert!(!r.root.join("d.txt").exists(), "drop removes it");
        let a = std::fs::read_to_string(r.root.join("a.txt")).unwrap();
        assert_eq!(a, "local edit\n");
        assert_eq!(paused(r), None);
    }

    #[test]
    fn rebase_plan_checks() {
        let step = |action| RebaseStep {
            sha: "x".into(),
            subject: "s".into(),
            body: String::new(),
            action,
            new_subject: None,
        };
        let plan = |actions: &[RebaseAction]| RebasePlan {
            base: None,
            steps: actions.iter().map(|a| step(*a)).collect(),
            merges: 0,
        };
        use RebaseAction::*;
        assert!(check_plan(&plan(&[Pick, Squash])).is_none());
        assert!(check_plan(&plan(&[Drop, Fixup])).is_some());
        assert!(check_plan(&plan(&[Drop, Drop])).is_some());
    }

    #[test]
    fn rebase_conflict_pauses_and_aborts() {
        let t = temp_repo("rebase-conflict");
        let r = &t.0;
        let first = commit_file(r, "a.txt", "one", "one");
        commit_file(r, "a.txt", "two", "two");
        commit_file(r, "a.txt", "three", "three");
        let mut plan = rebase_plan(r, &first).unwrap();
        // Swapping two edits of the same line conflicts.
        plan.steps.swap(1, 2);
        assert!(rebase_run(r, &plan).is_err());
        assert_eq!(paused(r), Some(Paused::Rebase));
        abort_paused(r, Paused::Rebase).unwrap();
        assert_eq!(paused(r), None);
        assert_eq!(subjects(r), ["three", "two", "one"]);
    }
}
