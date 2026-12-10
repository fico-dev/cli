//! `fico completion`, through the `fico` binary: the scripts of `generate`,
//! and the startup files of `install` and `uninstall`, in a temporary home
//! directory, with a temporary Documents folder for the PowerShell profiles
//! of Windows. Where bash, zsh, fish or PowerShell is installed, it also
//! starts the shell to check that the completions load.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use support::{Fico, temp_dir};

/// The comment above each line that `fico completion install` adds.
const MARKER: &str = "# Added by fico completion install.";

/// Every shell of `fico completion generate`.
const SHELLS: [&str; 5] = ["bash", "zsh", "fish", "powershell", "elvish"];

/// A user's home directory, with fish's and PowerShell's config in it.
struct User {
    home: PathBuf,
}

impl User {
    fn new() -> User {
        User {
            home: temp_dir("completion"),
        }
    }

    /// `fico` with `args`, for this user, with `SHELL` unset.
    fn fico(&self, args: &[&str]) -> Fico {
        Fico::new(args)
            .env("HOME", self.home.to_str().unwrap())
            .env("USERPROFILE", self.home.to_str().unwrap())
            .env("XDG_CONFIG_HOME", self.config().to_str().unwrap())
            .env("FICO_DOCUMENTS_DIR", self.documents().to_str().unwrap())
            .env_remove("ZDOTDIR")
            .env_remove("SHELL")
    }

    /// `fico completion install` for `shell`.
    fn install(&self, shell: &str) -> support::Run {
        let run = self.fico(&["completion", "install", shell]).run();
        assert_eq!(run.code(), Some(0), "{}", run.stderr());
        run
    }

    /// The config directory.
    fn config(&self) -> PathBuf {
        self.home.join(".config")
    }

    /// The Documents folder of Windows.
    fn documents(&self) -> PathBuf {
        self.home.join("Documents")
    }

    /// The file `name` in the home directory.
    fn file(&self, name: &str) -> PathBuf {
        self.home.join(name)
    }

    /// fish's file.
    fn fish(&self) -> PathBuf {
        self.config()
            .join("fish")
            .join("completions")
            .join("fico.fish")
    }

    /// The profile of PowerShell 7 for all hosts.
    fn powershell(&self) -> PathBuf {
        match cfg!(windows) {
            true => self.documents().join("PowerShell").join("profile.ps1"),
            false => self.config().join("powershell").join("profile.ps1"),
        }
    }

    /// The text of the file `path`.
    fn read(&self, path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }
}

impl Drop for User {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// The strings of the JSON array `value`.
fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("an array")
        .iter()
        .map(|item| item.as_str().expect("a string").to_owned())
        .collect()
}

/// The paths of the JSON array `value`.
fn paths(value: &Value) -> Vec<PathBuf> {
    strings(value).into_iter().map(PathBuf::from).collect()
}

/// Whether `program` runs.
fn has(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

/// `PATH` with the directory of the `fico` binary first.
fn path_with_fico() -> String {
    let dir = Path::new(env!("CARGO_BIN_EXE_fico")).parent().unwrap();
    let mut dirs = vec![dir.to_path_buf()];
    dirs.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    std::env::join_paths(dirs).unwrap().into_string().unwrap()
}

#[test]
fn generate_prints_the_script_of_each_shell() {
    for shell in SHELLS {
        let run = Fico::new(&["completion", "generate", shell]).run();
        assert_eq!(run.code(), Some(0), "{shell}: {}", run.stderr());
        assert_eq!(run.stderr(), "", "{shell}");
        let script = run.stdout();
        for word in ["fico", "decision", "configuration", "uninstall"] {
            assert!(script.contains(word), "{shell}: no `{word}`");
        }
    }
}

#[test]
fn generate_refuses_another_shell() {
    let run = Fico::new(&["completion", "generate", "tcsh"]).run();
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
    assert!(run.stderr().contains("tcsh"), "{}", run.stderr());
}

#[test]
fn the_scripts_parse() {
    let dir = temp_dir("scripts");
    for (shell, check) in [
        ("bash", &["-n"][..]),
        ("zsh", &["-n"][..]),
        ("fish", &["--no-execute"][..]),
    ] {
        if !has(shell) {
            continue;
        }
        let run = Fico::new(&["completion", "generate", shell]).run();
        let script = dir.join(shell);
        std::fs::write(&script, run.stdout()).unwrap();
        let output = Command::new(shell)
            .args(check)
            .arg(&script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn install_sets_up_the_shell_in_shell() {
    let user = User::new();
    let run = user
        .fico(&["completion", "install"])
        .env("SHELL", "/usr/local/bin/zsh")
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let zshrc = user.file(".zshrc");
    assert_eq!(
        run.json(),
        json!({"shell": "zsh", "modified": [zshrc.to_str().unwrap()]})
    );
    let text = user.read(&zshrc);
    assert!(text.starts_with(&format!("{MARKER} Remove these two lines to undo.\n")));
    assert!(text.contains("fico completion generate zsh"), "{text}");
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(
        run.stderr()
            .contains("✅ Set up the completions for zsh in `~/.zshrc`."),
        "{}",
        run.stderr()
    );
}

#[test]
fn install_twice_changes_nothing() {
    let user = User::new();
    std::fs::write(user.file(".bashrc"), "export EDITOR=vim").unwrap();
    user.install("bash");
    let first = user.read(&user.file(".bashrc"));
    assert!(
        first.starts_with("export EDITOR=vim\n# Added by"),
        "{first}"
    );
    let run = user.install("bash");
    assert_eq!(run.json(), json!({"shell": "bash", "modified": []}));
    assert_eq!(user.read(&user.file(".bashrc")), first);
    assert!(
        run.stderr().contains("already set up in `~/.bashrc`"),
        "{}",
        run.stderr()
    );
}

#[test]
fn install_writes_bash_profile_only_when_it_exists() {
    let user = User::new();
    user.install("bash");
    assert!(!user.file(".bash_profile").exists());
    let other = User::new();
    std::fs::write(other.file(".bash_profile"), "").unwrap();
    let run = other.install("bash");
    let modified = paths(&run.json()["modified"]);
    assert_eq!(
        modified,
        [other.file(".bashrc"), other.file(".bash_profile")]
    );
}

#[test]
fn install_writes_zsh_in_zdotdir() {
    let user = User::new();
    let zdotdir = user.home.join("zsh");
    std::fs::create_dir_all(&zdotdir).unwrap();
    let run = user
        .fico(&["completion", "install", "zsh"])
        .env("ZDOTDIR", zdotdir.to_str().unwrap())
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert!(zdotdir.join(".zshrc").is_file());
    assert!(!user.file(".zshrc").exists());
}

#[test]
fn install_needs_a_shell_it_sets_up() {
    let user = User::new();
    for (shell, text) in [
        ("/bin/tcsh", "Could not tell your shell from `SHELL`"),
        ("/usr/bin/elvish", "Your shell, Elvish, is not one"),
    ] {
        let run = user
            .fico(&["completion", "install"])
            .env("SHELL", shell)
            .run();
        assert_eq!(run.code(), Some(2), "{shell}: {}", run.stderr());
        assert!(run.stderr().contains(text), "{shell}: {}", run.stderr());
    }
    let run = user.fico(&["completion", "install", "elvish"]).run();
    assert_eq!(run.code(), Some(2), "{}", run.stderr());
}

#[test]
fn install_writes_fish_a_file_of_its_own() {
    let user = User::new();
    user.install("fish");
    let text = user.read(&user.fish());
    assert!(
        text.starts_with(&format!("{MARKER} Delete this file to undo.\n")),
        "{text}"
    );
    assert!(
        text.contains("fico completion generate fish | source"),
        "{text}"
    );
}

#[test]
fn install_keeps_a_fish_file_that_it_did_not_write() {
    let user = User::new();
    std::fs::create_dir_all(user.fish().parent().unwrap()).unwrap();
    std::fs::write(user.fish(), "complete -c fico -f\n").unwrap();
    let run = user.fico(&["completion", "install", "fish"]).run();
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr()
            .contains("`fico completion install` did not write it"),
        "{}",
        run.stderr()
    );
    assert_eq!(user.read(&user.fish()), "complete -c fico -f\n");
}

#[cfg(unix)]
#[test]
fn install_writes_powershell_the_profile_for_all_hosts() {
    let user = User::new();
    let run = user.install("powershell");
    assert_eq!(
        run.json(),
        json!({"shell": "powershell", "modified": [user.powershell().to_str().unwrap()]})
    );
    let text = user.read(&user.powershell());
    assert!(text.contains("Invoke-Expression"), "{text}");
}

#[cfg(windows)]
#[test]
fn install_writes_powershell_the_profiles_of_windows_powershell() {
    let user = User::new();
    let run = user.install("powershell");
    let modified = paths(&run.json()["modified"]);
    let profile = user
        .documents()
        .join("WindowsPowerShell")
        .join("profile.ps1");
    assert!(
        modified.contains(&profile),
        "{modified:?}\n{}",
        run.stderr()
    );
    assert!(user.read(&profile).contains("Invoke-Expression"));
}

#[cfg(unix)]
#[test]
fn install_keeps_a_symlinked_startup_file_a_symlink() {
    let user = User::new();
    let dotfiles = user.home.join("dotfiles");
    std::fs::create_dir_all(&dotfiles).unwrap();
    std::fs::write(dotfiles.join("zshrc"), "export EDITOR=vim\n").unwrap();
    std::os::unix::fs::symlink(dotfiles.join("zshrc"), user.file(".zshrc")).unwrap();
    user.install("zsh");
    let uninstall = user.fico(&["completion", "uninstall"]).run();
    assert_eq!(uninstall.code(), Some(0), "{}", uninstall.stderr());
    let meta = std::fs::symlink_metadata(user.file(".zshrc")).unwrap();
    assert!(meta.file_type().is_symlink());
    assert_eq!(user.read(&dotfiles.join("zshrc")), "export EDITOR=vim\n");
}

#[test]
fn uninstall_removes_only_its_own_lines() {
    let user = User::new();
    let mine = "export EDITOR=vim\neval \"$(fico completion generate zsh)\"\n";
    std::fs::write(user.file(".zshrc"), mine).unwrap();
    std::fs::write(user.file(".bashrc"), "alias ll='ls -l'\n").unwrap();
    for shell in ["zsh", "bash", "fish", "powershell"] {
        user.install(shell);
    }
    let run = user.fico(&["completion", "uninstall"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(user.read(&user.file(".zshrc")), mine);
    assert_eq!(user.read(&user.file(".bashrc")), "alias ll='ls -l'\n");
    assert!(!user.fish().exists());
    let result = run.json();
    assert_eq!(paths(&result["deleted"]), [user.fish()]);
    let modified = paths(&result["modified"]);
    for file in [user.file(".zshrc"), user.file(".bashrc")] {
        assert!(modified.contains(&file), "{modified:?}");
    }
    // The profile is empty, and stays. On Windows, PowerShell 7's is there
    // only where it is installed.
    if user.powershell().exists() {
        assert_eq!(user.read(&user.powershell()), "");
    }
    // The user's own line stays, and is named.
    assert!(
        run.stderr().contains("`~/.zshrc:2` runs `fico completion`"),
        "{}",
        run.stderr()
    );
}

#[test]
fn uninstall_keeps_a_fish_file_with_other_lines() {
    let user = User::new();
    user.install("fish");
    let mut text = user.read(&user.fish());
    text.push_str("complete -c fico -l extra\n");
    std::fs::write(user.fish(), &text).unwrap();
    let run = user.fico(&["completion", "uninstall"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(user.read(&user.fish()), "complete -c fico -l extra\n");
    assert_eq!(paths(&run.json()["modified"]), [user.fish()]);
}

#[test]
fn uninstall_with_nothing_set_up_changes_nothing() {
    let user = User::new();
    let run = user.fico(&["completion", "uninstall"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({"deleted": [], "modified": []}));
    assert!(
        run.stderr().contains("No startup file has completions"),
        "{}",
        run.stderr()
    );
}

#[cfg(unix)]
#[test]
fn uninstall_stops_at_a_startup_file_it_cannot_write() {
    use std::os::unix::fs::PermissionsExt;

    let user = User::new();
    user.install("zsh");
    let zshrc = user.file(".zshrc");
    std::fs::set_permissions(&zshrc, std::fs::Permissions::from_mode(0o444)).unwrap();
    // A root user writes it anyway.
    if std::fs::OpenOptions::new()
        .append(true)
        .open(&zshrc)
        .is_ok()
    {
        return;
    }
    let run = user.fico(&["completion", "uninstall"]).run();
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr().contains("Could not write `~/.zshrc`"),
        "{}",
        run.stderr()
    );
}

/// Runs `script` in an interactive bash of `user`, with `fico` in `PATH`,
/// and returns its stdout.
#[cfg(unix)]
fn bash(user: &User, script: &str) -> String {
    let output = Command::new("bash")
        .args(["-i", "-c", script])
        .env("HOME", &user.home)
        .env("PATH", path_with_fico())
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[cfg(unix)]
#[test]
fn bash_completes_from_the_first_tab() {
    if !has("bash") {
        return;
    }
    let user = User::new();
    user.install("bash");
    // As bash completes at a Tab: the line's words, the one at the cursor,
    // then the function that `complete` registered for `fico`. The first
    // loads the script, and the second runs the script's own function.
    let script = r#"complete -p fico || exit 1
        COMP_WORDS=(fico completion ins); COMP_CWORD=2; COMP_LINE="fico completion ins"; COMP_POINT=19
        _fico fico ins completion; echo "first: ${COMPREPLY[*]}"
        COMP_WORDS=(fico completion gen); COMP_LINE="fico completion gen"
        _fico fico gen completion; echo "second: ${COMPREPLY[*]}""#;
    let stdout = bash(&user, script);
    assert!(stdout.contains("-F _fico"), "{stdout}");
    assert!(stdout.contains("first: install"), "{stdout}");
    assert!(stdout.contains("second: generate"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn bash_completes_nothing_once_fico_is_gone() {
    if !has("bash") {
        return;
    }
    let user = User::new();
    user.install("bash");
    // The stand-in, without `fico` to load the script from, ends rather
    // than call itself again.
    let script = r#"PATH=/nonexistent; hash -r
        COMP_WORDS=(fico ""); COMP_CWORD=1; COMP_LINE="fico "; COMP_POINT=5
        _fico fico "" fico; echo "done: [${COMPREPLY[*]}]""#;
    let stdout = bash(&user, script);
    assert!(stdout.contains("done: []"), "{stdout}");
}

/// Drives an interactive zsh in a pseudo-terminal: once its prompt,
/// `READY>`, shows, types a command, a Tab, then Ctrl-X w, which `.zshrc`
/// binds to write the line to `FICO_TEST_LINE`, and prints that line.
/// Typing before the prompt would reach the terminal, not zsh.
#[cfg(unix)]
const ZSH_DRIVER: &str = r#"zmodload zsh/zpty
zpty -b shell 'zsh -i'
shown=""
for i in {1..100}; do
  while zpty -r -t shell chunk; do shown+=$chunk; done
  [[ $shown == *READY\>* ]] && break
  sleep 0.1
done
zpty -w -n shell $'fico completion ins\t\x18w'
for i in {1..100}; do
  [[ -s $FICO_TEST_LINE ]] && break
  sleep 0.1
done
zpty -d shell
cat $FICO_TEST_LINE 2>/dev/null || print -r -- "$shown"
"#;

#[cfg(unix)]
#[test]
fn zsh_completes_with_compinit_before_or_after() {
    if !has("zsh") {
        return;
    }
    // Emacs keys, whatever `EDITOR` says, the prompt that the driver waits
    // for, and Ctrl-X w writes the line.
    let keys = "bindkey -e\nPS1='READY> '\n__fico_test_line() { print -r -- \"$BUFFER\" > \
                $FICO_TEST_LINE; }\nzle -N __fico_test_line\nbindkey '^Xw' __fico_test_line\n";
    let compinit = "autoload -Uz compinit && compinit -u\n";
    // `compinit` before the setup, or after it, as a plugin manager that
    // defers it runs it.
    for compinit_first in [true, false] {
        let user = User::new();
        // Debian's /etc/zsh/zshrc runs `compinit` itself, unless told not
        // to.
        std::fs::write(user.file(".zshenv"), "skip_global_compinit=1\n").unwrap();
        let before = match compinit_first {
            true => format!("{keys}{compinit}"),
            false => keys.to_owned(),
        };
        std::fs::write(user.file(".zshrc"), before).unwrap();
        user.install("zsh");
        if !compinit_first {
            let mut zshrc = user.read(&user.file(".zshrc"));
            zshrc.push_str(compinit);
            std::fs::write(user.file(".zshrc"), zshrc).unwrap();
        }
        let driver = user.file("driver.zsh");
        std::fs::write(&driver, ZSH_DRIVER).unwrap();
        let output = Command::new("zsh")
            .arg("-f")
            .arg(&driver)
            .env("HOME", &user.home)
            .env("ZDOTDIR", &user.home)
            .env("PATH", path_with_fico())
            .env("FICO_TEST_LINE", user.file("line"))
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            stdout.trim_end(),
            "fico completion install",
            "compinit first: {compinit_first}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(unix)]
#[test]
fn fish_loads_the_completions() {
    if !has("fish") {
        return;
    }
    let user = User::new();
    user.install("fish");
    let output = Command::new("fish")
        .args(["-c", "complete -C 'fico compl'"])
        .env("HOME", &user.home)
        .env("XDG_CONFIG_HOME", user.config())
        .env("PATH", path_with_fico())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("completion"),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// What `TabExpansion2` completes in PowerShell 7 for each of `lines`, in
/// order, after the profile of `user`, one completion per line.
fn powershell(user: &User, lines: &[&str]) -> String {
    let mut script = format!(". '{}'", user.powershell().display());
    for line in lines {
        script.push_str(&format!(
            "; (TabExpansion2 -inputScript '{line}' -cursorColumn {}).CompletionMatches \
             | ForEach-Object CompletionText",
            line.len()
        ));
    }
    let output = Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env("HOME", &user.home)
        .env("XDG_CONFIG_HOME", user.config())
        .env("PATH", path_with_fico())
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn powershell_completes_from_the_first_tab() {
    if !has("pwsh") {
        return;
    }
    let user = User::new();
    user.install("powershell");
    // The first loads the script, and the second runs the script's own
    // completer.
    let printed = powershell(&user, &["fico compl", "fico completion ins"]);
    let lines: Vec<&str> = printed.lines().collect();
    assert!(lines.contains(&"completion"), "{printed}");
    assert!(lines.contains(&"install"), "{printed}");
    // With the cursor after a space, past the end of the command's text.
    let printed = powershell(&user, &["fico "]);
    assert!(
        printed.lines().any(|line| line == "completion"),
        "{printed}"
    );
}
