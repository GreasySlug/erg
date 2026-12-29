//! Every option `erg --help` advertises has to be one `erg` accepts.
//!
//! The two lists have drifted before. `--dump-as-pyc` and `--compile` were
//! removed from the parser in "chore: remove obsolete options" (f489df26) but
//! left in the help text and in the suggestion list, so `erg --dump-as-pyc`
//! answered `invalid option: --dump-as-pyc (did you mean `--dump-as-pyc`?)` --
//! the suggester offering back the word the parser had just refused.

use std::process::{Command, Stdio};

use erg_common::help_messages::OPTIONS;

/// `erg` falls back to a REPL when no file is given, so stdin is closed: the
/// REPL reads EOF and exits rather than hanging the test.
fn rejects(option: &str) -> bool {
    let out = Command::new(env!("CARGO_BIN_EXE_erg"))
        .arg(option)
        .stdin(Stdio::null())
        .output()
        .expect("failed to run erg");
    let stderr = String::from_utf8_lossy(&out.stderr);
    stderr.contains("invalid option")
}

#[test]
fn every_advertised_option_is_accepted() {
    let refused: Vec<&str> = OPTIONS.iter().copied().filter(|o| rejects(o)).collect();
    assert!(
        refused.is_empty(),
        "advertised in `erg --help` but refused by the parser: {refused:?}"
    );
}

fn scratch_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("erg_cli_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The arguments after `--` are the script's, as they are. They used to be joined into a
/// shell command: `'a b'` was two arguments, and what followed a `;` was run.
#[test]
fn script_arguments_are_passed_as_they_are() {
    let dir = scratch_dir("args");
    let file = dir.join("argv.er");
    std::fs::write(
        &file,
        "sys = pyimport \"sys\"\nfor! sys.argv, a =>\n    print! a\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_erg"))
        .arg(&file)
        .args(["--", "a b", "$HOME", "x;echo INJECTED", "*", "it's"])
        .stdin(Stdio::null())
        .output()
        .expect("failed to run erg");
    let stdout = String::from_utf8_lossy(&out.stdout);
    // the first is the name of the program
    let args = stdout.lines().skip(1).collect::<Vec<_>>();
    assert_eq!(
        args,
        ["a b", "$HOME", "x;echo INJECTED", "*", "it's"],
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Editors on Windows begin a file with a byte order mark
#[test]
fn byte_order_mark_is_not_a_part_of_the_program() {
    let dir = scratch_dir("bom");
    let file = dir.join("bom.er");
    std::fs::write(&file, "\u{feff}print! 1\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_erg"))
        .arg(&file)
        .stdin(Stdio::null())
        .output()
        .expect("failed to run erg");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    let _ = std::fs::remove_dir_all(dir);
}

/// A user error, not a panic
#[test]
fn malformed_magic_number_is_reported() {
    for args in [&["--hex-py-magic-num"][..], &["--hex-py-magic-num", "zz"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_erg"))
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("failed to run erg");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{stderr}");
        assert!(!stderr.contains("panicked"), "{stderr}");
    }
}

/// An option without its value is an error of the command line (2), not a panic (101).
#[test]
fn missing_option_value_is_reported() {
    for opt in ["-c", "-m", "--mode", "-o", "--exclude", "--py-command"] {
        let out = Command::new(env!("CARGO_BIN_EXE_erg"))
            .arg(opt)
            .stdin(Stdio::null())
            .output()
            .expect("failed to run erg");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{opt}: {stderr}");
        assert!(stderr.contains("is not passed"), "{opt}: {stderr}");
        assert!(!stderr.contains("panicked"), "{opt}: {stderr}");
    }
}
