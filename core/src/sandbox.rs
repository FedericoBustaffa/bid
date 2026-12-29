//! Runs Python that nobody has checked: the student's and the tutor's.
//!
//! It sees no files of the student's, no network and no other processes. If that isn't
//! possible, nothing runs. Linux does it with Bubblewrap, in an empty system with only
//! `/usr`, read-only. Windows does the same inside WSL, and macOS has its own sandbox.

use std::{
    io::{ErrorKind, Read, Write},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// For a whole run, whatever it does.
const TIME: Duration = Duration::from_secs(10);
/// The most output to keep, in bytes.
const OUTPUT: u64 = 1_000_000;
const HARNESS: &str = include_str!("harness.py");
/// Takes the harness from the first line of input. Without spaces or double quotes, it
/// reaches Python the same through any system's command line.
const START: &str = "exec(__import__('json').loads(input()))";
const ENVIRONMENT: [(&str, &str); 4] = [("LANG", "C.UTF-8"), ("OPENBLAS_NUM_THREADS", "1"), ("OMP_NUM_THREADS", "1"), ("MPLBACKEND", "agg")];

#[derive(Debug)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub too_slow: bool,
    /// It was stopped for this. On Linux it gets a `MemoryError` instead.
    pub too_big: bool,
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::*;

    pub const FAILS: [&str; 3] = ["bwrap:", "prlimit:", "timeout:"];

    pub struct Place;

    #[cfg(not(windows))]
    pub fn command() -> Result<(Command, Place), String> {
        let mut command = Command::new("bwrap");
        isolate(&mut command);
        Ok((command, Place))
    }

    /// The Linux of WSL, which has to be installed. Ending `wsl.exe` may not end what it
    /// started, so there is a second limit on the time inside.
    #[cfg(windows)]
    pub fn command() -> Result<(Command, Place), String> {
        static READY: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        if READY.get().is_none() {
            for program in ["bwrap", "python3"] {
                let found = wsl().args([program, "--version"]).stdin(Stdio::null()).output();
                if !found.is_ok_and(|o| o.status.success()) {
                    return Err("running code on Windows needs WSL with Bubblewrap and Python. Once, run `wsl --install -d Ubuntu` in a terminal, restart if it asks, and then in Ubuntu `sudo apt install bubblewrap python3 python3-numpy`".into());
                }
            }
            let _ = READY.set(());
        }
        let mut command = wsl();
        command.args(["timeout", "-s", "KILL", "11", "bwrap"]);
        isolate(&mut command);
        Ok((command, Place))
    }

    /// Never as root, which the limit on processes doesn't hold.
    #[cfg(windows)]
    fn wsl() -> Command {
        let mut command = Command::new("wsl.exe");
        command.args(["--user", "nobody", "--cd", "/", "--exec"]);
        crate::quiet(&mut command);
        command
    }

    fn isolate(command: &mut Command) {
        command.args(["--unshare-all", "--unshare-user", "--disable-userns", "--die-with-parent", "--new-session", "--cap-drop", "ALL", "--clearenv"]);
        for (name, value) in [("PATH", "/usr/bin"), ("HOME", "/tmp")].into_iter().chain(ENVIRONMENT) {
            command.args(["--setenv", name, value]);
        }
        command.args(["--ro-bind", "/usr", "/usr"]);
        for folder in ["/lib", "/lib64", "/bin"] {
            if cfg!(windows) || std::path::Path::new(folder).exists() {
                command.args(["--symlink", &format!("usr{folder}"), folder]);
            }
        }
        // Where some systems keep the way to their libraries.
        for path in ["/etc/ld.so.cache", "/etc/alternatives"] {
            command.args(["--ro-bind-try", path, path]);
        }
        command.args(["--proc", "/proc", "--dev", "/dev", "--remount-ro", "/dev", "--size", "50000000", "--tmpfs", "/tmp", "--chdir", "/tmp"]);
        // Memory for each process, seconds of work, processes, and the size of a file.
        command.args(["prlimit", "--as=1500000000", "--cpu=12", "--nproc=8", "--fsize=50000000", "--core=0"]);
        command.args(["python3", "-I", "-c", START]);
    }

    /// The kernel limits it.
    pub fn too_big(_: &Child) -> bool {
        false
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::{fs, path::{Path, PathBuf}};

    pub const FAILS: [&str; 1] = ["sandbox-exec:"];
    /// In bytes. macOS doesn't enforce a limit of its own.
    const MEMORY: u64 = 1_500_000_000;
    /// Only where programs live can be read. Starting other processes, the network and
    /// everything else is refused.
    const RULES: &str = r#"(version 1)
(deny default)
(import "system.sb")
(allow process-exec*)
(allow file-read-metadata)
(allow file-read* (subpath "/usr") (subpath "/bin") (subpath "/System") (subpath "/opt/homebrew")
    (subpath "/Library/Frameworks") (subpath "/Library/Developer") (subpath "/Applications/Xcode.app") (subpath (param "PLACE")))
(deny file-read* (subpath "/usr/local/var") (subpath "/opt/homebrew/var"))
(allow file-write* (subpath (param "PLACE")))
(deny process-fork)
(deny network*)"#;
    /// `/usr/bin/python3` only looks for one of these, or offers to install it.
    const PYTHONS: [&str; 5] = [
        "/opt/homebrew/bin/python3",
        "/usr/local/bin/python3",
        "/Library/Frameworks/Python.framework/Versions/Current/bin/python3",
        "/Library/Developer/CommandLineTools/usr/bin/python3",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/python3",
    ];

    /// The one folder it can write in, gone after the run.
    pub struct Place(PathBuf);

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub fn command() -> Result<(Command, Place), String> {
        let python = PYTHONS.into_iter().find(|p| Path::new(p).exists()).ok_or("running code needs Python 3. Run `xcode-select --install` in a terminal once")?;
        // The rules want the real path, without links.
        let folder = std::env::temp_dir().canonicalize().map(|t| t.join(format!("bid-{}", uuid::Uuid::new_v4())));
        let place = folder.and_then(|f| fs::create_dir(&f).map(|_| Place(f))).map_err(|e| format!("the code can't be run: {e}"))?;
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "ulimit -t 12; ulimit -f 100000; ulimit -c 0; exec \"$@\"", "sh", "/usr/bin/sandbox-exec", "-p", RULES, "-D"]);
        command.arg(format!("PLACE={}", place.0.display())).args([python, "-I", "-c", START]);
        command.current_dir(&place.0).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", &place.0).env("TMPDIR", &place.0).envs(ENVIRONMENT);
        Ok((command, place))
    }

    pub fn too_big(child: &Child) -> bool {
        let mut usage: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
        // The structure is the one this version of the call fills in.
        let done = unsafe { libc::proc_pid_rusage(child.id() as i32, libc::RUSAGE_INFO_V4, (&raw mut usage).cast()) };
        done == 0 && usage.ri_phys_footprint > MEMORY
    }
}

/// Runs the harness with a task on its standard input.
pub fn run(task: &str) -> Result<Output, String> {
    let (mut command, _place) = system::command()?;
    let task = format!("{}\n{task}", serde_json::Value::from(HARNESS));
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| match e.kind() {
        ErrorKind::NotFound => "running code needs bubblewrap (the `bwrap` command), which isn't installed on this computer".to_string(),
        _ => format!("the code can't be run: {e}"),
    })?;
    let mut stdin = child.stdin.take().expect("piped");
    let (stdout, stderr) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    let start = Instant::now();
    let (stdout, stderr, too_slow, too_big) = std::thread::scope(|scope| {
        // It may end without reading its task, which its output explains better than this error.
        scope.spawn(move || drop(stdin.write_all(task.as_bytes())));
        let (out, err) = (scope.spawn(|| read(stdout)), scope.spawn(|| read(stderr)));
        let (mut too_slow, mut too_big) = (false, false);
        while matches!(child.try_wait(), Ok(None)) {
            too_slow = start.elapsed() > TIME;
            too_big = system::too_big(&child);
            if too_slow || too_big {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (out.join().unwrap_or_default(), err.join().unwrap_or_default(), too_slow, too_big)
    });
    if system::FAILS.iter().any(|program| stderr.starts_with(program)) {
        return Err(format!("the code can't be run in isolation here: {}", stderr.trim()));
    }
    Ok(Output { stdout, stderr, too_slow, too_big })
}

/// Closing the pipe early stops a program that writes without end.
fn read(from: impl Read) -> String {
    let mut bytes = Vec::new();
    let _ = from.take(OUTPUT).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}
