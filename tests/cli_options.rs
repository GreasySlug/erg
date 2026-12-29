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

/// A traceback names the line of the source. The table of lines was written in the format
/// of before Python 3.10, and every frame was `line -1`.
#[test]
fn traceback_has_the_lines_of_the_source() {
    let dir = scratch_dir("lines");
    let file = dir.join("lines.er");
    // the body of `long!` is long enough for jumps that need `EXTENDED_ARG`, which is
    // inserted afterwards and moves what follows
    let mut src = String::from(
        "\
f! a =
    print! a

    assert a == 2, \"boom\"

C = Class {v = Int}
C.
    get self =
        z = self::v
        assert z == 0, \"bad\"
        z

long!(n: Nat) =
    for! 0..<n, i =>
        if! n == 3, do!:
",
    );
    for _ in 0..80 {
        src += "            print! n, n + 1, n + 2\n";
    }
    src += "            print! C.new({v = i}).get()\n\nf! 2\nlong! 3\n";
    std::fs::write(&file, &src).unwrap();
    let last = src.lines().count();
    let out = Command::new(env!("CARGO_BIN_EXE_erg"))
        .arg(&file)
        .stdin(Stdio::null())
        .output()
        .expect("failed to run erg");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("line -1"), "{stderr}");
    for frame in [
        format!("line {last}, in <module>"),
        format!("line {}, in long!", last - 3),
        "line 10, in get".to_string(),
    ] {
        assert!(stderr.contains(&frame), "no `{frame}` in:\n{stderr}");
    }
    assert!(stderr.contains("AssertionError: bad"), "{stderr}");
}
