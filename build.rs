//! Passes the git commit and the target to `fico version`, as the
//! `FICO_COMMIT` and `FICO_TARGET` environment variables of the build.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    // Only the crate's own repository: a source tree unpacked inside another
    // one has no commit. `--show-prefix` prints nothing at the top level.
    let nested = git(&["rev-parse", "--show-prefix"]).is_some();
    let commit = if nested {
        None
    } else {
        git(&["rev-parse", "--short=7", "HEAD"])
    };
    let target = env::var("TARGET").unwrap_or_default();
    println!(
        "cargo:rustc-env=FICO_COMMIT={}",
        commit.as_deref().unwrap_or("unknown")
    );
    println!("cargo:rustc-env=FICO_TARGET={target}");

    // Rerun on a new commit: it moves HEAD, or the ref HEAD points to, which
    // is a loose file or a line of `packed-refs`. Ask git for the paths,
    // since a worktree's `.git` is a file. Only watch paths that exist: cargo
    // reruns the script on every build for a missing one.
    println!("cargo:rerun-if-changed=build.rs");
    if nested {
        return;
    }
    let mut paths = vec![
        git(&["rev-parse", "--git-path", "HEAD"]),
        git(&["rev-parse", "--git-path", "packed-refs"]),
    ];
    if let Some(head_ref) = git(&["symbolic-ref", "-q", "HEAD"]) {
        // A ref only in `packed-refs`, or not created yet, has no file: the
        // next commit writes one, so watch the closest directory that exists.
        paths.push(git(&["rev-parse", "--git-path", &head_ref]).map(|loose| {
            let mut path = PathBuf::from(loose);
            while !path.exists() && path.pop() {}
            path.display().to_string()
        }));
    }
    for path in paths.into_iter().flatten() {
        if PathBuf::from(&path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}

/// Runs git in the crate's directory and returns its trimmed stdout, or
/// `None` when git is missing, fails, or prints nothing.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(env::var_os("CARGO_MANIFEST_DIR")?)
        .output()
        .ok()?;
    let stdout = String::from_utf8(output.stdout).ok()?;
    let stdout = stdout.trim();
    (output.status.success() && !stdout.is_empty()).then(|| stdout.to_owned())
}
