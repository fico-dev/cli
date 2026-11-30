//! `fico cache`, through the `fico` binary, with a temporary `FICO_HOME`
//! that has no `config.yaml`, no terminal, and cache entries written here
//! in the SDK's layout.

mod support;

use std::path::{Path, PathBuf};

use serde_json::json;
use support::{Fico, temp_dir};

/// One MiB, the size of the tarballs of [`two_entries`].
const MIB: usize = 1024 * 1024;

/// Writes the cache entry `key` in the FICO home `home`: an
/// `installed.tar.gz` of `size` bytes and its `cache_info.json`.
fn write_entry(home: &Path, key: &str, name: &str, last_used_at: &str, size: usize) {
    let dir = home.join("cache").join("deps").join(key);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("installed.tar.gz"), vec![0; size]).unwrap();
    let info = json!({
        "created_at": "2026-11-01T10:00:00.000000+00:00",
        "last_used_at": last_used_at,
        "name": name,
        "version": "2.1.0",
        "python_version": "3.11",
        "platform": "aarch64-manylinux_2_34",
    });
    std::fs::write(dir.join("cache_info.json"), info.to_string()).unwrap();
}

/// A FICO home with two entries of 1 MiB each: `numpy`, used last, and
/// `pandas`.
fn two_entries() -> PathBuf {
    let home = temp_dir("cache");
    write_entry(
        &home,
        "key-pandas",
        "pandas",
        "2026-11-01T10:00:00.000000+00:00",
        MIB,
    );
    write_entry(
        &home,
        "key-numpy",
        "numpy",
        "2026-11-02T10:00:00.000000+00:00",
        MIB,
    );
    home
}

/// The size of every file in the cache of the FICO home `home`, in bytes.
fn cache_size(home: &Path) -> u64 {
    let mut size = 0;
    for entry in std::fs::read_dir(home.join("cache").join("deps")).unwrap() {
        for file in std::fs::read_dir(entry.unwrap().path()).unwrap() {
            size += file.unwrap().metadata().unwrap().len();
        }
    }
    size
}

/// `fico` with `args`, and `home` as the FICO home.
fn fico(home: &Path, args: &[&str]) -> Fico {
    Fico::new(args).env("FICO_HOME", home.to_str().unwrap())
}

#[test]
fn get_lists_the_dependencies_newest_first() {
    let home = two_entries();
    let run = fico(&home, &["cache", "get"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "⏳ Getting the cache...\n");
    let dependency = |key: &str, name: &str, last_used_at: &str| {
        json!({
            "key": key,
            "name": name,
            "version": "2.1.0",
            "python_version": "3.11",
            "platform": "aarch64-manylinux_2_34",
            "last_used_at": last_used_at,
            "size_bytes": MIB,
        })
    };
    assert_eq!(
        run.json(),
        json!({
            "path": home.join("cache").join("deps"),
            "num_dependencies": 2,
            "total_size_bytes": cache_size(&home),
            "dependencies": [
                dependency("key-numpy", "numpy", "2026-11-02T10:00:00.000000+00:00"),
                dependency("key-pandas", "pandas", "2026-11-01T10:00:00.000000+00:00"),
            ],
        })
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn get_on_an_empty_or_missing_cache_has_no_dependencies() {
    let home = temp_dir("cache");
    let empty = json!({
        "path": home.join("cache").join("deps"),
        "num_dependencies": 0,
        "total_size_bytes": 0,
        "dependencies": [],
    });
    let run = fico(&home, &["cache", "get"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), empty);
    std::fs::create_dir_all(home.join("cache").join("deps")).unwrap();
    let run = fico(&home, &["cache", "get"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.json(), empty);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn get_writes_the_output_file() {
    let home = two_entries();
    let file = home.join("cache.json");
    let path = file.to_str().unwrap();
    let run = fico(&home, &["cache", "get", "--output", path]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stdout(), "");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved["num_dependencies"], 2);
    assert_eq!(saved["dependencies"][0]["name"], "numpy");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn delete_with_yes_deletes_the_entries() {
    let home = two_entries();
    let size = cache_size(&home);
    let run = fico(&home, &["cache", "delete", "--yes"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.json(),
        json!({"deleted_dependencies": 2, "deleted_bytes": size})
    );
    assert_eq!(
        run.stderr(),
        "✅ Deleted 2 dependencies (2.00 MiB) from the cache.\n"
    );
    let deps = home.join("cache").join("deps");
    assert_eq!(std::fs::read_dir(deps).unwrap().count(), 0);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn delete_names_one_dependency_and_quiet_drops_the_message() {
    let home = temp_dir("cache");
    write_entry(
        &home,
        "key-numpy",
        "numpy",
        "2026-11-02T10:00:00.000000+00:00",
        512,
    );
    let size = cache_size(&home);
    let run = fico(&home, &["cache", "delete", "-y"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(
        run.stderr(),
        format!("✅ Deleted 1 dependency ({size} B) from the cache.\n")
    );
    write_entry(
        &home,
        "key-numpy",
        "numpy",
        "2026-11-02T10:00:00.000000+00:00",
        512,
    );
    let run = fico(&home, &["cache", "delete", "--yes", "--quiet"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "");
    assert_eq!(
        run.json(),
        json!({"deleted_dependencies": 1, "deleted_bytes": size})
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn delete_without_a_terminal_needs_yes() {
    let home = two_entries();
    let run = fico(&home, &["cache", "delete"]).run();
    assert_eq!(run.code(), Some(1));
    assert_eq!(run.stdout(), "");
    assert!(
        run.stderr().contains("Use `--yes` to confirm."),
        "{}",
        run.stderr()
    );
    let deps = home.join("cache").join("deps");
    assert_eq!(std::fs::read_dir(deps).unwrap().count(), 2);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn delete_on_an_empty_cache_deletes_nothing() {
    let home = temp_dir("cache");
    let run = fico(&home, &["cache", "delete"]).run();
    assert_eq!(run.code(), Some(0), "{}", run.stderr());
    assert_eq!(run.stderr(), "💡 The cache is already empty.\n");
    assert_eq!(
        run.json(),
        json!({"deleted_dependencies": 0, "deleted_bytes": 0})
    );
    std::fs::remove_dir_all(home).unwrap();
}
