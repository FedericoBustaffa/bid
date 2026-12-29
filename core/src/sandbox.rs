//! Runs Python that nobody has checked: the student's and the tutor's.
//!
//! Bubblewrap gives it an empty system with only `/usr`, read-only: no files of the
//! student's, no network, no other processes. If that isn't possible, nothing runs.

use std::{
    io::{ErrorKind, Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// For a whole run, whatever it does.
const TIME: Duration = Duration::from_secs(10);
/// The most output to keep, in bytes.
const OUTPUT: u64 = 1_000_000;
const HARNESS: &str = include_str!("harness.py");

#[derive(Debug)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub too_slow: bool,
}

/// Runs the harness with a task on its standard input.
pub fn run(task: &str) -> Result<Output, String> {
    let mut command = Command::new("bwrap");
    command.args(["--unshare-all", "--unshare-user", "--disable-userns", "--die-with-parent", "--new-session", "--cap-drop", "ALL", "--clearenv"]);
    for (name, value) in [("PATH", "/usr/bin"), ("HOME", "/tmp"), ("LANG", "C.UTF-8"), ("OPENBLAS_NUM_THREADS", "1"), ("OMP_NUM_THREADS", "1"), ("MPLBACKEND", "agg")] {
        command.args(["--setenv", name, value]);
    }
    command.args(["--ro-bind", "/usr", "/usr"]);
    for folder in ["/lib", "/lib64", "/bin"] {
        if Path::new(folder).exists() {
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
    command.args(["python3", "-I", "-c", HARNESS]);

    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| match e.kind() {
        ErrorKind::NotFound => "running code needs bubblewrap (the `bwrap` command), which isn't installed on this computer".to_string(),
        _ => format!("the code can't be run: {e}"),
    })?;
    let mut stdin = child.stdin.take().expect("piped");
    let (stdout, stderr) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    let start = Instant::now();
    let (stdout, stderr, too_slow) = std::thread::scope(|scope| {
        // It may end without reading its task, which its output explains better than this error.
        scope.spawn(move || drop(stdin.write_all(task.as_bytes())));
        let (out, err) = (scope.spawn(|| read(stdout)), scope.spawn(|| read(stderr)));
        let mut too_slow = false;
        while matches!(child.try_wait(), Ok(None)) {
            if start.elapsed() > TIME {
                too_slow = true;
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (out.join().unwrap_or_default(), err.join().unwrap_or_default(), too_slow)
    });
    if stderr.starts_with("bwrap:") || stderr.starts_with("prlimit:") {
        return Err(format!("the code can't be run in isolation here: {}", stderr.trim()));
    }
    Ok(Output { stdout, stderr, too_slow })
}

/// Closing the pipe early stops a program that writes without end.
fn read(from: impl Read) -> String {
    let mut bytes = Vec::new();
    let _ = from.take(OUTPUT).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}
