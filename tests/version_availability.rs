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
    let files = files.to_vec();
    let run = move || {
        let dir: PathBuf = temp_dir().join(format!("erg_avail_{}_{name}_{minor}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (file, content) in files {
            fs::write(dir.join(file), content).unwrap();
        }
        fs::write(dir.join("decls.py"), "").unwrap();
        let main = dir.join("main.er");
        fs::write(&main, code).unwrap();
        let mut cfg = ErgConfig::with_main_path(main);
        cfg.target_version = Some(PythonVersion::new(3, Some(minor), Some(0)));
        let shared = SharedCompilerResource::new(cfg.copy());
        let mut builder = PackageBuilder::inherit(cfg, shared);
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
        fs::remove_dir_all(&dir).unwrap();
        let warns = warns
            .iter()
            .filter(|warn| warn.core.kind == ErrorKind::AttributeWarning)
            .map(|warn| remove_style(&warn.core.main_message))
            .collect();
        Checked { warns, errs }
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
