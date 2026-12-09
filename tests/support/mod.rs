//! Runs the `fico` binary for the tests: with a temporary `FICO_HOME`,
//! every `FICO_*` variable cleared, stdin closed or piped, or a terminal
//! that answers its questions, `COLUMNS=100`, and, against a server,
//! `FICO_ENDPOINT` and `FICO_API_KEY=secret`.
#![allow(dead_code, reason = "each test crate uses a subset")]

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

/// The API key that [`Fico::server`] passes.
pub const API_KEY: &str = "secret";

/// Starts `command`, retrying while its binary is busy (`ETXTBSY`), for up
/// to 10 seconds. A test that copies the binary with [`install`] has it open
/// for writing for a moment, and a child that another test's thread forks
/// then holds that open file until it runs its own program, so starting the
/// copy fails until the child does.
///
/// # Panics
///
/// When the command can't start.
fn start(command: &mut Command) -> Child {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match command.spawn() {
            Err(e) if e.kind() == ErrorKind::ExecutableFileBusy && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result.expect("fico runs"),
        }
    }
}

/// A run of `fico` to set up.
pub struct Fico {
    command: Command,
    stdin: Option<Vec<u8>>,
    home: PathBuf,
}

impl Fico {
    /// `fico` with `args`, in a clean environment.
    pub fn new(args: &[&str]) -> Fico {
        Fico::binary(Path::new(env!("CARGO_BIN_EXE_fico")), args)
    }

    /// The `fico` binary at `program`, such as a copy of it that a test
    /// installed, with `args`, in a clean environment.
    pub fn binary(program: &Path, args: &[&str]) -> Fico {
        let home = temp_dir("home");
        let mut command = Command::new(program);
        command.args(args);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("FICO_") {
                command.env_remove(name);
            }
        }
        command
            .env("FICO_HOME", &home)
            .env("COLUMNS", "100")
            .env_remove("NO_COLOR")
            .env_remove("CLICOLOR_FORCE");
        Fico {
            command,
            stdin: None,
            home,
        }
    }

    /// Reaches the platform at `url`, the mock server's, with the API key
    /// [`API_KEY`].
    pub fn server(mut self, url: &str) -> Fico {
        self.command
            .env("FICO_ENDPOINT", url)
            .env("FICO_API_KEY", API_KEY);
        self
    }

    /// Sets the environment variable `name`.
    pub fn env(mut self, name: &str, value: &str) -> Fico {
        self.command.env(name, value);
        self
    }

    /// Removes the environment variable `name`.
    pub fn env_remove(mut self, name: &str) -> Fico {
        self.command.env_remove(name);
        self
    }

    /// Runs the command in the directory `dir`.
    pub fn current_dir(mut self, dir: &Path) -> Fico {
        self.command.current_dir(dir);
        self
    }

    /// Pipes `stdin` to the command, instead of closing its stdin.
    pub fn stdin(mut self, stdin: &str) -> Fico {
        self.stdin = Some(stdin.as_bytes().to_vec());
        self
    }

    /// Runs the command and waits for it.
    pub fn run(mut self) -> Run {
        let stdin = match self.stdin {
            Some(_) => Stdio::piped(),
            None => Stdio::null(),
        };
        let mut child = start(
            self.command
                .stdin(stdin)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        );
        if let Some(input) = self.stdin.take() {
            let mut stdin = child.stdin.take().expect("stdin is piped");
            stdin.write_all(&input).expect("stdin is written");
        }
        let output = child.wait_with_output().expect("fico ends");
        let _ = std::fs::remove_dir_all(&self.home);
        Run(output)
    }

    /// Runs the command with its stdout piped to a reader that closes it
    /// right away, as `fico … | head` has it once `head` is done, and waits
    /// for it. Its stdout is empty.
    pub fn run_with_closed_stdout(mut self) -> Run {
        let mut child = start(
            self.command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        );
        drop(child.stdout.take());
        let output = child.wait_with_output().expect("fico ends");
        let _ = std::fs::remove_dir_all(&self.home);
        Run(output)
    }

    /// Runs the command with its stdin and stderr on a terminal, a
    /// pseudo-terminal, so that it can ask questions, and its stdout piped.
    /// Each of `answers` waits until the terminal shows its text, then
    /// types its keys, such as `"\r"` for Enter or `"\x1b[B\r"` for Down
    /// then Enter. The run's stderr is what the terminal showed.
    ///
    /// # Panics
    ///
    /// When a text doesn't show within 10 seconds.
    #[cfg(unix)]
    pub fn run_in_terminal(self, answers: &[(&str, &str)]) -> Run {
        use std::os::unix::ffi::OsStrExt;
        use std::sync::{Arc, Mutex};

        use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
        use rustix::termios::{Winsize, tcsetwinsize};

        let Fico {
            mut command, home, ..
        } = self;
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).expect("a terminal opens");
        grantpt(&master).expect("the terminal is granted");
        unlockpt(&master).expect("the terminal is unlocked");
        let name = ptsname(&master, Vec::new()).expect("the terminal has a name");
        let terminal = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(std::ffi::OsStr::from_bytes(name.as_bytes()))
            .expect("the terminal opens");
        // Wide, so that no question wraps.
        let size = Winsize {
            ws_row: 50,
            ws_col: 200,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        tcsetwinsize(&terminal, size).expect("the terminal's size is set");
        let child = start(
            command
                .env("NO_COLOR", "1")
                .stdin(terminal.try_clone().expect("the terminal is cloned"))
                .stdout(Stdio::piped())
                .stderr(terminal),
        );
        // The command keeps the terminal's ends open until it is dropped,
        // and the screen's reader stops only once they are all closed.
        drop(command);
        let screen = Arc::new(Mutex::new(Vec::new()));
        let mut reader = std::fs::File::from(master.try_clone().expect("the terminal is cloned"));
        let shown = Arc::clone(&screen);
        let reading = std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(n @ 1..) = reader.read(&mut buffer) {
                shown.lock().unwrap().extend_from_slice(&buffer[..n]);
            }
        });
        let mut keyboard = std::fs::File::from(master);
        let mut seen = 0;
        for (text, keys) in answers {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let shown = String::from_utf8_lossy(&screen.lock().unwrap()).into_owned();
                if let Some(at) = shown.get(seen..).and_then(|rest| rest.find(text)) {
                    seen += at + text.len();
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "the terminal never showed {text:?}:\n{shown}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            // The question reads its keys once it has drawn its choices.
            std::thread::sleep(Duration::from_millis(200));
            keyboard
                .write_all(keys.as_bytes())
                .expect("the keys are typed");
        }
        let output = child.wait_with_output().expect("fico ends");
        drop(keyboard);
        reading.join().expect("the screen is read");
        let _ = std::fs::remove_dir_all(&home);
        let stderr = screen.lock().unwrap().clone();
        Run(Output {
            status: output.status,
            stdout: output.stdout,
            stderr,
        })
    }

    /// Starts the command with its stdin and stdout piped, to talk to it
    /// line by line, as an MCP client talks to `mcp serve`.
    pub fn spawn(mut self) -> Session {
        let mut child = start(
            self.command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        );
        Session {
            stdin: child.stdin.take(),
            stdout: BufReader::new(child.stdout.take().expect("stdout is piped")),
            child,
            home: self.home.clone(),
        }
    }
}

/// A running `fico`, from [`Fico::spawn`]. Dropping it kills the command.
pub struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    home: PathBuf,
}

impl Session {
    /// Writes `line` and a newline to the command's stdin.
    pub fn write_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{line}").expect("stdin is written");
        stdin.flush().expect("stdin is flushed");
    }

    /// The next line of the command's stdout, without its newline, or
    /// `None` when stdout is closed.
    pub fn read_line(&mut self) -> Option<String> {
        let mut line = String::new();
        match self.stdout.read_line(&mut line).expect("stdout is read") {
            0 => None,
            _ => Some(line.trim_end_matches('\n').to_owned()),
        }
    }

    /// Closes stdin, waits for the command, and returns what it printed:
    /// the rest of stdout, after the lines already read, and stderr.
    pub fn close(mut self) -> Run {
        drop(self.stdin.take());
        let mut stdout = Vec::new();
        self.stdout
            .read_to_end(&mut stdout)
            .expect("stdout is read");
        let mut stderr = Vec::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            pipe.read_to_end(&mut stderr).expect("stderr is read");
        }
        let status = self.child.wait().expect("fico ends");
        Run(Output {
            status,
            stdout,
            stderr,
        })
    }

    /// Whether the command is still running.
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Stops the command, and returns what it printed on stderr.
    pub fn kill(mut self) -> String {
        let _ = self.child.kill();
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            pipe.read_to_string(&mut stderr).expect("stderr is read");
        }
        stderr
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// What a run of `fico` printed, and its exit code.
pub struct Run(pub Output);

impl Run {
    /// The exit code.
    pub fn code(&self) -> Option<i32> {
        self.0.status.code()
    }

    /// stdout, as text.
    pub fn stdout(&self) -> &str {
        std::str::from_utf8(&self.0.stdout).expect("stdout is UTF-8")
    }

    /// stderr, as text.
    pub fn stderr(&self) -> &str {
        std::str::from_utf8(&self.0.stderr).expect("stderr is UTF-8")
    }

    /// stdout, as JSON.
    pub fn json(&self) -> Value {
        serde_json::from_str(self.stdout()).unwrap_or_else(|e| {
            panic!(
                "stdout is not JSON ({e}): {}\nstderr: {}",
                self.stdout(),
                self.stderr()
            )
        })
    }
}

/// Installs the `fico` binary in the `bin` directory of the FICO home
/// `home`, as the install script does, with an `install.json` of `channel`
/// unless it is `None`, and returns its path. A copy, not a hard link: a
/// link shares the file that other tests run, which Windows can't delete,
/// and which macOS can kill when cargo relinks it. On macOS, the copy is a
/// clone, which costs nothing.
pub fn install(home: &Path, channel: Option<&str>) -> PathBuf {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).expect("the bin directory is created");
    let exe = bin.join(if cfg!(windows) { "fico.exe" } else { "fico" });
    let source = Path::new(env!("CARGO_BIN_EXE_fico"));
    std::fs::copy(source, &exe).expect("the binary is copied");
    if let Some(channel) = channel {
        let json = format!("{{\n  \"channel\": \"{channel}\",\n  \"version\": \"0.0.1\"\n}}\n");
        std::fs::write(home.join("install.json"), json).expect("install.json is written");
    }
    exe
}

/// A new directory under the temporary directory, unique to this process
/// and call.
pub fn temp_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("fico-cli-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the temporary directory is created");
    dir
}
