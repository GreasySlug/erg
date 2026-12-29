//! utilities for calling CPython.
//!
//! CPythonを呼び出すためのユーティリティー
use std::env::{current_dir, set_current_dir, temp_dir};
use std::fs::{File, canonicalize, remove_file};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};

use crate::env::opt_which_python;
use crate::io::Output;
use crate::pathutil::remove_verbatim;
use crate::random::random;
use crate::serialize::get_magic_num_from_bytes;

#[cfg(unix)]
pub const BUILTIN_PYTHON_MODS: [&str; 178] = [
    "__future__",
    "abc",
    "argparse",
    "array",
    "ast",
    "asyncio",
    "atexit",
    "base64",
    "bdb",
    "binascii",
    "bisect",
    "builtins",
    "bz2",
    "calendar",
    "cmath",
    "cmd",
    "code",
    "codecs",
    "codeop",
    "collections",
    "colorsys",
    "compileall",
    "concurrent",
    "configparser",
    "contextlib",
    "contextvars",
    "copy",
    "copyreg",
    "cProfile",
    "csv",
    "ctypes",
    "curses",
    "dataclasses",
    "datetime",
    "dbm",
    "decimal",
    "difflib",
    "dis",
    "distutils",
    "doctest",
    "email",
    "encodings",
    "ensurepip",
    "enum",
    "errno",
    "faulthandler",
    "fcntl",
    "filecmp",
    "fileinput",
    "fnmatch",
    "fractions",
    "ftplib",
    "functools",
    "gc",
    "getopt",
    "getpass",
    "gettext",
    "glob",
    "graphlib",
    "grp",
    "gzip",
    "hashlib",
    "heapq",
    "hmac",
    "html",
    "http",
    "imaplib",
    "importlib",
    "inspect",
    "io",
    "ipaddress",
    "itertools",
    "json",
    "keyword",
    "lib2to3",
    "linecache",
    "locale",
    "logging",
    "lzma",
    "mailbox",
    "marshal",
    "math",
    "mimetypes",
    "mmap",
    "modulefinder",
    "multiprocessing",
    "netrc",
    "numbers",
    "operator",
    "os",
    "pathlib",
    "pdb",
    "pickle",
    "pickletools",
    "pkgutil",
    "platform",
    "plistlib",
    "poplib",
    "posix",
    "pprint",
    "profile",
    "pstats",
    "pty",
    "pwd",
    "py_compile",
    "pyclbr",
    "pydoc",
    "queue",
    "quopri",
    "random",
    "re",
    "readline",
    "reprlib",
    "resource",
    "rlcompleter",
    "runpy",
    "sched",
    "secrets",
    "select",
    "selectors",
    "shelve",
    "shlex",
    "shutil",
    "signal",
    "site",
    "smtplib",
    "socket",
    "socketserver",
    "sqlite3",
    "ssl",
    "stat",
    "statistics",
    "string",
    "stringprep",
    "struct",
    "subprocess",
    "symtable",
    "sys",
    "sysconfig",
    "syslog",
    "tabnanny",
    "tarfile",
    "tempfile",
    "termios",
    "test",
    "textwrap",
    "threading",
    "time",
    "timeit",
    "tkinter",
    "token",
    "tokenize",
    "tomllib",
    "trace",
    "traceback",
    "tracemalloc",
    "tty",
    "turtle",
    "turtledemo",
    "types",
    "typing",
    "unicodedata",
    "unittest",
    "urllib",
    "uuid",
    "venv",
    "warnings",
    "wave",
    "weakref",
    "webbrowser",
    "wsgiref",
    "xml",
    "xmlrpc",
    "zipapp",
    "zipfile",
    "zipimport",
    "zlib",
    "zoneinfo",
];
#[cfg(windows)]
pub const BUILTIN_PYTHON_MODS: [&str; 173] = [
    "__future__",
    "abc",
    "argparse",
    "array",
    "ast",
    "asyncio",
    "atexit",
    "base64",
    "bdb",
    "binascii",
    "bisect",
    "builtins",
    "bz2",
    "calendar",
    "cmath",
    "cmd",
    "code",
    "codecs",
    "codeop",
    "collections",
    "colorsys",
    "compileall",
    "concurrent",
    "configparser",
    "contextlib",
    "contextvars",
    "copy",
    "copyreg",
    "cProfile",
    "csv",
    "ctypes",
    "curses",
    "dataclasses",
    "datetime",
    "dbm",
    "decimal",
    "difflib",
    "dis",
    "distutils",
    "doctest",
    "email",
    "encodings",
    "ensurepip",
    "enum",
    "errno",
    "faulthandler",
    "filecmp",
    "fileinput",
    "fnmatch",
    "fractions",
    "ftplib",
    "functools",
    "gc",
    "getopt",
    "getpass",
    "gettext",
    "glob",
    "graphlib",
    "gzip",
    "hashlib",
    "heapq",
    "hmac",
    "html",
    "http",
    "imaplib",
    "importlib",
    "inspect",
    "io",
    "ipaddress",
    "itertools",
    "json",
    "keyword",
    "lib2to3",
    "linecache",
    "locale",
    "logging",
    "lzma",
    "mailbox",
    "marshal",
    "math",
    "mimetypes",
    "mmap",
    "modulefinder",
    "msvcrt",
    "multiprocessing",
    "netrc",
    "numbers",
    "operator",
    "os",
    "pathlib",
    "pdb",
    "pickle",
    "pickletools",
    "pkgutil",
    "plistlib",
    "poplib",
    "platform",
    "plistlib",
    "poplib",
    "pprint",
    "profile",
    "pstats",
    "py_compile",
    "pyclbr",
    "pydoc",
    "queue",
    "quopri",
    "random",
    "re",
    "reprlib",
    "rlcompleter",
    "runpy",
    "sched",
    "secrets",
    "select",
    "selectors",
    "shelve",
    "shlex",
    "shutil",
    "signal",
    "site",
    "smtplib",
    "socket",
    "socketserver",
    "sqlite3",
    "ssl",
    "stat",
    "statistics",
    "string",
    "stringprep",
    "struct",
    "subprocess",
    "symtable",
    "sys",
    "sysconfig",
    "tabnanny",
    "tarfile",
    "tempfile",
    "test",
    "textwrap",
    "threading",
    "time",
    "timeit",
    "tkinter",
    "token",
    "tokenize",
    "tomllib",
    "trace",
    "traceback",
    "tracemalloc",
    "turtle",
    "turtledemo",
    "types",
    "typing",
    "unicodedata",
    "unittest",
    "urllib",
    "uuid",
    "venv",
    "warnings",
    "wave",
    "weakref",
    "webbrowser",
    "winreg",
    "winsound",
    "wsgiref",
    "xml",
    "xmlrpc",
    "zipapp",
    "zipfile",
    "zipimport",
    "zlib",
    "zoneinfo",
];
#[cfg(not(any(windows, unix)))]
pub const BUILTIN_PYTHON_MODS: [&str; 167] = [
    "__future__",
    "abc",
    "argparse",
    "array",
    "ast",
    "asyncio",
    "atexit",
    "base64",
    "bdb",
    "binascii",
    "bisect",
    "builtins",
    "bz2",
    "calendar",
    "cmath",
    "cmd",
    "code",
    "codecs",
    "codeop",
    "collections",
    "colorsys",
    "compileall",
    "concurrent",
    "configparser",
    "contextlib",
    "contextvars",
    "copy",
    "copyreg",
    "cProfile",
    "csv",
    "ctypes",
    "dataclasses",
    "datetime",
    "dbm",
    "decimal",
    "difflib",
    "dis",
    "distutils",
    "doctest",
    "email",
    "encodings",
    "ensurepip",
    "enum",
    "errno",
    "faulthandler",
    "filecmp",
    "fileinput",
    "fnmatch",
    "fractions",
    "ftplib",
    "functools",
    "gc",
    "getopt",
    "getpass",
    "gettext",
    "glob",
    "graphlib",
    "gzip",
    "hashlib",
    "heapq",
    "hmac",
    "html",
    "http",
    "imaplib",
    "importlib",
    "inspect",
    "io",
    "ipaddress",
    "itertools",
    "json",
    "keyword",
    "lib2to3",
    "linecache",
    "locale",
    "logging",
    "lzma",
    "mailbox",
    "marshal",
    "math",
    "mimetypes",
    "mmap",
    "modulefinder",
    "multiprocessing",
    "netrc",
    "numbers",
    "operator",
    "os",
    "pathlib",
    "pdb",
    "pickle",
    "pickletools",
    "pkgutil",
    "platform",
    "plistlib",
    "poplib",
    "pprint",
    "profile",
    "pstats",
    "py_compile",
    "pyclbr",
    "pydoc",
    "queue",
    "quopri",
    "random",
    "re",
    "reprlib",
    "rlcompleter",
    "runpy",
    "sched",
    "secrets",
    "select",
    "selectors",
    "shelve",
    "shlex",
    "shutil",
    "signal",
    "site",
    "smtplib",
    "socket",
    "socketserver",
    "sqlite3",
    "ssl",
    "stat",
    "statistics",
    "string",
    "stringprep",
    "struct",
    "subprocess",
    "symtable",
    "sys",
    "sysconfig",
    "tabnanny",
    "tarfile",
    "tempfile",
    "test",
    "textwrap",
    "threading",
    "time",
    "timeit",
    "tkinter",
    "token",
    "tokenize",
    "tomllib",
    "trace",
    "traceback",
    "tracemalloc",
    "turtle",
    "turtledemo",
    "types",
    "typing",
    "unicodedata",
    "unittest",
    "urllib",
    "uuid",
    "venv",
    "warnings",
    "wave",
    "weakref",
    "webbrowser",
    "wsgiref",
    "xml",
    "xmlrpc",
    "zipapp",
    "zipfile",
    "zipimport",
    "zlib",
    "zoneinfo",
];
pub const EXT_PYTHON_MODS: [&str; 7] = [
    "matplotlib",
    "numpy",
    "pandas",
    "requests",
    "setuptools",
    "tqdm",
    "urllib3",
];
pub const EXT_COMMON_ALIAS: [&str; 7] = [
    "mpl",
    "np",
    "pd",
    "requests",
    "setuptools",
    "tqdm",
    "urllib3",
];

/// `s` as the contents of a Python string literal, with nothing left in it that a shell
/// could take for its own.
fn escape_py_str(s: &str) -> String {
    let mut escaped = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_') {
            escaped.push(c);
        } else {
            escaped += &format!("\\U{:08x}", c as u32);
        }
    }
    escaped
}

fn escape_py_code(code: &str) -> String {
    code.replace('"', "\\\"").replace('`', "\\`")
}

#[cfg(unix)]
fn signal_name(signal: i32) -> &'static str {
    match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        _ => "unknown signal",
    }
}

/// Convert a terminated child process's [`ExitStatus`] into an exit code.
///
/// [`ExitStatus::code`] returns `None` when the process was terminated by a
/// signal, so a bare `.code().unwrap_or(0)` makes a crashed child (e.g. a
/// SIGSEGV in the Python interpreter caused by broken bytecode) look like a
/// successful run. On Unix, this reports the signal to stderr and returns
/// `128 + signal` (the shell convention, e.g. 139 for SIGSEGV). On other
/// platforms `code()` is always `Some` for a finished process; `1` is
/// returned as a defensive fallback.
pub fn exit_code_from_status(process: &str, status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            eprintln!(
                "{process} process terminated by signal {signal} ({})",
                signal_name(signal)
            );
            return 128 + signal;
        }
    }
    eprintln!("{process} process terminated abnormally");
    1
}

/// Locate the Python interpreter to use. See [`crate::pyfinder`] for the
/// discovery strategy (config / venv / conda / poetry / pyenv / PATH).
pub fn _opt_which_python() -> Result<String, String> {
    crate::pyfinder::find_python().map(|py| py.command())
}

fn which_python() -> &'static str {
    opt_which_python().unwrap_or_else(|err| panic!("{err}"))
}

pub fn detect_magic_number(py_command: &str) -> u32 {
    let out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/C")
            .arg(py_command)
            .arg("-c")
            .arg("import importlib.util as util;print(util.MAGIC_NUMBER.hex())")
            .output()
            .expect("cannot get the magic number from python")
    } else {
        let exec_command = format!(
            "{py_command} -c 'import importlib.util as util;print(util.MAGIC_NUMBER.hex())'",
        );
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .output()
            .expect("cannot get the magic number from python")
    };
    let s_hex_magic_num = String::from_utf8(out.stdout).unwrap();
    let first_byte = u8::from_str_radix(&s_hex_magic_num[0..=1], 16).unwrap();
    let second_byte = u8::from_str_radix(&s_hex_magic_num[2..=3], 16).unwrap();
    get_magic_num_from_bytes(&[first_byte, second_byte, 0, 0])
}

pub fn env_magic_number() -> u32 {
    detect_magic_number(which_python())
}

pub fn module_exists(py_command: &str, module: &str) -> bool {
    let code = format!(
        "import importlib; errc = 1 if importlib.util.find_spec('{module}') is None else 0; exit(errc)"
    );
    let out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/C")
            .arg(py_command)
            .arg("-c")
            .arg(code)
            .output()
            .expect("cannot get module spec")
    } else {
        let exec_command = format!("{py_command} -c '{code}'");
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .output()
            .expect("cannot get module spec")
    };
    out.status.success()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PythonVersion {
    pub major: u8,
    pub minor: Option<u8>,
    pub micro: Option<u8>,
}

impl Default for PythonVersion {
    fn default() -> Self {
        Self::new(3, Some(11), Some(0))
    }
}

impl PythonVersion {
    pub const V3_11: Self = Self::new(3, Some(11), Some(0));
    pub const V3_12: Self = Self::new(3, Some(12), Some(0));
    pub const V3_13: Self = Self::new(3, Some(13), Some(0));
    pub const V3_14: Self = Self::new(3, Some(14), Some(0));
    pub const V3_15: Self = Self::new(3, Some(15), Some(0));

    /// The minor versions of Python 3 Erg generates code for, oldest and newest.
    /// The range follows the versions CPython itself still maintains.
    pub const SUPPORTED_MINORS: std::ops::RangeInclusive<u8> = 11..=15;

    pub const fn new(major: u8, minor: Option<u8>, micro: Option<u8>) -> Self {
        Self {
            major,
            minor,
            micro,
        }
    }

    pub fn le(&self, other: &Self) -> bool {
        self.major <= other.major
            || (self.major == other.major && self.minor <= other.minor)
            || (self.major == other.major && self.minor == other.minor && self.micro <= other.micro)
    }

    pub fn minor_is(&self, major: u8, minor: u8) -> bool {
        self.major == major && self.minor == Some(minor)
    }

    pub fn is_supported(&self) -> bool {
        self.major == 3
            && self
                .minor
                .is_some_and(|minor| Self::SUPPORTED_MINORS.contains(&minor))
    }

    /// e.g. `Python 3.11-3.15`
    pub fn supported_range() -> String {
        let minors = Self::SUPPORTED_MINORS;
        format!("Python 3.{}-3.{}", minors.start(), minors.end())
    }

    pub fn to_command(&self) -> String {
        match (self.minor, self.micro) {
            (None, None) => format!("python{}", self.major),
            (Some(minor), None) => format!("python{}.{minor}", self.major),
            (None, Some(_)) => format!("python{}", self.major),
            (Some(minor), Some(micro)) => format!("python{}.{}.{}", self.major, minor, micro),
        }
    }
}

impl std::fmt::Display for PythonVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.major)?;
        for part in [self.minor, self.micro].into_iter().map_while(|part| part) {
            write!(f, ".{part}")?;
        }
        Ok(())
    }
}

impl std::str::FromStr for PythonVersion {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut iter = s.split('.');
        let major = iter.next().and_then(|i| i.parse().ok()).unwrap_or(3);
        let minor = iter.next().and_then(|i| i.parse().ok());
        let micro = iter.next().and_then(|i| i.parse().ok());
        Ok(Self::new(major, minor, micro))
    }
}

/// The versions of Python something exists in, both ends included.
/// `@since("3.13")` / `@until("3.12")` of a `.d.er` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct VersionRange {
    pub since: Option<(u8, u8)>,
    pub until: Option<(u8, u8)>,
}

impl VersionRange {
    /// Reads `3.13`: a major and a minor version, nothing else.
    pub fn parse_bound(s: &str) -> Option<(u8, u8)> {
        let (major, minor) = s.split_once('.')?;
        let is_number = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if !is_number(major) || !is_number(minor) {
            return None;
        }
        Some((major.parse().ok()?, minor.parse().ok()?))
    }

    pub fn contains(&self, version: &PythonVersion) -> bool {
        let Some(minor) = version.minor else {
            return true;
        };
        let version = (version.major, minor);
        self.since.is_none_or(|since| since <= version)
            && self.until.is_none_or(|until| version <= until)
    }

    pub fn is_empty(&self) -> bool {
        self.since
            .zip(self.until)
            .is_some_and(|(since, until)| since > until)
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        let both = Self {
            since: self.since.max(other.since),
            until: match (self.until, other.until) {
                (Some(l), Some(r)) => Some(l.min(r)),
                (l, r) => l.or(r),
            },
        };
        !both.is_empty()
    }
}

pub fn get_python_version(py_command: &str) -> Option<PythonVersion> {
    let out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/C")
            .arg(py_command)
            .arg("--version")
            .output()
            .expect("cannot get the python version")
    } else {
        let exec_command = format!("{py_command} --version");
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .output()
            .expect("cannot get the python version")
    };
    let s_version = String::from_utf8(out.stdout).unwrap();
    let iter = s_version.split(' ').nth(1)?;
    let mut iter = iter.split('.');
    let major = iter.next().and_then(|i| i.parse().ok()).unwrap_or(3);
    let minor = iter.next().and_then(|i| i.parse().ok());
    let micro = iter.next().and_then(|i| i.trim_end().parse().ok());
    Some(PythonVersion {
        major,
        minor,
        micro,
    })
}

pub fn env_python_version() -> Option<PythonVersion> {
    get_python_version(which_python())
}

pub fn get_sys_path(working_dir: Option<&Path>) -> Result<Vec<PathBuf>, std::io::Error> {
    let working_dir = canonicalize(working_dir.unwrap_or(Path::new(""))).unwrap_or_default();
    let working_dir = remove_verbatim(&working_dir);
    let py_command = opt_which_python().map_err(|e| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("cannot find python: {e}"),
        )
    })?;
    let code = "import os, sys; print('\\n'.join(map(lambda p: os.path.abspath(p), sys.path)))";
    let out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/C")
            .arg("cd")
            .arg(working_dir)
            .arg("&&")
            .arg(py_command)
            .arg("-c")
            .arg(code)
            .output()?
    } else {
        let exec_command = format!("cd {working_dir} && {py_command} -c \"{code}\"");
        Command::new("sh").arg("-c").arg(exec_command).output()?
    };
    let s_sys_path = String::from_utf8(out.stdout).unwrap();
    let res = s_sys_path
        .split('\n')
        .map(|s| PathBuf::from(s.trim().to_string()))
        .collect();
    Ok(res)
}

fn exec_pyc_in(
    file: impl AsRef<Path>,
    py_command: Option<&str>,
    working_dir: impl AsRef<Path>,
    script_dir: Option<&Path>,
    args: &[&str],
    stdout: impl Into<Stdio>,
) -> std::io::Result<ExitStatus> {
    let current_dir = current_dir()?;
    set_current_dir(working_dir.as_ref())?;
    let set_path = script_dir.map_or("".to_string(), |dir| {
        format!(
            // `''` is the working directory, which `-c` puts there
            "import sys; sys.path[:] = ['{}'] + [p for p in sys.path if p]; ",
            // `canonicalize` answers with a verbatim path on Windows
            escape_py_str(dir.to_string_lossy().trim_start_matches("\\\\?\\"))
        )
    });
    let code = format!(
        "{set_path}import marshal; exec(marshal.loads(open(r\"{}\", \"rb\").read()[16:]))",
        file.as_ref().display()
    );
    let command = py_command.map_or_else(|| which_python().to_string(), ToString::to_string);
    let mut out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/C")
            .arg(command)
            .arg("-c")
            .arg(code)
            .args(args)
            .stdout(stdout)
            .spawn()
            .expect("cannot execute python")
    } else {
        let exec_command = format!(
            "{command} -c \"{}\" {}",
            escape_py_code(&code),
            args.join(" ")
        );
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .stdout(stdout)
            .spawn()
            .expect("cannot execute python")
    };
    let res = out.wait();
    set_current_dir(current_dir)?;
    res
}

/// executes over a shell, cause `python` may not exist as an executable file (like pyenv)
pub fn exec_pyc(
    file: impl AsRef<Path>,
    py_command: Option<&str>,
    working_dir: Option<impl AsRef<Path>>,
    args: &[&str],
    stdout: impl Into<Stdio>,
) -> std::io::Result<ExitStatus> {
    if let Some(working_dir) = working_dir {
        return exec_pyc_in(file, py_command, working_dir, None, args, stdout);
    }
    let command = py_command.map_or_else(|| which_python().to_string(), ToString::to_string);
    let mut out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/C")
            .arg(command)
            .arg(file.as_ref())
            .args(args)
            .stdout(stdout)
            .spawn()
            .expect("cannot execute python")
    } else {
        let exec_command = format!("{command} {} {}", file.as_ref().display(), args.join(" "));
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .stdout(stdout)
            .spawn()
            .expect("cannot execute python")
    };
    out.wait()
}

/// evaluates over a shell, cause `python` may not exist as an executable file (like pyenv)
pub fn _eval_pyc<S: Into<String>>(file: S, py_command: Option<&str>) -> String {
    let command = py_command.map_or_else(|| which_python().to_string(), ToString::to_string);
    let out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/C")
            .arg(command)
            .arg(file.into())
            .spawn()
            .expect("cannot execute python")
    } else {
        let exec_command = format!("{command} {}", file.into());
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .spawn()
            .expect("cannot execute python")
    };
    let out = out.wait_with_output().expect("python doesn't work");
    String::from_utf8_lossy(&out.stdout).to_string()
}

pub fn exec_py(file: impl AsRef<Path>, args: &[&str]) -> std::io::Result<ExitStatus> {
    let mut child = if cfg!(windows) {
        Command::new(which_python())
            .arg(file.as_ref())
            .args(args)
            .spawn()
            .expect("cannot execute python")
    } else {
        let exec_command = format!(
            "{} {} {}",
            which_python(),
            file.as_ref().display(),
            args.join(" ")
        );
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .spawn()
            .expect("cannot execute python")
    };
    child.wait()
}

pub fn env_spawn_py(code: &str) -> Child {
    if cfg!(windows) {
        Command::new(which_python())
            .arg("-c")
            .arg(code)
            .spawn()
            .expect("cannot execute python")
    } else {
        let exec_command = format!("{} -c \"{}\"", which_python(), escape_py_code(code));
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .spawn()
            .expect("cannot execute python")
    }
}

pub fn spawn_py(py_command: Option<&str>, code: &str) -> Child {
    if cfg!(windows) {
        Command::new(py_command.unwrap_or(which_python()))
            .arg("-c")
            .arg(code)
            .spawn()
            .expect("cannot execute python")
    } else {
        let exec_command = format!(
            "{} -c \"{}\"",
            py_command.unwrap_or(which_python()),
            escape_py_code(code)
        );
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .spawn()
            .expect("cannot execute python")
    }
}

/// `script_dir` is where the source is. It is put on `sys.path`, as Python does with the
/// directory of a script it runs.
pub fn exec_pyc_code(
    code: &[u8],
    py_command: Option<&str>,
    script_dir: Option<&Path>,
    args: &[&str],
    output: Output,
) -> std::io::Result<ExitStatus> {
    let tmp_dir = temp_dir();
    let tmp_file = tmp_dir.join(format!("{}.pyc", random()));
    File::create(&tmp_file).unwrap().write_all(code).unwrap();
    let res = exec_pyc_in(
        &tmp_file,
        py_command,
        current_dir()?,
        script_dir,
        args,
        output,
    );
    remove_file(tmp_file)?;
    res
}

pub fn exec_py_code_with_output(
    code: &str,
    args: &[&str],
) -> std::io::Result<std::process::Output> {
    let tmp_dir = temp_dir();
    let tmp_file = tmp_dir.join(format!("{}.py", random()));
    File::create(&tmp_file)
        .unwrap()
        .write_all(code.as_bytes())
        .unwrap();
    let command = which_python();
    let out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/C")
            .arg(command)
            .arg(&tmp_file)
            .args(args)
            .stdout(Stdio::piped())
            .spawn()
            .expect("cannot execute python")
    } else {
        let exec_command = format!("{command} {} {}", tmp_file.display(), args.join(" "));
        Command::new("sh")
            .arg("-c")
            .arg(exec_command)
            .stdout(Stdio::piped())
            .spawn()
            .expect("cannot execute python")
    };
    let res = out.wait_with_output();
    remove_file(tmp_file)?;
    res
}

pub fn exec_py_code(code: &str, args: &[&str]) -> std::io::Result<ExitStatus> {
    let tmp_dir = temp_dir();
    let tmp_file = tmp_dir.join(format!("{}.py", random()));
    File::create(&tmp_file)
        .unwrap()
        .write_all(code.as_bytes())
        .unwrap();
    let res = exec_py(&tmp_file, args);
    remove_file(tmp_file)?;
    res
}

#[cfg(test)]
mod version_range_tests {
    use super::{PythonVersion, VersionRange};

    fn range(since: Option<&str>, until: Option<&str>) -> VersionRange {
        let bound = |s| VersionRange::parse_bound(s).unwrap();
        VersionRange {
            since: since.map(bound),
            until: until.map(bound),
        }
    }

    #[test]
    fn both_ends_are_included() {
        let v = |minor| PythonVersion::new(3, Some(minor), Some(4));
        let since = range(Some("3.13"), None);
        assert!(!since.contains(&v(12)));
        assert!(since.contains(&v(13)));
        let until = range(None, Some("3.12"));
        assert!(until.contains(&v(12)));
        assert!(!until.contains(&v(13)));
        assert!(range(Some("3.12"), Some("3.12")).contains(&v(12)));
        assert!(since.contains(&PythonVersion::new(3, None, None)));
    }

    #[test]
    fn overlaps() {
        let since = range(Some("3.13"), None);
        assert!(!since.overlaps(&range(None, Some("3.12"))));
        assert!(since.overlaps(&range(None, Some("3.13"))));
        assert!(since.overlaps(&VersionRange::default()));
        assert!(range(Some("3.13"), Some("3.12")).is_empty());
    }

    #[test]
    fn bounds_are_major_and_minor() {
        assert_eq!(VersionRange::parse_bound("3.13"), Some((3, 13)));
        for s in ["3", "3.", ".13", "3.13.1", "3.x", "+3.13", "3.999", ""] {
            assert_eq!(VersionRange::parse_bound(s), None, "{s}");
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::exit_code_from_status;
    use std::process::Command;

    /// A child killed by a signal has no exit code (`ExitStatus::code()` is
    /// `None`); make sure it is not mistaken for a successful run.
    /// Regression test: the erg runner used to swallow SIGSEGV of the child
    /// Python process via `.code().unwrap_or(0)`.
    #[test]
    fn signal_death_is_reported_as_nonzero_exit() {
        let status = Command::new("sh")
            .arg("-c")
            // simulates the Python child crashing with SIGSEGV (11)
            .arg("kill -SEGV $$")
            .status()
            .expect("failed to spawn sh");
        assert_eq!(status.code(), None);
        assert_eq!(exit_code_from_status("Python", status), 128 + 11);
    }

    #[test]
    fn normal_exit_code_is_preserved() {
        let status = Command::new("sh")
            .arg("-c")
            .arg("exit 42")
            .status()
            .expect("failed to spawn sh");
        assert_eq!(exit_code_from_status("Python", status), 42);
        let status = Command::new("sh")
            .arg("-c")
            .arg("exit 0")
            .status()
            .expect("failed to spawn sh");
        assert_eq!(exit_code_from_status("Python", status), 0);
    }
}
