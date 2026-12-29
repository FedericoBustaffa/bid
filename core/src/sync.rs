//! Keeps the data folder in step with a private git repository.
//!
//! History files are only ever written by the device they are named after, so
//! merging them can't conflict. Only `config/` can, and there this device wins,
//! except when it first connects: then the shared settings do.

use std::{fs, io, path::{Path, PathBuf}, process::{Output, Stdio}, time::Duration};
use tokio::process::Command;

const BRANCH: &str = "main";
const SHARED: [&str; 3] = ["config", "events", "sessions"];
/// Everything else in the data folder is ignored, whatever ends up there.
const EXCLUDE: &str = "/*\n!/config/\n!/events/\n!/sessions/\n*.tmp\n";
/// Settings are taken whole from one side, never mixed line by line.
const ATTRIBUTES: &str = "*.json -merge\n";
const NETWORK_LIMIT: Duration = Duration::from_secs(60);

pub struct Sync {
    data: PathBuf,
    /// One git operation at a time.
    lock: tokio::sync::Mutex<()>,
}

impl Sync {
    pub fn new(data: &Path) -> Self {
        Self { data: data.into(), lock: Default::default() }
    }

    /// The connected repository, if any.
    pub async fn remote(&self) -> Result<Option<String>, String> {
        if !self.data.join(".git").exists() {
            return Ok(None);
        }
        let out = self.run(&["config", "--get", "remote.origin.url"]).await?;
        Ok(out.status.success().then(|| stdout(&out)).filter(|url| !url.is_empty()))
    }

    /// Connects to a repository and syncs. A failure leaves nothing connected.
    pub async fn connect(&self, url: &str) -> Result<(), String> {
        let _guard = self.lock.lock().await;
        let url = url.trim();
        check_address(url)?;
        if self.remote().await?.is_some() {
            return Err("Disconnect the current repository first.".into());
        }
        self.prepare().await?;
        self.git(&["remote", "add", "origin", url]).await?;
        let result = async {
            self.check_contents().await?;
            self.exchange().await
        }
        .await;
        if result.is_err() {
            self.git(&["remote", "remove", "origin"]).await?;
        }
        result.map(|_| ())
    }

    /// Stops syncing. Nothing is deleted, here or in the repository.
    pub async fn disconnect(&self) -> Result<(), String> {
        let _guard = self.lock.lock().await;
        if self.remote().await?.is_some() {
            self.git(&["remote", "remove", "origin"]).await?;
        }
        Ok(())
    }

    /// Sends and receives. Returns whether anything arrived from other devices.
    pub async fn sync(&self) -> Result<bool, String> {
        let _guard = self.lock.lock().await;
        if self.remote().await?.is_none() {
            return Ok(false);
        }
        self.exchange().await
    }

    async fn prepare(&self) -> Result<(), String> {
        fs::create_dir_all(&self.data).map_err(disk)?;
        if !self.data.join(".git").exists() {
            self.git(&["init", "-q", "-b", BRANCH]).await?;
        }
        let info = self.data.join(".git/info");
        fs::create_dir_all(&info).map_err(disk)?;
        fs::write(info.join("exclude"), EXCLUDE).map_err(disk)?;
        fs::write(info.join("attributes"), ATTRIBUTES).map_err(disk)
    }

    /// Refuses a repository that is clearly used for something else.
    async fn check_contents(&self) -> Result<(), String> {
        let heads = self.network(&["ls-remote", "--heads", "origin"]).await?;
        if heads.is_empty() {
            return Ok(());
        }
        let foreign = "This repository already holds other files. Use an empty one, or one made by this app.";
        if !heads.lines().any(|l| l.ends_with(&format!("refs/heads/{BRANCH}"))) {
            return Err(foreign.into());
        }
        self.fetch().await?;
        let names = self.git(&["ls-tree", "--name-only", &format!("origin/{BRANCH}")]).await?;
        let known = |name: &str| SHARED.contains(&name) || name.eq_ignore_ascii_case("readme.md");
        if names.lines().all(known) { Ok(()) } else { Err(foreign.into()) }
    }

    async fn exchange(&self) -> Result<bool, String> {
        let mut received = false;
        for _ in 0..4 {
            self.commit().await?;
            self.fetch().await?;
            received |= self.merge().await?;
            if !self.has_ref("HEAD").await? || !self.ahead().await? {
                return Ok(received);
            }
            let out = self.run_limited(&["push", "-q", "origin", &format!("HEAD:refs/heads/{BRANCH}")]).await?;
            if out.status.success() {
                return Ok(received);
            }
            // Another device pushed in between: take its changes and try again.
            let error = stderr(&out);
            if !["fetch first", "non-fast-forward", "cannot lock ref"].iter().any(|s| error.contains(s)) {
                return Err(explain(&error));
            }
        }
        Err("Other devices keep syncing at the same time. Trying again later.".into())
    }

    async fn commit(&self) -> Result<(), String> {
        self.git(&["add", "-A"]).await?;
        let staged = self.run(&["diff", "--cached", "--quiet"]).await?;
        match staged.status.code() {
            Some(0) => Ok(()),
            Some(1) => self.git(&["commit", "-q", "-m", "Sync"]).await.map(|_| ()),
            _ => Err(explain(&stderr(&staged))),
        }
    }

    async fn fetch(&self) -> Result<(), String> {
        self.network(&["fetch", "-q", "origin"]).await.map(|_| ())
    }

    async fn merge(&self) -> Result<bool, String> {
        let theirs = format!("origin/{BRANCH}");
        if !self.has_ref(&theirs).await? {
            return Ok(false);
        }
        let mut prefer = "-Xtheirs";
        if self.has_ref("HEAD").await? {
            if self.run(&["merge-base", "--is-ancestor", &theirs, "HEAD"]).await?.status.success() {
                return Ok(false);
            }
            if self.run(&["merge-base", "HEAD", &theirs]).await?.status.success() {
                prefer = "-Xours";
            }
        }
        let out = self.run(&["merge", "-q", "--no-edit", "--allow-unrelated-histories", prefer, &theirs]).await?;
        if out.status.success() {
            return Ok(true);
        }
        let _ = self.run(&["merge", "--abort"]).await;
        Err(explain(&format!("{}\n{}", stderr(&out), stdout(&out))))
    }

    async fn ahead(&self) -> Result<bool, String> {
        let theirs = format!("origin/{BRANCH}");
        if !self.has_ref(&theirs).await? {
            return Ok(true);
        }
        Ok(self.git(&["rev-list", "--count", &format!("{theirs}..HEAD")]).await? != "0")
    }

    async fn has_ref(&self, name: &str) -> Result<bool, String> {
        Ok(self.run(&["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")]).await?.status.success())
    }

    async fn git(&self, args: &[&str]) -> Result<String, String> {
        checked(self.run(args).await?)
    }

    async fn network(&self, args: &[&str]) -> Result<String, String> {
        checked(self.run_limited(args).await?)
    }

    async fn run_limited(&self, args: &[&str]) -> Result<Output, String> {
        tokio::time::timeout(NETWORK_LIMIT, self.run(args))
            .await
            .map_err(|_| "The repository took too long to answer.".to_string())?
    }

    async fn run(&self, args: &[&str]) -> Result<Output, String> {
        let mut command = Command::new("git");
        #[cfg(windows)]
        crate::quiet(command.as_std_mut());
        command
            .current_dir(&self.data)
            // Nothing here should depend on personal git settings, or ask questions.
            .args(["-c", "user.name=Break It Down", "-c", "user.email=sync@localhost"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false", "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "true")
            .env("GCM_INTERACTIVE", "never")
            .env("SSH_ASKPASS", "true")
            .env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes -oConnectTimeout=15")
            // Never look for a repository above the data folder.
            .env("GIT_CEILING_DIRECTORIES", self.data.parent().unwrap_or(&self.data))
            .stdin(Stdio::null())
            .kill_on_drop(true);
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            command.env_remove(name);
        }
        command.output().await.map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => "Sync needs git, which isn't installed.".into(),
            _ => format!("git could not start: {e}"),
        })
    }
}

fn check_address(url: &str) -> Result<(), String> {
    let known = ["https://", "ssh://", "git@"].iter().any(|start| url.starts_with(start)) || Path::new(url).is_absolute();
    if known && !url.contains(char::is_whitespace) {
        Ok(())
    } else {
        Err("Use the repository's address, such as git@github.com:you/bid-data.git".into())
    }
}

fn checked(out: Output) -> Result<String, String> {
    if out.status.success() { Ok(stdout(&out)) } else { Err(explain(&stderr(&out))) }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).trim().into()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).trim().into()
}

fn disk(e: io::Error) -> String {
    format!("The data folder can't be written: {e}")
}

fn explain(error: &str) -> String {
    let has = |parts: &[&str]| parts.iter().any(|p| error.contains(p));
    if has(&["Could not resolve host", "Network is unreachable", "Connection timed out", "No route to host", "Couldn't connect", "Failed to connect"]) {
        "Offline. Changes are kept and will sync later.".into()
    } else if has(&["Permission denied", "Authentication failed", "could not read Username", "Host key verification failed"]) {
        "GitHub refused access. Check that git on this computer can open the repository.".into()
    } else if has(&["xcrun:", "xcode-select", "developer tools"]) {
        "Sync needs git. Run `xcode-select --install` in a terminal once.".into()
    } else if has(&["not found", "does not appear to be a git repository", "does not exist"]) {
        "Repository not found, or this computer has no access to it.".into()
    } else {
        format!("Sync failed: {}", error.lines().last().unwrap_or("git gave no reason"))
    }
}
