use std::env::var;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use crate::normalize_path;
use crate::pyfinder::{local_venv_root, platform};
use crate::python_util::{_opt_which_python, get_sys_path};
use crate::style::RESET;
use crate::style::colors::*;

fn fallback_erg_path() -> PathBuf {
    #[allow(deprecated)]
    std::env::home_dir().map_or(PathBuf::from(".erg"), |path| path.join(".erg"))
}

/// Does this directory hold Erg's library? A directory *named* `lib/core` is not enough:
/// an empty one beside the executable used to be taken for Erg's, and every program then
/// died with `ModuleNotFoundError: _erg_std_prelude`. That file is what compilation
/// starts from, so its presence is the question actually being asked.
fn holds_erg_lib(dir: &Path) -> bool {
    dir.join("lib")
        .join("core")
        .join("_erg_std_prelude.d.er")
        .is_file()
}

/// The directory the running executable carries its library in: next to it (a release
/// archive unpacks to `erg` and `lib/` side by side) or one level up (`prefix/bin/erg`
/// with `prefix/lib/`).
fn exe_relative_erg_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    for cand in [Some(dir), dir.parent()].into_iter().flatten() {
        if holds_erg_lib(cand) {
            return Some(cand.to_path_buf());
        }
    }
    None
}

/// The standard library built into the running executable.
///
/// A release archive holds `erg` and `lib/` side by side, but only the executable
/// survives being copied onto `PATH` -- which is what `cargo binstall`, a package
/// manager, and a person with one file to move all do. So the executable carries its own
/// copy. It is registered by the binary's `main` before anything is compiled; a program
/// that embeds the compiler registers nothing and resolution goes on as it did.
pub struct EmbeddedLib {
    /// Identifies this copy of the library by its content.
    pub id: &'static str,
    /// Every file, by its path relative to the library's root (`core/...`, `pystd/...`).
    pub files: &'static [(&'static str, &'static [u8])],
}

static EMBEDDED_LIB: OnceLock<EmbeddedLib> = OnceLock::new();

/// Hand the library this executable carries to the path resolver. Only the first call
/// counts, and it must come before anything is compiled.
pub fn set_embedded_lib(lib: EmbeddedLib) {
    let _ = EMBEDDED_LIB.set(lib);
}

fn unpack_embedded_lib(lib: &EmbeddedLib, dest: &Path) -> std::io::Result<()> {
    for (rel, content) in lib.files {
        // The paths are this build's own, so this rejects nothing in practice; it is here
        // because a file written outside `dest` would be a silent disaster and the check
        // costs nothing.
        if Path::new(rel)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            continue;
        }
        let path = dest.join("lib").join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, content)?;
    }
    Ok(())
}

/// The embedded library, unpacked where the compiler can read it: `~/.erg/dist/<id>`,
/// which then holds `lib/` like any other Erg root.
///
/// `<id>` is the content of the copy, not the version. A version does not change while
/// the library is being worked on, so a copy unpacked before an edit would go on being
/// used after it; by content, an edited library simply unpacks as a new directory. Two
/// installed versions do not collide either.
fn embedded_erg_path() -> Option<PathBuf> {
    let lib = EMBEDDED_LIB.get()?;
    if lib.files.is_empty() {
        return None;
    }
    let dist = erg_user_path().join("dist");
    let root = dist.join(lib.id);
    if !holds_erg_lib(&root) {
        // Unpacked beside the destination and moved into place in one step: a copy left
        // half-written by an interrupted run -- or being written by another process right
        // now -- must not be picked up as though it were complete.
        let tmp = dist.join(format!(".tmp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        if let Err(err) = unpack_embedded_lib(lib, &tmp) {
            eprintln!(
                "{RED}[ERR] failed to unpack the standard library into {}: {err}{RESET}",
                tmp.display()
            );
        } else if fs::rename(&tmp, &root).is_err() && !holds_erg_lib(&root) {
            eprintln!(
                "{RED}[ERR] failed to move the standard library into {}{RESET}",
                root.display()
            );
        }
        let _ = fs::remove_dir_all(&tmp);
    }
    holds_erg_lib(&root).then(|| root.canonicalize().unwrap_or(root))
}

/// Nothing held a library. Say what was looked for: the failure otherwise surfaces much
/// later as `ModuleNotFoundError: _erg_std_prelude`, which names neither the missing
/// installation nor the way to supply one.
fn report_missing_lib() {
    eprintln!("{RED}[ERR] Erg's standard library was not found.{RESET}");
    eprintln!("  Looked for a directory holding `lib/core/_erg_std_prelude.d.er`:");
    match var("ERG_PATH") {
        Ok(path) => eprintln!("    - $ERG_PATH ({path})"),
        Err(_) => eprintln!("    - $ERG_PATH (not set)"),
    }
    match std::env::current_exe() {
        Ok(exe) => eprintln!("    - beside {}, and one level up", exe.display()),
        Err(_) => eprintln!("    - beside the executable, and one level up"),
    }
    eprintln!("    - {}", fallback_erg_path().display());
    eprintln!("  Unpack a release archive and keep `erg` and `lib` together, run the");
    eprintln!("  installer, or point ERG_PATH at the directory that contains `lib`:");
    eprintln!("    https://github.com/erg-lang/erg#installation");
}

fn _erg_path() -> PathBuf {
    // `ERG_PATH` is the author's own answer and is taken as given. When it does not
    // resolve, say so: quietly using a different tree turns a typo into an opaque
    // `ModuleNotFoundError` much later.
    if let Ok(path) = var("ERG_PATH") {
        match PathBuf::from(&path).canonicalize() {
            Ok(path) => return path,
            Err(_) => eprintln!("{RED}[ERR] ERG_PATH ({path}) not found{RESET}"),
        }
    }
    // The library that came with this executable is by definition the one that matches
    // it, so it is preferred to `CARGO_ERG_PATH` -- the `.erg` of whatever machine built
    // the binary, which is right for one built here and, on a machine that has both,
    // can be another version's.
    if let Some(path) = exe_relative_erg_path().and_then(|path| path.canonicalize().ok()) {
        return path;
    }
    // Before `CARGO_ERG_PATH` and `~/.erg`, which are whatever some earlier install left
    // there: a `~/.erg` written by last year's `cargo install` is a library of another
    // version, and taking it over the one this executable was built with is how a
    // correctly downloaded binary ends up failing in ways that point nowhere.
    if let Some(path) = embedded_erg_path() {
        return path;
    }
    // no `holds_erg_lib` here: `CARGO_ERG_PATH` is the build machine's `~/.erg`, which is
    // exactly what `fallback_erg_path` returns below, so rejecting it changes nothing but
    // whether the answer went through `canonicalize`
    if let Ok(path) = PathBuf::from(env!("CARGO_ERG_PATH")).canonicalize() {
        return path;
    }
    let fallback = fallback_erg_path();
    if !holds_erg_lib(&fallback) {
        report_missing_lib();
    }
    fallback
}
/// One of the library's directories, under whichever root [`erg_path`] settled on.
fn erg_lib_subdir(name: &str) -> PathBuf {
    let path = erg_path().join("lib").join(name);
    path.canonicalize().unwrap_or_else(|_| {
        // Only worth saying when the root does hold a library and this one directory is
        // missing from it. When no root was found at all, `report_missing_lib` has said so
        // in full already, and repeating it once per directory buries that message under
        // four lines naming `ERG_PATH`, which in that case is usually not even set.
        if holds_erg_lib(erg_path()) {
            eprintln!("{RED}[ERR] {} not found{RESET}", path.display());
        }
        path
    })
}
fn _erg_std_path() -> PathBuf {
    erg_lib_subdir("std")
}
fn _erg_core_path() -> PathBuf {
    erg_lib_subdir("core")
}
fn _erg_core_decl_path() -> PathBuf {
    erg_lib_subdir("core.d")
}
fn _erg_pystd_path() -> PathBuf {
    erg_lib_subdir("pystd")
}
fn _erg_pkgs_path() -> PathBuf {
    if let Ok(path) = erg_path().join("lib").join("pkgs").canonicalize() {
        return path;
    }
    // The one `lib/*` that may live under another root: packages are what the user
    // installed, not part of what a distribution ships. A release archive has no `pkgs`
    // at all (`erg_compiler/build.rs` makes it in `~/.erg`), and a binary that found its
    // library beside itself should still see the packages the user has.
    let installed = fallback_erg_path().join("lib/pkgs");
    installed.canonicalize().unwrap_or(installed)
}
/// An entry that does not resolve -- a stale `.pth` target, a venv moved after it was
/// made -- is dropped. It used to become Erg's package directory, which is not a Python
/// path at all and put the same directory in the list once per bad entry.
fn _sys_path() -> impl Iterator<Item = PathBuf> {
    get_sys_path(None)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.canonicalize().ok())
}
fn _python_site_packages() -> impl Iterator<Item = PathBuf> {
    // a project-local venv/conda env takes precedence over the global sys.path
    let paths = match local_venv_root() {
        Some(root) => platform::venv_site_packages(&root),
        None => get_sys_path(None).unwrap_or_default(),
    };
    paths
        .into_iter()
        .filter(|p| p.ends_with("site-packages"))
        .filter_map(|p| p.canonicalize().ok())
}

pub static ERG_PATH: OnceLock<PathBuf> = OnceLock::new();
pub static ERG_CORE_PATH: OnceLock<PathBuf> = OnceLock::new();
pub static ERG_CORE_DECL_PATH: OnceLock<PathBuf> = OnceLock::new();
pub static ERG_STD_PATH: OnceLock<PathBuf> = OnceLock::new();
pub static ERG_PYSTD_PATH: OnceLock<PathBuf> = OnceLock::new();
pub static ERG_PKGS_PATH: OnceLock<PathBuf> = OnceLock::new();
pub static PYTHON_SYS_PATH: OnceLock<Vec<PathBuf>> = OnceLock::new();
pub static PYTHON_SITE_PACKAGES: OnceLock<Vec<PathBuf>> = OnceLock::new();
pub static PYTHON_PATH: OnceLock<Result<String, String>> = OnceLock::new();

/// `~/.erg`: where this user's own files go (REPL history, the ELS log, installed
/// packages). Not [`erg_path`], which is wherever the running binary found its library --
/// for a release unpacked into an install prefix that is a directory the user may not be
/// able to write, and would be shared with everyone else on the machine.
pub fn erg_user_path() -> PathBuf {
    fallback_erg_path()
}

/// == `Path::new("~/.erg")` if ERG_PATH is not set
pub fn erg_path() -> &'static PathBuf {
    ERG_PATH.get_or_init(|| normalize_path(_erg_path())) // .with(|s| s.clone())
}

/// == `Path::new("~/.erg/lib/core")` if ERG_PATH is not set
pub fn erg_core_path() -> &'static PathBuf {
    ERG_CORE_PATH.get_or_init(|| normalize_path(_erg_core_path()))
}

/// == `Path::new("~/.erg/lib/core.d")` if ERG_PATH is not set
pub fn erg_core_decl_path() -> &'static PathBuf {
    ERG_CORE_DECL_PATH.get_or_init(|| normalize_path(_erg_core_decl_path()))
}

/// == `Path::new("~/.erg/lib/std")` if ERG_PATH is not set
pub fn erg_std_path() -> &'static PathBuf {
    ERG_STD_PATH.get_or_init(|| normalize_path(_erg_std_path()))
}

/// == `Path::new("~/.erg/lib/pystd")` if ERG_PATH is not set
pub fn erg_pystd_path() -> &'static PathBuf {
    ERG_PYSTD_PATH.get_or_init(|| normalize_path(_erg_pystd_path()))
}

/// == `Path::new("~/.erg/lib/pkgs")` if ERG_PATH is not set
pub fn erg_pkgs_path() -> &'static PathBuf {
    ERG_PKGS_PATH.get_or_init(|| normalize_path(_erg_pkgs_path()))
}

pub fn python_sys_path() -> &'static Vec<PathBuf> {
    PYTHON_SYS_PATH.get_or_init(|| _sys_path().collect())
}

pub fn python_site_packages() -> &'static Vec<PathBuf> {
    PYTHON_SITE_PACKAGES.get_or_init(|| _python_site_packages().collect())
}

pub fn opt_which_python() -> Result<&'static String, &'static String> {
    PYTHON_PATH.get_or_init(_opt_which_python).as_ref()
}

pub fn is_std_decl_path(path: &Path) -> bool {
    path.starts_with(erg_pystd_path().as_path())
}

pub fn is_pystd_main_module(path: &Path) -> bool {
    let mut path = PathBuf::from(path);
    if path.ends_with("__init__.d.er") {
        path.pop();
        path.pop();
    } else {
        path.pop();
    }
    path == erg_pystd_path().as_path()
}
