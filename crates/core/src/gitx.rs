//! What muxboard needs to know about git repos and do with their worktrees.
//!
//! Reading a branch happens at every prompt, so it reads git's files instead of starting git.
//! Everything else runs the `git` on PATH, or for a folder inside WSL the one in there.
//! All of it can block, for seconds with a folder inside WSL that is not running yet.

use crate::paths::{self, same_path};
use crate::shellint::wsl_folder;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long programs may take to leave a worktree that is being removed.
const IN_USE_LIMIT: Duration = Duration::from_secs(5);

/// The checkout a folder is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Checkout {
    /// The folder that holds `.git`.
    pub top: String,
    /// The same for the repo's main checkout. Every worktree of a repo has the same one.
    pub root: String,
    /// The branch, or the short commit hash when none is checked out.
    pub branch: Option<String>,
    /// Whether this is a worktree beside the main checkout.
    pub linked: bool,
}

/// Finds the checkout that `folder` is in. None when it is not in one.
pub fn checkout(folder: &str) -> Option<Checkout> {
    let mut top = plain(Path::new(folder));
    while !top.join(".git").exists() {
        if !top.pop() {
            return None;
        }
    }
    let beside = top.to_string_lossy().into_owned();
    // In a worktree or a submodule .git is a file that says where the real one is.
    let git_dir = match std::fs::read_to_string(top.join(".git")) {
        Ok(link) => plain(&top.join(native(link.strip_prefix("gitdir:")?.trim(), &beside))),
        Err(_) => top.join(".git"),
    };
    let leaves = |path: &Path| paths::leaves(&path.to_string_lossy(), folder);
    if leaves(&git_dir) {
        return None;
    }
    let common = std::fs::read_to_string(git_dir.join("commondir")).ok();
    let common = common.map(|common| plain(&git_dir.join(native(common.trim(), &beside))));
    if common.as_deref().is_some_and(leaves) {
        return None;
    }
    // A folder can say that it belongs to any repo, so that repo has to say so as well.
    let common = common.filter(|common| {
        let back = std::fs::read_to_string(git_dir.join("gitdir")).unwrap_or_default();
        let back = plain(&git_dir.join(native(back.trim(), &beside)));
        !leaves(&back) && is_same(&back, &top.join(".git")) && git_dir.parent().is_some_and(|dir| is_same(dir, &common.join("worktrees")))
    });
    let linked = common.is_some();
    let root = match common {
        None => top.clone(),
        Some(common) => {
            // The worktrees of a bare repo have no main checkout, so the repo itself stands for it.
            if common.ends_with(".git") { common.parent()?.to_path_buf() } else { common }
        }
    };
    // Git writes real paths, so one reached through a link would look like another repo.
    let root = if cfg!(unix) { root.canonicalize().unwrap_or(root) } else { root };
    let branch = std::fs::read_to_string(git_dir.join("HEAD")).ok().and_then(|head| branch_in(&head));
    Some(Checkout { top: beside, root: root.to_string_lossy().into_owned(), branch, linked })
}

/// Whether two paths are one place, also when they are spelled differently.
fn is_same(a: &Path, b: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().ok();
    same_path(&a.to_string_lossy(), &b.to_string_lossy()) || real(a).is_some_and(|a| Some(a) == real(b))
}

/// The branch in the text of a HEAD file.
fn branch_in(head: &str) -> Option<String> {
    let head = head.trim();
    match head.strip_prefix("ref: ") {
        // What repos in the reftable format have here. They show no branch.
        Some("refs/heads/.invalid") => None,
        Some(name) => Some(name.strip_prefix("refs/heads/").unwrap_or(name).to_string()),
        None => head.get(..7).map(str::to_string),
    }
}

/// The other checkouts of the repo that `at` belongs to, main one included.
pub fn other_checkouts(at: &Checkout) -> Result<Vec<Checkout>, String> {
    let list = git(&at.top, &["worktree", "list", "--porcelain"])?;
    let real = |path: &str| Path::new(path).canonicalize().ok();
    let found = list.lines().filter_map(|line| line.strip_prefix("worktree ")).filter_map(|path| {
        let path = native(path, &at.top).to_string_lossy().into_owned();
        // The list also has bare repos and worktrees whose folder is gone. Those are not found,
        // or something around them is.
        checkout(&path).filter(|found| same_path(&found.top, &path))
    });
    Ok(found.filter(|other| !same_path(&other.top, &at.top) && real(&other.top) != real(&at.top)).collect())
}

/// A repo's branches, the most recently used first.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Branches {
    pub local: Vec<String>,
    /// With the name of the remote in front, such as `origin/main`.
    pub remote: Vec<String>,
}

impl Branches {
    /// The local name for what someone typed, which may be that of a remote branch.
    pub fn local_name<'n>(&self, name: &'n str) -> &'n str {
        let remote = !self.local.iter().any(|local| local == name) && self.remote.iter().any(|remote| remote == name);
        name.split_once('/').filter(|_| remote).map_or(name, |(_remote, name)| name)
    }

    /// Whether git checks out a branch of this local name rather than make it.
    pub fn has(&self, name: &str) -> bool {
        let on_remote = |remote: &String| remote.split_once('/').is_some_and(|(_remote, branch)| branch == name);
        self.local.iter().any(|local| local == name) || self.remote.iter().any(on_remote)
    }
}

pub fn branches(root: &str) -> Result<Branches, String> {
    let refs = git(root, &["for-each-ref", "--sort=-committerdate", "--format=%(refname)", "refs/heads", "refs/remotes"])?;
    let under = |prefix: &str| refs.lines().filter_map(|name| name.strip_prefix(prefix)).map(str::to_string).collect();
    let mut found = Branches { local: under("refs/heads/"), remote: under("refs/remotes/") };
    found.remote.retain(|name| !name.ends_with("/HEAD"));
    Ok(found)
}

/// The branches that are checked out, in the main checkout or a worktree, with the folder. Reads
/// git's files, as starting git can take seconds on a busy computer. Without a branch it is the
/// short commit hash.
pub fn checked_out(root: &str) -> Vec<(String, String)> {
    let git_dir = Some(Path::new(root).join(".git")).filter(|dir| dir.is_dir()).unwrap_or_else(|| PathBuf::from(root));
    let linked = std::fs::read_dir(git_dir.join("worktrees")).into_iter().flatten().flatten().filter_map(|entry| {
        let link = std::fs::read_to_string(entry.path().join("gitdir")).ok()?;
        let beside = plain(&entry.path().join(native(link.trim(), root)));
        // This also leaves out those whose folder is gone.
        checkout(&beside.parent()?.to_string_lossy()).filter(|at| at.linked)
    });
    checkout(root).into_iter().chain(linked).filter_map(|at| Some((at.branch?, at.top))).collect()
}

/// Adds a worktree beside the repo and returns its folder. An existing branch, here or on a
/// remote, is checked out. Any other name becomes a new branch from `base`.
pub fn add_worktree(root: &str, branch: &str, base: &str) -> Result<String, String> {
    // This also understands names like @{-1}, which would then not be what the branch is called.
    if git(root, &["check-ref-format", "--branch", branch])? != branch {
        return Err(format!("'{branch}' is not a valid branch name"));
    }
    let known = branches(root)?;
    let branch = known.local_name(branch);
    let parent = format!("{root}.worktrees");
    let taken = |name: &String| Path::new(&parent).join(name).exists();
    let name = slug(branch);
    let numbered = (2..).map(|n| format!("{name}-{n}"));
    let name = std::iter::once(name.clone()).chain(numbered).find(|name| !taken(name)).unwrap_or(name);
    let folder = Path::new(&parent).join(name).to_string_lossy().into_owned();
    let there = inside(&folder);

    if known.has(branch) {
        git(root, &["worktree", "add", &there, branch])?;
    } else {
        let commit = format!("{base}^{{commit}}");
        let start = git(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &commit])
            .map_err(|_| format!("There is no branch or commit called '{base}'"))?;
        // From the commit rather than the name, or the new branch would push to its base.
        git(root, &["worktree", "add", "--no-track", "-b", branch, &there, &start])?;
    }
    Ok(folder)
}

const FOR_GOOD: &str = "Removing the worktree loses them for good.";

/// What speaks against removing a worktree, or None when nothing would be lost. Anything it
/// says here takes `force`.
pub fn unsaved_work(top: &str) -> Result<Option<String>, String> {
    if !Path::new(top).exists() {
        return Ok(None);
    }
    match git(top, &["status", "--porcelain"])?.lines().count() {
        0 => {}
        1 => return Ok(Some(format!("1 file has changes that are not committed. {FOR_GOOD}"))),
        n => return Ok(Some(format!("{n} files have changes that are not committed. {FOR_GOOD}"))),
    }
    let detached = git(top, &["symbolic-ref", "--quiet", "HEAD"]).is_err();
    if detached && git(top, &["for-each-ref", "--count=1", "--contains", "HEAD"])?.is_empty() {
        return Ok(Some(format!("It has commits that are on no branch. {FOR_GOOD}")));
    }
    // Git keeps the submodules that are checked out in a worktree here, and then insists on force.
    if native(&git(top, &["rev-parse", "--absolute-git-dir"])?, top).join("modules").exists() {
        return Ok(Some("It has submodules. Work in them that is not pushed is lost with the worktree.".into()));
    }
    Ok(None)
}

/// Removes a worktree and its folder. The branch stays.
pub fn remove_worktree(root: &str, top: &str, force: bool) -> Result<(), String> {
    if cfg!(windows) && wsl_folder(top).is_none() {
        wait_until_free(Path::new(top))?;
    }
    let there = inside(top);
    let args: &[&str] = if force { &["worktree", "remove", "--force", &there] } else { &["worktree", "remove", &there] };
    git(root, args)?;
    if let Some(parent) = Path::new(top).parent().filter(|parent| parent.to_string_lossy().ends_with(".worktrees")) {
        let _ = std::fs::remove_dir(parent); // Only works when it is empty.
    }
    Ok(())
}

/// Waits until no program holds a folder. Windows refuses to delete one that a program is in,
/// and git would by then have deleted everything around it. Renaming is refused just the same.
fn wait_until_free(folder: &Path) -> Result<(), String> {
    let aside = PathBuf::from(format!("{}.removing", folder.to_string_lossy()));
    let deadline = Instant::now() + IN_USE_LIMIT;
    while folder.exists() {
        if std::fs::rename(folder, &aside).is_ok() {
            while let Err(err) = std::fs::rename(&aside, folder) {
                if Instant::now() > deadline + IN_USE_LIMIT {
                    return Err(format!("The folder is now called {} and could not be renamed back: {err}", aside.display()));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            break;
        }
        if Instant::now() > deadline {
            return Err(format!("The folder is still in use by a program: {}", folder.display()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// The folder name for a branch's worktree.
pub fn slug(branch: &str) -> String {
    let safe = |c: char| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '-' };
    let mut name: String = branch.chars().take(80).map(safe).collect();
    while name.contains("--") {
        name = name.replace("--", "-");
    }
    let name = name.trim_matches(['-', '.']);
    let stem = name.split('.').next().unwrap_or_default().to_ascii_lowercase();
    let device = ["con", "prn", "aux", "nul"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    match name {
        "" => "worktree".into(),
        name if device => format!("{name}-"),
        name => name.into(),
    }
}

/// A path without `..`, trailing separators or, on Windows, forward slashes.
pub fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => drop(plain.pop()),
            Component::CurDir => {}
            part => plain.push(part),
        }
    }
    plain
}

/// A path that git wrote, as this system writes it. Git inside WSL writes Linux paths.
pub fn native(path: &str, beside: &str) -> PathBuf {
    if !cfg!(windows) {
        return PathBuf::from(path);
    }
    let backslashes = path.replace('/', "\\");
    let mounted = path.strip_prefix("/mnt/").map(|rest| rest.split_once('/').unwrap_or((rest, "")));
    if let Some((drive, rest)) = mounted.filter(|(drive, _)| drive.len() == 1) {
        return PathBuf::from(format!("{}:\\{}", drive.to_uppercase(), rest.replace('/', "\\")));
    }
    match wsl_folder(beside) {
        Some((distribution, _)) if path.starts_with('/') => {
            PathBuf::from(format!(r"\\wsl.localhost\{distribution}{backslashes}"))
        }
        _ => PathBuf::from(backslashes),
    }
}

/// A path as the git that works on it writes it. The reverse of `native`.
fn inside(path: &str) -> String {
    wsl_folder(path).filter(|_| cfg!(windows)).map_or_else(|| path.to_string(), |(_, path)| path)
}

/// A program that does not open a console window on Windows.
fn hidden(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Runs git in a folder. Returns what it printed, or its complaint.
fn git(folder: &str, args: &[&str]) -> Result<String, String> {
    let mut command = match wsl_folder(folder).filter(|_| cfg!(windows)) {
        Some((distribution, path)) => {
            let mut wsl = hidden("wsl.exe");
            wsl.env("WSL_UTF8", "1");
            wsl.args(["-d", &distribution, "-e", "env", "GIT_TERMINAL_PROMPT=0", "git", "-C", &path]);
            wsl
        }
        None => {
            let mut git = hidden("git");
            git.args(["-C", folder]);
            git
        }
    };
    // These would point git at another repo, if muxboard was started from one of its hooks.
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR"] {
        command.env_remove(name);
    }
    let output = command
        // A repo's own settings can name a program that git starts to watch its files.
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("git could not be started: {err}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_string());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let complaint = |line: &str| line.strip_prefix("fatal: ").or(line.strip_prefix("error: ")).map(str::to_string);
    let complaints: Vec<String> = said.lines().filter_map(complaint).collect();
    Err(match (complaints.is_empty(), said.is_empty()) {
        (false, _) => complaints.join("\n"),
        (true, false) => said,
        (true, true) => format!("git {} failed", args.first().unwrap_or(&"")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A repo with one commit on `main`, in a folder of its own that goes away afterwards.
    struct TempRepo {
        dir: PathBuf,
        root: String,
    }

    impl TempRepo {
        fn new() -> TempRepo {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!("mb-git-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
            let dir = std::env::temp_dir().canonicalize().unwrap().join(name);
            // Windows spells a canonical path with a prefix that git does not understand.
            let dir = PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"));
            let root = dir.join("my app");
            std::fs::create_dir_all(&root).unwrap();
            let repo = TempRepo { root: root.to_string_lossy().into_owned(), dir };
            repo.git(&["init", "-q", "-b", "main"]);
            repo.git(&["config", "user.name", "Test"]);
            repo.git(&["config", "user.email", "test@example.invalid"]);
            repo.git(&["config", "commit.gpgsign", "false"]);
            std::fs::write(root.join("file.txt"), "one\n").unwrap();
            repo.git(&["add", "."]);
            repo.git(&["commit", "-q", "-m", "first"]);
            repo
        }

        fn git(&self, args: &[&str]) -> String {
            git(&self.root, args).unwrap()
        }

        fn path(&self, name: &str) -> String {
            self.dir.join(name).to_string_lossy().into_owned()
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_checkout_never_leads_to_another_computer() {
        let repo = TempRepo::new();
        let other = PathBuf::from(repo.path("other"));
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join(".git"), r"gitdir: \\127.0.0.1\mb-none\x").unwrap();
        assert_eq!(checkout(&other.to_string_lossy()), None);
        std::fs::remove_file(other.join(".git")).unwrap();
        std::fs::create_dir(other.join(".git")).unwrap();
        std::fs::write(other.join(".git/commondir"), r"\\127.0.0.1\mb-none\x").unwrap();
        assert_eq!(checkout(&other.to_string_lossy()), None);
    }

    /// What was approved for a repo would otherwise count for any folder that says it belongs to it.
    #[test]
    fn a_folder_cannot_claim_to_be_a_worktree_of_another_repo() {
        let repo = TempRepo::new();
        let real = add_worktree(&repo.root, "real", "main").unwrap();
        let link = std::fs::read_to_string(Path::new(&real).join(".git")).unwrap();
        let claims = PathBuf::from(repo.path("claims"));
        let root = || checkout(&claims.to_string_lossy()).unwrap().root;
        std::fs::create_dir_all(claims.join(".git")).unwrap();
        std::fs::write(claims.join(".git/commondir"), format!("{}/.git", repo.root)).unwrap();
        assert!(same_path(&root(), &claims.to_string_lossy()), "{}", root());
        std::fs::remove_dir_all(claims.join(".git")).unwrap();
        std::fs::write(claims.join(".git"), link).unwrap();
        assert!(same_path(&root(), &claims.to_string_lossy()), "{}", root());
        assert!(same_path(&checkout(&real).unwrap().root, &repo.root), "a real one still belongs to it");
    }

    #[test]
    fn git_does_not_start_the_program_that_a_repo_names_for_watching_files() {
        let repo = TempRepo::new();
        let ran = repo.path("ran").replace('\\', "/");
        repo.git(&["config", "core.fsmonitor", &format!("echo x > '{ran}'; false")]);
        let made = add_worktree(&repo.root, "new", "main").unwrap();
        remove_worktree(&repo.root, &made, true).unwrap();
        assert!(!Path::new(&ran).exists());
    }

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn branch(folder: &str) -> Option<String> {
        checkout(folder).and_then(|found| found.branch)
    }

    #[test]
    fn a_checkout_is_found_from_any_folder_inside_it() {
        let repo = TempRepo::new();
        let inner = Path::new(&repo.root).join("src").join("deep");
        std::fs::create_dir_all(&inner).unwrap();
        let (top, root) = (repo.root.clone(), repo.root.clone());
        let want = Checkout { top, root, branch: Some("main".into()), linked: false };
        assert_eq!(checkout(&repo.root), Some(want.clone()));
        assert_eq!(checkout(&inner.to_string_lossy()), Some(want.clone()));
        assert_eq!(checkout(&format!("{}/", repo.root)), Some(want));
    }

    #[test]
    fn a_folder_outside_any_repo_has_no_checkout() {
        let repo = TempRepo::new();
        assert_eq!(checkout(&repo.dir.to_string_lossy()), None);
        assert_eq!(checkout(&repo.path("missing")), None);
        assert_eq!(checkout(""), None);
    }

    #[test]
    fn a_branch_name_may_have_slashes_and_other_letters() {
        let repo = TempRepo::new();
        repo.git(&["switch", "-q", "-c", "feat/größe"]);
        assert_eq!(branch(&repo.root).as_deref(), Some("feat/größe"));
    }

    #[test]
    fn without_a_branch_the_short_hash_is_shown() {
        let repo = TempRepo::new();
        repo.git(&["checkout", "-q", "--detach"]);
        let hash = repo.git(&["rev-parse", "HEAD"]);
        assert_eq!(branch(&repo.root).as_deref(), Some(&hash[..7]));
    }

    #[test]
    fn a_branch_without_commits_already_has_its_name() {
        let repo = TempRepo::new();
        repo.git(&["switch", "-q", "--orphan", "fresh"]);
        assert_eq!(branch(&repo.root).as_deref(), Some("fresh"));
    }

    #[test]
    fn a_worktree_knows_its_repo() {
        let repo = TempRepo::new();
        let folder = add_worktree(&repo.root, "fix", "main").unwrap();
        let found = checkout(&folder).unwrap();
        assert_eq!(found, Checkout { top: folder, root: repo.root.clone(), branch: Some("fix".into()), linked: true });
    }

    #[test]
    fn a_worktree_with_relative_links_knows_its_repo() {
        let repo = TempRepo::new();
        let folder = add_worktree(&repo.root, "fix", "main").unwrap();
        std::fs::write(Path::new(&folder).join(".git"), "gitdir: ../../my app/.git/worktrees/fix\n").unwrap();
        assert_eq!(checkout(&folder).unwrap().root, repo.root);
    }

    #[test]
    fn a_submodule_is_a_repo_of_its_own() {
        let repo = TempRepo::new();
        let library = TempRepo::new();
        repo.git(&["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", &library.root, "lib"]);
        let inside = Path::new(&repo.root).join("lib").to_string_lossy().into_owned();
        let found = checkout(&inside).unwrap();
        assert_eq!((found.top.clone(), found.root.clone()), (inside.clone(), inside));
        assert!(!found.linked);
    }

    #[test]
    fn the_worktrees_of_a_bare_repo_belong_together() {
        let repo = TempRepo::new();
        let bare = repo.path("bare.git");
        repo.git(&["clone", "-q", "--bare", ".", &bare]);
        let folder = add_worktree(&bare, "main", "main").unwrap();
        let found = checkout(&folder).unwrap();
        assert_eq!(found.root, bare);
        assert_eq!(other_checkouts(&found).unwrap(), vec![], "the bare repo itself has nothing to open");
    }

    #[test]
    fn paths_from_git_inside_wsl_are_translated() {
        let beside = r"\\wsl.localhost\Ubuntu\home\x\app";
        if cfg!(windows) {
            let there = native("/home/x/app/.git/worktrees/fix", beside);
            assert_eq!(there, PathBuf::from(r"\\wsl.localhost\Ubuntu\home\x\app\.git\worktrees\fix"));
            let drive = native("/mnt/c/code/app/.git", r"C:\code\app.worktrees\fix");
            assert_eq!(drive, PathBuf::from(r"C:\code\app\.git"));
            assert_eq!(native("C:/code/app/.git", r"C:\code"), PathBuf::from(r"C:\code\app\.git"));
        } else {
            assert_eq!(native("/mnt/c/code", "/home/x"), PathBuf::from("/mnt/c/code"));
        }
    }

    #[test]
    fn a_folder_is_named_after_the_whole_branch() {
        assert_eq!(slug("feat/receipt-ocr"), "feat-receipt-ocr");
        assert_eq!(slug("fix_1.2"), "fix_1.2");
        assert_eq!(slug("größe/日本"), "größe-日本");
        assert_eq!(slug("a:b*c?\"<>|\\d"), "a-b-c-d");
        assert_eq!(slug("release/v1."), "release-v1", "Windows drops a dot at the end");
        assert_eq!(slug("con"), "con-", "a device name on Windows");
        assert_eq!(slug("///"), "worktree");
    }

    #[test]
    fn the_other_checkouts_are_listed_with_their_branches() {
        let repo = TempRepo::new();
        let fix = add_worktree(&repo.root, "fix", "main").unwrap();
        let gone = add_worktree(&repo.root, "gone", "main").unwrap();
        std::fs::remove_dir_all(&gone).unwrap();
        let main = checkout(&repo.root).unwrap();
        let linked = checkout(&fix).unwrap();
        assert_eq!(other_checkouts(&main).unwrap(), vec![linked.clone()], "without the one whose folder is gone");
        assert_eq!(other_checkouts(&linked).unwrap(), vec![main]);
    }

    #[test]
    fn a_new_branch_starts_at_its_base_and_follows_nothing() {
        let repo = TempRepo::new();
        let origin = TempRepo::new();
        origin.git(&["switch", "-q", "-c", "next"]);
        origin.git(&["commit", "-q", "--allow-empty", "-m", "second"]);
        repo.git(&["remote", "add", "origin", &origin.root]);
        repo.git(&["fetch", "-q", "origin"]);
        let folder = add_worktree(&repo.root, "feat/ocr", "origin/next").unwrap();
        assert_eq!(folder, repo.path(&format!("my app.worktrees{}feat-ocr", std::path::MAIN_SEPARATOR)));
        assert_eq!(git(&folder, &["log", "-1", "--format=%s"]).unwrap(), "second");
        assert!(git(&folder, &["rev-parse", "@{upstream}"]).is_err(), "a push must not go to the base");
    }

    #[test]
    fn an_existing_branch_is_checked_out() {
        let repo = TempRepo::new();
        let origin = TempRepo::new();
        origin.git(&["switch", "-q", "-c", "theirs"]);
        origin.git(&["commit", "-q", "--allow-empty", "-m", "their work"]);
        repo.git(&["remote", "add", "origin", &origin.root]);
        repo.git(&["fetch", "-q", "origin"]);
        repo.git(&["branch", "mine"]);
        repo.git(&["commit", "-q", "--allow-empty", "-m", "later"]);

        let mine = add_worktree(&repo.root, "mine", "main").unwrap();
        assert_eq!(git(&mine, &["log", "-1", "--format=%s"]).unwrap(), "first", "not moved to the base");
        let theirs = add_worktree(&repo.root, "theirs", "main").unwrap();
        assert_eq!(git(&theirs, &["log", "-1", "--format=%s"]).unwrap(), "their work");
        assert_eq!(git(&theirs, &["rev-parse", "--abbrev-ref", "@{upstream}"]).unwrap(), "origin/theirs");
    }

    #[test]
    fn the_end_of_a_longer_branch_name_is_a_new_branch() {
        let repo = TempRepo::new();
        repo.git(&["branch", "feat/csv"]);
        let folder = add_worktree(&repo.root, "csv", "main").unwrap();
        assert_eq!(branch(&folder).as_deref(), Some("csv"));
    }

    #[test]
    fn a_remote_branch_by_its_full_name_becomes_the_local_one() {
        let repo = TempRepo::new();
        let origin = TempRepo::new();
        origin.git(&["switch", "-q", "-c", "theirs"]);
        repo.git(&["remote", "add", "origin", &origin.root]);
        repo.git(&["fetch", "-q", "origin"]);
        let folder = add_worktree(&repo.root, "origin/theirs", "main").unwrap();
        assert_eq!(branch(&folder).as_deref(), Some("theirs"));
        assert!(folder.ends_with("theirs") && !folder.ends_with("origin-theirs"), "got {folder}");
    }

    #[test]
    fn a_folder_that_is_taken_is_not_reused() {
        let repo = TempRepo::new();
        let first = add_worktree(&repo.root, "a/b", "main").unwrap();
        let second = add_worktree(&repo.root, "a-b", "main").unwrap();
        assert!(first.ends_with("a-b"));
        assert!(second.ends_with("a-b-2"), "got {second}");
    }

    #[test]
    fn names_that_git_would_refuse_or_take_for_options_are_refused() {
        let repo = TempRepo::new();
        for name in ["", "-b", "--force", "a b", "a..b", "@{-1}", "x.lock"] {
            assert!(add_worktree(&repo.root, name, "main").is_err(), "{name:?} went through");
        }
        for base in ["", "--detach", "nothing-like-this"] {
            let refused = add_worktree(&repo.root, "ok", base).unwrap_err();
            assert!(refused.contains("no branch or commit"), "{base:?}: {refused}");
        }
        assert_eq!(branches(&repo.root).unwrap().local, vec!["main"], "and nothing is left behind");
        assert!(!Path::new(&repo.path("my app.worktrees")).exists());
    }

    #[test]
    fn a_branch_that_is_open_elsewhere_is_refused_in_gits_words() {
        let repo = TempRepo::new();
        let refused = add_worktree(&repo.root, "main", "main").unwrap_err();
        assert!(refused.contains("main") && !refused.starts_with("fatal"), "got {refused}");
    }

    #[test]
    fn branches_come_with_the_newest_first_and_without_the_remotes_head() {
        let repo = TempRepo::new();
        let origin = TempRepo::new();
        repo.git(&["remote", "add", "origin", &origin.root]);
        repo.git(&["fetch", "-q", "origin"]);
        repo.git(&["remote", "set-head", "origin", "main"]);
        repo.git(&["switch", "-q", "-c", "newer"]);
        repo.git(&["-c", "user.name=T", "commit", "-q", "--allow-empty", "-m", "x", "--date", "2031-01-01T00:00:00"]);
        let list = branches(&repo.root).unwrap();
        assert_eq!(list.local.len(), 2, "got {list:?}");
        assert_eq!(list.remote, vec!["origin/main"]);
    }

    #[test]
    fn removing_a_worktree_keeps_its_branch() {
        let repo = TempRepo::new();
        let folder = add_worktree(&repo.root, "fix", "main").unwrap();
        assert_eq!(unsaved_work(&folder).unwrap(), None);
        remove_worktree(&repo.root, &folder, false).unwrap();
        assert!(!Path::new(&folder).exists());
        assert!(!Path::new(&repo.path("my app.worktrees")).exists(), "nor an empty folder around it");
        assert!(branches(&repo.root).unwrap().local.contains(&"fix".to_string()));
    }

    #[test]
    fn a_worktree_with_unsaved_work_is_removed_only_by_force() {
        let repo = TempRepo::new();
        let folder = add_worktree(&repo.root, "fix", "main").unwrap();
        std::fs::write(Path::new(&folder).join("new.txt"), "x").unwrap();
        let why = || unsaved_work(&folder).unwrap().unwrap();
        assert!(why().starts_with("1 file has changes that are not committed."), "got {}", why());
        std::fs::write(Path::new(&folder).join("file.txt"), "changed").unwrap();
        assert!(why().starts_with("2 files have changes that are not committed."), "got {}", why());
        assert!(remove_worktree(&repo.root, &folder, false).is_err());
        assert!(Path::new(&folder).join("new.txt").exists());
        remove_worktree(&repo.root, &folder, true).unwrap();
        assert!(!Path::new(&folder).exists());
    }

    #[test]
    fn commits_on_no_branch_count_as_unsaved_work() {
        let repo = TempRepo::new();
        let folder = add_worktree(&repo.root, "fix", "main").unwrap();
        git(&folder, &["checkout", "-q", "--detach"]).unwrap();
        assert_eq!(unsaved_work(&folder).unwrap(), None, "the commit is still on a branch");
        git(&folder, &["commit", "-q", "--allow-empty", "-m", "loose"]).unwrap();
        let why = unsaved_work(&folder).unwrap().unwrap();
        assert!(why.starts_with("It has commits that are on no branch."), "got {why}");
    }

    #[test]
    fn a_worktree_with_submodules_asks_because_git_wants_force() {
        let repo = TempRepo::new();
        let library = TempRepo::new();
        repo.git(&["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", &library.root, "lib"]);
        repo.git(&["commit", "-q", "-m", "with a library"]);
        let folder = add_worktree(&repo.root, "fix", "main").unwrap();
        assert_eq!(unsaved_work(&folder).unwrap(), None, "they are not checked out in it");
        git(&folder, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "update", "--init"]).unwrap();
        assert!(remove_worktree(&repo.root, &folder, false).is_err());
        let why = unsaved_work(&folder).unwrap().unwrap();
        assert!(why.contains("submodules"), "got {why}");
        remove_worktree(&repo.root, &folder, true).unwrap();
        assert!(!Path::new(&folder).exists());
    }

    #[test]
    fn a_missing_folder_is_an_error_and_not_a_crash() {
        assert!(git("/no/such/folder/muxboard", &["status"]).is_err());
    }

    /// On Windows a program whose folder is inside the worktree keeps it from being removed.
    #[cfg(windows)]
    #[test]
    fn a_worktree_in_use_is_left_whole() {
        let repo = TempRepo::new();
        let folder = add_worktree(&repo.root, "fix", "main").unwrap();
        let inner = Path::new(&folder).join("inner");
        std::fs::create_dir(&inner).unwrap();
        let mut command = hidden("cmd.exe");
        command.args(["/c", "echo started& pause"]).current_dir(&inner).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut program = command.spawn().unwrap();
        // It is in the folder only once it runs, which is some time after it was started.
        let mut first = [0];
        std::io::Read::read_exact(program.stdout.as_mut().unwrap(), &mut first).unwrap();
        let refused = remove_worktree(&repo.root, &folder, true).unwrap_err();
        assert!(refused.contains("still in use"), "got {refused}");
        assert!(Path::new(&folder).join("file.txt").exists());
        assert!(checkout(&folder).is_some());
        program.kill().unwrap();
        program.wait().unwrap();
        remove_worktree(&repo.root, &folder, true).unwrap();
    }
}
