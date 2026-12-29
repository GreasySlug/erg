//! `@since` / `@until` of the declarations in `.d.er` files.
//!
//! The target version is always given, so the Python installed does not matter:
//! nothing here is run, only checked.
use std::env::temp_dir;
use std::fs;
use std::path::PathBuf;
use std::process;

use erg_common::config::ErgConfig;
use erg_common::error::ErrorKind;
use erg_common::python_util::PythonVersion;
use erg_common::spawn::exec_new_thread;
use erg_common::style::remove_style;
use erg_compiler::artifact::Buildable;
use erg_compiler::build_package::PackageBuilder;
use erg_compiler::module::SharedCompilerResource;

const DECLS: &str = r#"
@since("3.13")
.New: ClassType
.C: ClassType
.C.
    __call__: () -> .C
    plain: (self: .C) -> Int
    @since("3.13")
    added: (self: .C) -> Int
    @until("3.12")
    changed: (self: .C) -> Int
    @since("3.13")
    changed: (self: .C) -> Str
@until("3.12")
.removed: (x: Int) -> Int
@since("3.12")
@until("3.13")
.window: Int
@since("3.13")
.renamed! = 'renamed': (x: Int) => Int
@since("3.13")
.queue = pyimport "queue"
@until("3.11")
.f: (x: Int) -> Int
@since("3.12")
.f: (x: Str) -> Str
"#;

struct Checked {
    /// messages of the version warnings
    warns: Vec<String>,
    errs: Vec<String>,
}

fn check(name: &'static str, decls: &'static str, code: &'static str, minor: u8) -> Checked {
    check_files(name, &[("decls.d.er", decls)], code, minor)
}

fn check_files(
    name: &'static str,
    files: &[(&'static str, &'static str)],
    code: &'static str,
    minor: u8,
) -> Checked {
    check_all(name, files, vec![code], minor).remove(0)
}

/// Checks each of `codes` as a program of its own. The builtins and the imported modules are
/// set up only once: in a debug build that takes far longer than the check itself.
fn check_all(
    name: &'static str,
    files: &[(&'static str, &'static str)],
    codes: Vec<&'static str>,
    minor: u8,
) -> Vec<Checked> {
    let files = files.to_vec();
    let run = move || {
        let dir: PathBuf = temp_dir().join(format!("erg_avail_{}_{name}_{minor}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (file, content) in files {
            fs::write(dir.join(file), content).unwrap();
        }
        fs::write(dir.join("decls.py"), "").unwrap();
        let config = |main: PathBuf| {
            let mut cfg = ErgConfig::with_main_path(main);
            cfg.target_version = Some(PythonVersion::new(3, Some(minor), Some(0)));
            cfg
        };
        let shared = SharedCompilerResource::new(config(dir.join("main.er")));
        let mut checked = vec![];
        for (i, code) in codes.into_iter().enumerate() {
            let main = dir.join(format!("main{i}.er"));
            fs::write(&main, code).unwrap();
            let shared = shared.inherit(main.clone());
            let mut builder = PackageBuilder::inherit(config(main), shared);
            let (warns, errs) = match builder.build(code.to_string(), "exec") {
                Ok(art) => (art.warns, vec![]),
                Err(art) => (
                    art.warns,
                    art.errors
                        .iter()
                        .map(|err| remove_style(&err.core.main_message))
                        .collect(),
                ),
            };
            let warns = warns
                .iter()
                .filter(|warn| warn.core.kind == ErrorKind::AttributeWarning)
                .map(|warn| remove_style(&warn.core.main_message))
                .collect();
            checked.push(Checked { warns, errs });
        }
        fs::remove_dir_all(&dir).unwrap();
        checked
    };
    exec_new_thread(run, name)
}

/// `code` is fine in each of `available`, and is reported once in each of `not_available`.
#[track_caller]
fn assert_available(
    name: &'static str,
    code: &'static str,
    available: &[u8],
    not_available: &[u8],
) {
    for &minor in available.iter().chain(not_available) {
        let checked = check(name, DECLS, code, minor);
        assert!(checked.errs.is_empty(), "3.{minor}: {:?}", checked.errs);
        let expected = usize::from(not_available.contains(&minor));
        assert_eq!(
            checked.warns.len(),
            expected,
            "3.{minor}: {:?}",
            checked.warns
        );
    }
}

#[test]
fn attribute() {
    let code = "d = pyimport \"./decls\"\nprint! d.New\n";
    assert_available("attribute", code, &[13, 14], &[11, 12]);
}

#[test]
fn both_bounds() {
    let code = "d = pyimport \"./decls\"\nprint! d.window\n";
    assert_available("both_bounds", code, &[12, 13], &[11, 14]);
}

#[test]
fn destructuring() {
    let code = "{New;} = pyimport \"./decls\"\nprint! New\n";
    assert_available("destructuring", code, &[13], &[12]);
}

#[test]
fn function_call() {
    let code = "d = pyimport \"./decls\"\nprint! d.removed(1)\n";
    assert_available("function_call", code, &[12], &[13]);
}

#[test]
fn alias() {
    let code = "d = pyimport \"./decls\"\nprint! d.renamed!(1)\n";
    assert_available("alias", code, &[13], &[12]);
}

#[test]
fn imported_module() {
    let code = "d = pyimport \"./decls\"\nprint! d.queue\n";
    assert_available("imported_module", code, &[13], &[12]);
}

#[test]
fn method() {
    let code = "d = pyimport \"./decls\"\nf(c: d.C): Int = c.added()\nprint! f\n";
    assert_available("method", code, &[13], &[12]);
    let code = "d = pyimport \"./decls\"\nf(c: d.C): Int = c.plain()\nprint! f\n";
    assert_available("method_plain", code, &[12, 13], &[]);
}

#[test]
fn base_class() {
    let code = "d = pyimport \"./decls\"\nD = Inherit d.New\nprint! D\n";
    let checked = check("base_class", DECLS, code, 12);
    assert_eq!(checked.warns.len(), 1, "{:?}", checked.warns);
    let checked = check("base_class", DECLS, code, 13);
    assert!(checked.warns.is_empty(), "{:?}", checked.warns);
}

#[test]
fn standard_library() {
    let code = "q = pyimport \"queue\"\nprint! q.ShutDown\nq.Queue!().shutdown!()\n";
    let checked = check("standard_library", DECLS, code, 12);
    assert_eq!(checked.warns.len(), 2, "{:?}", checked.warns);
    assert!(checked.warns[0].contains("ShutDown") && checked.warns[0].contains("3.13"));
    let checked = check("standard_library", DECLS, code, 13);
    assert!(checked.warns.is_empty(), "{:?}", checked.warns);
}

#[test]
fn signature_of_the_target() {
    let int = "d = pyimport \"./decls\"\nprint! d.f(1)\n";
    let str_ = "d = pyimport \"./decls\"\nprint! d.f(\"a\")\n";
    for (code, minor, ok) in [
        (int, 11, true),
        (int, 12, false),
        (str_, 11, false),
        (str_, 12, true),
    ] {
        let checked = check("signature", DECLS, code, minor);
        assert_eq!(
            checked.errs.is_empty(),
            ok,
            "3.{minor} {code}: {:?}",
            checked.errs
        );
        assert!(checked.warns.is_empty(), "{:?}", checked.warns);
    }
    let method = "d = pyimport \"./decls\"\nf(c: d.C): Int = c.changed()\nprint! f\n";
    assert!(check("signature_m", DECLS, method, 12).errs.is_empty());
    assert!(!check("signature_m", DECLS, method, 13).errs.is_empty());
}

#[test]
fn malformed_annotations() {
    let code = "d = pyimport \"./decls\"\nprint! d\n";
    for decls in [
        "@since(3.13)\n.x: Int\n",
        "@since(\"3\")\n.x: Int\n",
        "@since(\"3.13\", \"3.14\")\n.x: Int\n",
        "@since(\"3.13\")\n@since(\"3.14\")\n.x: Int\n",
        "@since(\"3.13\")\n@until(\"3.12\")\n.x: Int\n",
        "@foo(\"3.13\")\n.x: Int\n",
        ".C: ClassType\n@since(\"3.13\")\n.C <: Exception\n",
        // the ranges overlap
        "@until(\"3.13\")\n.x: Int\n@since(\"3.13\")\n.x: Str\n",
    ] {
        let checked = check("malformed", decls, code, 13);
        assert_eq!(checked.errs.len(), 1, "{decls}: {:?}", checked.errs);
    }
}

#[test]
fn not_in_er_files() {
    let code = "@since(\"3.13\")\nx: Int\nx = 1\nprint! x\n";
    let checked = check("not_in_er", DECLS, code, 13);
    assert_eq!(checked.errs.len(), 1, "{:?}", checked.errs);
}

/// The conditions on `sys.version_info` in a stub end up as the same warnings.
#[cfg(feature = "pydecl")]
#[test]
fn stub_with_version_guards() {
    const STUB: &str = "\
import sys
class C:
    def plain(self) -> int: ...
    if sys.version_info >= (3, 13):
        def added(self) -> int: ...
if sys.version_info >= (3, 13):
    def new(x: int) -> int: ...
    def changed(x: int) -> int: ...
    class D:
        def f(self) -> int: ...
else:
    def changed(x: str) -> str: ...
    class D:
        def f(self) -> str: ...
";
    let check = |code, minor| check_files("stub", &[("decls.pyi", STUB)], code, minor);
    for (code, num_warns) in [
        ("d = pyimport \"./decls\"\nprint! d.new(1)\n", 1),
        ("d = pyimport \"./decls\"\nprint! d.C().added()\n", 1),
        ("d = pyimport \"./decls\"\nprint! d.C().plain()\n", 0),
        ("d = pyimport \"./decls\"\nprint! d.D()\n", 0),
    ] {
        let (old, new) = (check(code, 12), check(code, 13));
        assert!(
            old.errs.is_empty() && new.errs.is_empty(),
            "{code}: {:?}",
            old.errs
        );
        assert_eq!(old.warns.len(), num_warns, "{code}: {:?}", old.warns);
        assert!(new.warns.is_empty(), "{code}: {:?}", new.warns);
    }
    // the types are those of the target
    for (code, minor) in [
        (
            "d = pyimport \"./decls\"\ni: Int = d.changed(1)\nprint! i\n",
            13,
        ),
        (
            "d = pyimport \"./decls\"\ns: Str = d.changed(\"a\")\nprint! s\n",
            12,
        ),
        (
            "d = pyimport \"./decls\"\ni: Int = d.D().f()\nprint! i\n",
            13,
        ),
        (
            "d = pyimport \"./decls\"\ns: Str = d.D().f()\nprint! s\n",
            12,
        ),
    ] {
        let ok = check(code, minor);
        assert!(
            ok.errs.is_empty() && ok.warns.is_empty(),
            "{code}: {:?}",
            ok.errs
        );
        assert!(!check(code, 25 - minor).errs.is_empty(), "{code}");
    }
}

/// What is guarded by the version is not reported, and what is guarded wrongly is.
#[test]
fn guarded() {
    const IMPORTS: &str = "sys = pyimport \"sys\"\nd = pyimport \"./decls\"\n";
    // (the code, the warnings for 3.12, those for 3.13)
    let cases = [
        (
            "if! sys.version_info.minor >= 13, do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info[1] >= 13, do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! 13 <= sys.version_info.minor, do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! not(sys.version_info.minor < 13), do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info.major == 3 and sys.version_info.minor >= 13, do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "{version_info;} = sys\nif! version_info.minor >= 13, do!:\n    print! d.New\n",
            0,
            0,
        ),
        // the whole of it, which is longer than `(3, 13)`
        (
            "if! sys.version_info >= (3, 13), do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info > (3, 13), do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! not((3, 13) <= sys.version_info), do!:\n    print! d.removed(1)\n",
            0,
            0,
        ),
        (
            "if! not(sys.version_info < (3, 13)), do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info > (3, 12, 9, \"final\", 0), do!:\n    print! d.New\n",
            1,
            0,
        ),
        (
            "if! sys.version_info >= (3, 13, 1), do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info >= (4,), do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info >= (3,), do!:\n    print! d.New\n",
            1,
            0,
        ),
        (
            "if! sys.version_info >= (3, 12), do!:\n    print! d.New\n",
            1,
            0,
        ),
        (
            "if! sys.version_info <= (3, 12), do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info == (3, 12), do!:\n    print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info != (3, 12), do!:\n    print! d.New\n",
            1,
            0,
        ),
        (
            "{version_info;} = sys\nif! version_info >= (3, 13), do!:\n    print! d.New\n",
            0,
            0,
        ),
        // `d.removed` is missing in 3.13
        (
            "if! sys.version_info < (3, 13), do!:\n    print! d.removed(1)\n",
            0,
            0,
        ),
        (
            "if! sys.version_info <= (3, 13), do!:\n    print! d.removed(1)\n",
            0,
            0,
        ),
        (
            "if! sys.version_info == (3, 13), do!:\n    print! d.removed(1)\n",
            0,
            0,
        ),
        (
            "if! sys.version_info >= (3, 13), do!:\n    print! d.removed(1)\n",
            0,
            1,
        ),
        // it depends on the micro version
        (
            "if! sys.version_info >= (3, 13, 1), do!:\n    print! d.removed(1)\n",
            0,
            1,
        ),
        (
            "if! sys.version_info < (3, 13, 1), do!:\n    print! d.removed(1)\n",
            0,
            1,
        ),
        (
            "if! sys.version_info < (3, 12, 1), do!:\n    print! d.removed(1)\n",
            0,
            0,
        ),
        (
            "if! sys.version_info >= (3, 13):\n    do!: print! d.New\n    do!: print! d.removed(1)\n",
            0,
            0,
        ),
        // both branches, each with what only its versions have
        (
            "if! sys.version_info.minor >= 13:\n    do!: print! d.New\n    do!: print! d.removed(1)\n",
            0,
            0,
        ),
        (
            "x = if sys.version_info.minor >= 13:\n    do: d.New\n    do: d.C\nprint! x\n",
            0,
            0,
        ),
        // the wrong way round
        (
            "if! sys.version_info.minor < 13:\n    do!: print! d.New\n    do!: print! d.removed(1)\n",
            1,
            1,
        ),
        // too weak
        (
            "if! sys.version_info.minor >= 12, do!:\n    print! d.New\n",
            1,
            0,
        ),
        (
            "if! sys.version_info.major >= 3, do!:\n    print! d.New\n",
            1,
            0,
        ),
        // the version does not decide it
        (
            "if! sys.version_info.minor >= 13 or sys.maxsize > 1, do!:\n    print! d.New\n",
            1,
            0,
        ),
        // nested, and after the block
        (
            "if! sys.version_info.minor >= 13, do!:\n    if! sys.maxsize > 1, do!:\n        print! d.New\n",
            0,
            0,
        ),
        (
            "if! sys.version_info.minor >= 13, do!:\n    print! d.C\nprint! d.New\n",
            1,
            0,
        ),
        // the right operand is not evaluated
        (
            "print!(sys.version_info.minor >= 13 and d.New == d.New)\n",
            0,
            0,
        ),
        (
            "print!(sys.version_info.minor < 13 or d.New == d.New)\n",
            0,
            0,
        ),
        (
            "print!(sys.version_info.minor >= 13 or d.New == d.New)\n",
            2,
            0,
        ),
        // arguments of a method are not the branches of the `if!` it is in the condition of
        (
            "if! \"\".format(sys.version_info.minor >= 13, d.New) == \"\", do!:\n    print! 1\n",
            1,
            0,
        ),
        // not that `version_info`
        (
            "v = {.version_info = {.minor = 1}}\nif! v.version_info.minor >= 13, do!:\n    print! d.New\n",
            1,
            0,
        ),
    ];
    let codes = cases
        .iter()
        .map(|(code, ..)| &*Box::leak(format!("{IMPORTS}{code}").into_boxed_str()))
        .collect::<Vec<&'static str>>();
    for minor in [12, 13] {
        let results = check_all("guarded", &[("decls.d.er", DECLS)], codes.clone(), minor);
        assert_eq!(results.len(), cases.len());
        for ((code, old, new), checked) in cases.iter().zip(results) {
            let expected = if minor == 12 { *old } else { *new };
            assert!(
                checked.errs.is_empty(),
                "3.{minor}\n{code}{:?}",
                checked.errs
            );
            assert_eq!(
                checked.warns.len(),
                expected,
                "3.{minor}\n{code}{:?}",
                checked.warns
            );
        }
    }
}
