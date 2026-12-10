//! `fico uninstall`, through a copy of the `fico` binary installed in a
//! temporary FICO home as the install script installs it, with a temporary
//! home directory for the shell startup files, and a temporary Documents
//! folder for the PowerShell profiles. On Windows, it runs with
//! `--no-modify-path`, so that it leaves the user Path of the machine as it
//! is.

mod support;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::{Fico, install, temp_dir};

/// The comment above the PATH lines of the install script.
#[cfg(unix)]
const MARKER: &str = "# Added by the FICO CLI installer.";

/// A test's directories: the user's home directory, and in it the FICO
/// home, with `fico` installed by the install script, the SDK's `uv`, and a
/// profile.
struct Machine {
    user: PathBuf,
    home: PathBuf,
    exe: PathBuf,
}

impl Machine {
    fn new() -> Machine {
        let user = temp_dir("uninstall");
        let home = user.join(".fico");
        let exe = install(&home, Some("install-script"));
        let uv = home.join("bin").join("uv-0.13.5");
        std::fs::create_dir_all(&uv).unwrap();
        std::fs::write(uv.join("uv"), "").unwrap();
        std::fs::write(home.join("config.yaml"), "default: hare\n").unwrap();
        // What the SDK keeps besides the profiles: the session tokens and
        // the local runs.
        std::fs::create_dir_all(home.join("auth").join("default")).unwrap();
        std::fs::write(home.join("auth").join("default").join("tokens.json"), "{}").unwrap();
        std::fs::create_dir_all(home.join("decision").join("cache")).unwrap();
        std::fs::write(home.join("decision").join("cache").join("run"), "x").unwrap();
        Machine { user, home, exe }
    }

    /// `fico uninstall` with `args`, on this machine.
    fn uninstall(&self, args: &[&str]) -> Fico {
        let mut argv = vec!["uninstall"];
        argv.extend(args);
        if cfg!(windows) {
            argv.push("--no-modify-path");
        }
        self.fico(&argv)
    }

    /// The installed `fico` with `args`, on this machine.
    fn fico(&self, args: &[&str]) -> Fico {
        Fico::binary(&self.exe, args)
            .env("FICO_HOME", self.home.to_str().unwrap())
            .env("HOME", self.user.to_str().unwrap())
            .env("USERPROFILE", self.user.to_str().unwrap())
            .env(
                "XDG_CONFIG_HOME",
                self.user.join(".config").to_str().unwrap(),
            )
            .env(
                "FICO_DOCUMENTS_DIR",
                self.user.join("Documents").to_str().unwrap(),
            )
            .env_remove("ZDOTDIR")
    }

    /// Waits until the binary is gone: on Windows, PowerShell deletes it
    /// once `fico` exits.
    fn wait_for_the_binary(&self) {
        let start = Instant::now();
        while self.exe.exists() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "the binary stays"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.user);
    }
}

/// The strings of the JSON array `value`.
fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("an array")
        .iter()
        .map(|item| item.as_str().expect("a string"))
        .collect()
}

/// Whether `paths` has a path that ends with `end`.
fn has(paths: &[&str], end: &str) -> bool {
    let end = end.replace('/', std::path::MAIN_SEPARATOR_STR);
    paths.iter().any(|path| path.ends_with(&end))
}

#[test]
fn deletes_the_binary_and_keeps_the_profiles() {
    let machine = Machine::new();
    let run = machine.uninstall(&["--yes"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    machine.wait_for_the_binary();
    assert!(!machine.home.join("bin").exists());
    assert!(!machine.home.join("install.json").exists());
    assert!(machine.home.join("config.yaml").exists());

    let result = run.json();
    let deleted = strings(&result["deleted"]);
    for end in [".fico/bin/uv-0.13.5", ".fico/install.json", ".fico/bin"] {
        assert!(has(&deleted, end), "{end}: {deleted:?}");
    }
    let exe = machine.exe.file_name().unwrap().to_str().unwrap();
    assert!(has(&deleted, &format!(".fico/bin/{exe}")), "{deleted:?}");
    assert_eq!(result["modified"], json!([]));
    assert!(
        run.stderr().contains("💡 Your profiles and cache stay in"),
        "{}",
        run.stderr()
    );
}

#[test]
fn all_deletes_the_fico_home() {
    let machine = Machine::new();
    let run = machine.uninstall(&["--all", "--yes"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    machine.wait_for_the_binary();
    let start = Instant::now();
    while machine.home.exists() {
        assert!(start.elapsed() < Duration::from_secs(30), "the home stays");
        std::thread::sleep(Duration::from_millis(100));
    }
    let deleted = run.json()["deleted"].clone();
    assert!(has(&strings(&deleted), ".fico"), "{deleted}");
    assert!(
        run.stderr().contains("with your profiles"),
        "{}",
        run.stderr()
    );
}

#[test]
fn all_keeps_the_files_that_fico_did_not_create() {
    // A shared directory as the FICO home, as `FICO_HOME=~/.local` is.
    let machine = Machine::new();
    let other = machine.home.join("share").join("other-tool");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("data"), "x").unwrap();
    std::fs::write(machine.home.join("bin").join("other-tool"), "").unwrap();
    std::fs::create_dir_all(machine.home.join("cache").join("deps")).unwrap();
    let run = machine.uninstall(&["--all", "--yes"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    machine.wait_for_the_binary();
    assert!(other.join("data").exists());
    assert!(machine.home.join("bin").join("other-tool").exists());
    assert!(!machine.home.join("config.yaml").exists());
    assert!(!machine.home.join("cache").exists());
    assert!(!machine.home.join("auth").exists());
    assert!(!machine.home.join("decision").exists());
    assert!(!machine.home.join("install.json").exists());
    let deleted = run.json()["deleted"].clone();
    assert!(!has(&strings(&deleted), ".fico"), "{deleted}");
    assert!(
        run.stderr()
            .contains("with the files that fico did not create"),
        "{}",
        run.stderr()
    );
}

#[test]
fn uninstalls_a_just_install_build() {
    // `just install`: the FICO home, without `install.json`.
    let machine = Machine::new();
    std::fs::remove_file(machine.home.join("install.json")).unwrap();
    let run = machine.uninstall(&["--yes"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    machine.wait_for_the_binary();
    assert!(!machine.home.join("bin").exists());
    assert!(machine.home.join("config.yaml").exists());
}

#[test]
fn all_refuses_a_fico_home_that_holds_the_home_directory() {
    let machine = Machine::new();
    let run = machine
        .uninstall(&["--all", "--yes"])
        .env("HOME", machine.home.join("hare").to_str().unwrap())
        .env("USERPROFILE", machine.home.join("hare").to_str().unwrap())
        .run();
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(
        run.stderr().contains("holds your home directory"),
        "{}",
        run.stderr()
    );
    assert!(machine.exe.exists());
    assert!(machine.home.join("install.json").exists());
}

#[test]
fn needs_yes_without_a_terminal() {
    let machine = Machine::new();
    let run = machine.uninstall(&[]).run();
    assert_eq!(run.code(), Some(1), "{}", run.stderr());
    assert!(run.stderr().contains("`--yes`"), "{}", run.stderr());
    assert!(machine.exe.exists());
    assert!(machine.home.join("install.json").exists());
}

#[cfg(unix)]
#[test]
fn keeps_everything_when_declined() {
    let machine = Machine::new();
    let run = machine
        .uninstall(&[])
        .run_in_terminal(&[("Uninstall fico from", "\r")]);
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), json!({"ok": false}));
    assert!(machine.exe.exists());
    assert!(machine.home.join("install.json").exists());
}

#[cfg(unix)]
#[test]
fn removes_the_path_lines_of_the_install_script() {
    let machine = Machine::new();
    let user = &machine.user;
    // The default directory, as the install script writes it, and another
    // install's, which stays.
    let zshrc = format!(
        "alias ll='ls -l'\n{MARKER} Remove these two lines to undo.\nexport \
         PATH=\"$HOME/.fico/bin:$PATH\"\n{MARKER} Remove these two lines to undo.\nexport \
         PATH=\"/opt/fico/bin:$PATH\"\n"
    );
    std::fs::write(user.join(".zshrc"), &zshrc).unwrap();
    let bashrc = format!(
        "{MARKER} Remove these two lines to undo.\nexport PATH=\"{}:$PATH\"\nexport EDITOR=vim",
        machine.home.join("bin").display()
    );
    std::fs::write(user.join(".bashrc"), bashrc).unwrap();
    let fish = user.join(".config").join("fish").join("conf.d");
    std::fs::create_dir_all(&fish).unwrap();
    let fish = fish.join("fico.fish");
    let fish_text =
        format!("{MARKER} Delete this file to undo.\nfish_add_path -g \"$HOME/.fico/bin\"\n");
    std::fs::write(&fish, fish_text).unwrap();

    let run = machine.uninstall(&["--yes"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        std::fs::read_to_string(user.join(".zshrc")).unwrap(),
        format!(
            "alias ll='ls -l'\n{MARKER} Remove these two lines to undo.\nexport \
             PATH=\"/opt/fico/bin:$PATH\"\n"
        )
    );
    assert_eq!(
        std::fs::read_to_string(user.join(".bashrc")).unwrap(),
        "export EDITOR=vim"
    );
    assert!(!fish.exists());

    let result = run.json();
    let modified = strings(&result["modified"]);
    assert!(
        has(&modified, ".zshrc") && has(&modified, ".bashrc"),
        "{modified:?}"
    );
    assert!(has(&strings(&result["deleted"]), "fish/conf.d/fico.fish"));
    for file in ["~/.zshrc", "~/.bashrc", "~/.config/fish/conf.d/fico.fish"] {
        assert!(
            run.stderr().contains(&format!("from PATH in `{file}`.")),
            "{file}: {}",
            run.stderr()
        );
    }
}

#[cfg(unix)]
#[test]
fn no_modify_path_leaves_the_startup_files_as_they_are() {
    let machine = Machine::new();
    let zshrc = format!(
        "{MARKER} Remove these two lines to undo.\nexport PATH=\"$HOME/.fico/bin:$PATH\"\n"
    );
    std::fs::write(machine.user.join(".zshrc"), &zshrc).unwrap();
    let run = machine.uninstall(&["--yes", "--no-modify-path"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        std::fs::read_to_string(machine.user.join(".zshrc")).unwrap(),
        zshrc
    );
}

#[test]
fn says_how_to_uninstall_what_the_install_script_did_not_install() {
    let run = Fico::new(&["uninstall", "--yes"]).run();
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr()
            .contains("was not installed by the install script"),
        "{}",
        run.stderr()
    );

    // A cargo install.
    let cargo = temp_dir("uninstall-cargo");
    let exe = install(&cargo, None);
    std::fs::write(cargo.join(".crates2.json"), "{}").unwrap();
    let run = Fico::binary(&exe, &["uninstall", "--yes"]).run();
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr().contains("`cargo uninstall fico-cli`"),
        "{}",
        run.stderr()
    );
    assert!(exe.exists());
    let _ = std::fs::remove_dir_all(cargo);

    // A Homebrew keg.
    let brew = temp_dir("uninstall-brew");
    let exe = install(&brew.join("Cellar").join("fico").join("0.0.1"), None);
    let run = Fico::binary(&exe, &["uninstall", "--yes"]).run();
    assert_eq!(run.code(), Some(1));
    assert!(
        run.stderr().contains("`brew uninstall fico`"),
        "{}",
        run.stderr()
    );
    assert!(exe.exists());
    let _ = std::fs::remove_dir_all(brew);
}

/// The comment above each line that `fico completion install` adds.
const COMPLETION_MARKER: &str = "# Added by fico completion install.";

#[test]
fn takes_out_the_completions_too() {
    let machine = Machine::new();
    let bashrc = machine.user.join(".bashrc");
    std::fs::write(&bashrc, "alias ll='ls -l'\n").unwrap();
    let install = machine.fico(&["completion", "install", "bash"]).run();
    assert_eq!(install.code(), Some(0), "{}", install.stderr());
    assert!(
        std::fs::read_to_string(&bashrc)
            .unwrap()
            .contains(COMPLETION_MARKER)
    );

    let run = machine.uninstall(&["--yes"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    machine.wait_for_the_binary();
    assert_eq!(
        std::fs::read_to_string(&bashrc).unwrap(),
        "alias ll='ls -l'\n"
    );
    let modified = run.json()["modified"].clone();
    assert!(has(&strings(&modified), ".bashrc"), "{modified}");
    assert!(
        run.stderr()
            .contains("Removed the completions for bash from `~/.bashrc`."),
        "{}",
        run.stderr()
    );
}

#[test]
fn another_install_says_to_take_out_the_completions_first() {
    let machine = Machine::new();
    // A `fico` that the install script didn't install.
    std::fs::remove_file(machine.home.join("install.json")).unwrap();
    let other = machine.user.join("elsewhere");
    let without = machine
        .uninstall(&["--yes"])
        .env("FICO_HOME", other.to_str().unwrap())
        .run();
    assert_eq!(without.code(), Some(1), "{}", without.stderr());
    assert!(
        !without.stderr().contains("fico completion uninstall"),
        "{}",
        without.stderr()
    );

    std::fs::write(
        machine.user.join(".zshrc"),
        format!(
            "{COMPLETION_MARKER} Remove these two lines to undo.\n{}\n",
            zsh_line(&machine)
        ),
    )
    .unwrap();
    let with = machine
        .uninstall(&["--yes"])
        .env("FICO_HOME", other.to_str().unwrap())
        .run();
    assert_eq!(with.code(), Some(1), "{}", with.stderr());
    assert!(
        with.stderr()
            .contains("First, run `fico completion uninstall`"),
        "{}",
        with.stderr()
    );
    assert!(machine.exe.exists());
}

/// The line that `fico completion install zsh` writes, from a temporary
/// home directory where it writes it.
fn zsh_line(machine: &Machine) -> String {
    let user = temp_dir("zsh-line");
    let run = machine
        .fico(&["completion", "install", "zsh"])
        .env("HOME", user.to_str().unwrap())
        .env("USERPROFILE", user.to_str().unwrap())
        .run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    let text = std::fs::read_to_string(user.join(".zshrc")).unwrap();
    let _ = std::fs::remove_dir_all(&user);
    text.lines().nth(1).unwrap().to_owned()
}
