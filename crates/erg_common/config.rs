//! defines a command-line parser for `ergc`.
//!
//! コマンドオプション(パーサー)を定義する
use std::env;
use std::fmt;
use std::io::{IsTerminal, Read, stdin};
use std::path::PathBuf;
use std::process;
use std::str::FromStr;
use std::sync::OnceLock;

use crate::ArcArray;
use crate::env::opt_which_python;
use crate::help_messages::{OPTIONS, command_message, mode_message};
use crate::io::{Input, Output};
use crate::levenshtein::get_similar_name;
use crate::normalize_path;
use crate::python_util::{PythonVersion, detect_magic_number, get_python_version};
use crate::serialize::{get_magic_num_from_bytes, opt_ver_from_magic_num};

#[cfg(not(feature = "pylib"))]
use erg_proc_macros::{new, pyclass, pymethods};
#[cfg(feature = "pylib")]
use pyo3::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErgMode {
    Lex,
    Parse,
    Desugar,
    TypeCheck,
    FullCheck,
    Compile,
    Transpile,
    Execute,
    LanguageServer,
    Lint,
    Read,
    Pack,
    /// generate Erg declarations (.d.er) from Python sources/stubs
    PyDecl,
    /// reformat sources in place
    Fmt,
}

impl FromStr for ErgMode {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "lex" | "lexer" => Ok(Self::Lex),
            "parse" | "parser" => Ok(Self::Parse),
            "desugar" | "desugarer" => Ok(Self::Desugar),
            "typecheck" | "lower" | "tc" => Ok(Self::TypeCheck),
            "fullcheck" | "check" | "checker" => Ok(Self::FullCheck),
            "comp" | "compile" | "compiler" => Ok(Self::Compile),
            "trans" | "transpile" | "transpiler" => Ok(Self::Transpile),
            "run" | "exec" | "execute" => Ok(Self::Execute),
            "server" | "language-server" => Ok(Self::LanguageServer),
            "lint" | "linter" => Ok(Self::Lint),
            "byteread" | "read" | "reader" | "dis" => Ok(Self::Read),
            "pack" | "package" => Ok(Self::Pack),
            "pydecl" | "py-decl" => Ok(Self::PyDecl),
            "fmt" | "format" | "formatter" => Ok(Self::Fmt),
            _ => Err(()),
        }
    }
}

impl TryFrom<&str> for ErgMode {
    type Error = ();
    fn try_from(s: &str) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<ErgMode> for &str {
    fn from(mode: ErgMode) -> Self {
        match mode {
            ErgMode::Lex => "lex",
            ErgMode::Parse => "parse",
            ErgMode::Desugar => "desugar",
            ErgMode::TypeCheck => "typecheck",
            ErgMode::FullCheck => "fullcheck",
            ErgMode::Compile => "compile",
            ErgMode::Transpile => "transpile",
            ErgMode::Execute => "execute",
            ErgMode::LanguageServer => "language-server",
            ErgMode::Lint => "lint",
            ErgMode::Read => "read",
            ErgMode::Pack => "pack",
            ErgMode::PyDecl => "pydecl",
            ErgMode::Fmt => "fmt",
        }
    }
}

impl fmt::Display for ErgMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", <&str>::from(*self))
    }
}

impl ErgMode {
    pub const fn is_language_server(&self) -> bool {
        matches!(self, Self::LanguageServer)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TranspileTarget {
    Python,
    Json,
    Toml,
}

impl From<&str> for TranspileTarget {
    fn from(s: &str) -> Self {
        match s {
            "python" | "py" => Self::Python,
            "json" => Self::Json,
            "toml" => Self::Toml,
            _ => panic!("unsupported transpile target: {s}"),
        }
    }
}

#[pyclass(from_py_object)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Package {
    pub name: &'static str,
    pub as_name: &'static str,
    pub version: &'static str,
    pub path: Option<&'static str>,
}

impl Package {
    pub const fn new(
        name: &'static str,
        as_name: &'static str,
        version: &'static str,
        path: Option<&'static str>,
    ) -> Self {
        Self {
            name,
            as_name,
            version,
            path,
        }
    }
}

#[pymethods]
impl Package {
    #[new]
    fn _new(name: String, as_name: String, version: String, path: Option<String>) -> Self {
        Self {
            name: Box::leak(name.into_boxed_str()),
            as_name: Box::leak(as_name.into_boxed_str()),
            version: Box::leak(version.into_boxed_str()),
            path: path.map(|s| Box::leak(s.into_boxed_str()) as &'static str),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ErgConfig {
    pub mode: ErgMode,
    /// optimization level.
    /// * 0: no optimization
    /// * 1 (default): e.g. constant folding, dead code elimination
    /// * 2: e.g. static dispatching, inlining, peephole
    /// * 3: e.g. JIT compiling
    pub opt_level: u8,
    pub no_std: bool,
    pub py_magic_num: Option<u32>, // the magic number cannot be uniquely determined from `target_version`
    pub py_command: Option<&'static str>,
    pub target_version: Option<PythonVersion>,
    pub transpile_target: Option<TranspileTarget>,
    pub py_server_timeout: u64,
    pub quiet_repl: bool,
    pub show_type: bool,
    pub input: Input,
    pub output: Output,
    pub dist_dir: Option<&'static str>,
    /// module name to be executed
    pub module: &'static str,
    /// verbosity level for system messages.
    /// * 0: display errors, warns
    /// * 1 (default): display errors, warnings and hints
    /// * 2: display errors, warnings, hints and progress
    pub verbose: u8,
    /// needed for `jupyter-erg`
    pub ps1: &'static str,
    pub ps2: &'static str,
    pub runtime_args: ArcArray<&'static str>,
    pub packages: ArcArray<Package>,
    /* ↓ options for pylyzer ↓ */
    pub effect_check: bool,
    pub ownership_check: bool,
    pub use_pylyzer: bool,
    pub no_infer_fn_type: bool,
    pub fast_error_report: bool,
    pub do_not_show_ext_errors: bool,
    pub respect_pyi: bool,
    /// generate Erg declarations from annotated `.py` sources when no
    /// `.d.er`/`.pyi` stub is found (requires the `pydecl` feature)
    pub decls_from_py: bool,
    /// options for `erg fmt`
    pub fmt: FmtConfig,
}

/// Everything `erg fmt` lets you configure.
///
/// Three knobs plus two output modes, and no config file: see
/// `docs/erg-fmt-design.md` §12 for why. Lives here rather than in `erg_fmt`
/// because `erg_common` cannot depend on it, and `ErgConfig` is what the CLI
/// fills in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FmtConfig {
    /// `--check`: report which files would change, write none of them.
    pub check: bool,
    /// `--stdout`: write the result to stdout instead of back to the file.
    pub stdout: bool,
    /// `--indent`: spaces per nesting level.
    pub indent: usize,
    /// `--max-blank-lines`: how many consecutive blank lines to allow.
    pub max_blank_lines: usize,
    /// `--max-width`: column beyond which a line is wrapped, where it can be.
    pub max_width: usize,
    /// `--exclude`: path substrings to skip when walking a directory.
    pub exclude: ArcArray<&'static str>,
}

impl Default for FmtConfig {
    fn default() -> Self {
        Self {
            check: false,
            stdout: false,
            indent: 4,
            max_blank_lines: 2,
            max_width: 100,
            exclude: ArcArray::from([]),
        }
    }
}

impl Default for ErgConfig {
    #[inline]
    fn default() -> Self {
        Self {
            mode: ErgMode::Execute,
            opt_level: 1,
            no_std: false,
            py_magic_num: None,
            py_command: None,
            target_version: None,
            transpile_target: None,
            py_server_timeout: 10,
            quiet_repl: false,
            show_type: false,
            input: Input::repl(),
            output: Output::stdout(),
            dist_dir: None,
            module: "<module>",
            verbose: 1,
            ps1: ">>> ",
            ps2: "... ",
            runtime_args: ArcArray::from([]),
            packages: ArcArray::from([]),
            effect_check: true,
            ownership_check: true,
            use_pylyzer: false,
            no_infer_fn_type: false,
            fast_error_report: false,
            do_not_show_ext_errors: false,
            respect_pyi: true,
            decls_from_py: false,
            fmt: FmtConfig::default(),
        }
    }
}

impl ErgConfig {
    pub fn with_main_path(path: PathBuf) -> Self {
        let path = normalize_path(path);
        Self {
            module: "<module>",
            input: Input::file(path),
            ..ErgConfig::default()
        }
    }

    pub fn string(src: String) -> Self {
        Self {
            input: Input::str(src),
            ..ErgConfig::default()
        }
    }

    /// clone alias (since the actual clone cost is low)
    #[inline]
    pub fn copy(&self) -> Self {
        self.clone()
    }

    pub fn dump_path(&self) -> PathBuf {
        if let Some(output) = &self.dist_dir {
            PathBuf::from(format!("{output}/{}", self.input.filename()))
        } else {
            self.input.full_path().to_path_buf()
        }
    }

    pub fn dump_filename(&self) -> String {
        if let Some(output) = &self.dist_dir {
            format!("{output}/{}", self.input.filename())
        } else {
            self.input.filename()
        }
    }

    pub fn dump_pyc_path(&self) -> PathBuf {
        let mut dump_path = self.dump_path();
        dump_path.set_extension("pyc");
        dump_path
    }

    pub fn dump_pyc_filename(&self) -> String {
        let dump_filename = self.dump_filename();
        if dump_filename.ends_with(".er") {
            dump_filename.replace(".er", ".pyc")
        } else {
            dump_filename + ".pyc"
        }
    }

    /// The version of Python compiled for: `target_version`, or that of the
    /// interpreter found. `None` if there is no interpreter.
    pub fn python_version(&self) -> Option<PythonVersion> {
        // asking the interpreter starts a process
        static FOUND: OnceLock<Option<PythonVersion>> = OnceLock::new();
        self.target_version
            .or_else(|| *FOUND.get_or_init(|| get_python_version(opt_which_python().ok()?)))
    }

    pub fn inherit(&self, path: PathBuf) -> Self {
        let path = normalize_path(path);
        Self {
            module: Box::leak(path.to_str().unwrap().to_string().into_boxed_str()),
            input: Input::file(path),
            ..self.copy()
        }
    }

    pub fn parse() -> Self {
        let mut args = env::args();
        args.next(); // "ergc"
        let mut cfg = Self::default();
        let mut runtime_args: Vec<&'static str> = vec![];
        let mut packages = vec![];
        let mut excludes: Vec<&'static str> = vec![];
        // not `for` because we need to consume the next argument
        while let Some(arg) = args.next() {
            match &arg[..] {
                /* Options */
                "--" => {
                    for arg in args {
                        runtime_args.push(Box::leak(arg.into_boxed_str()));
                    }
                    break;
                }
                "-c" | "--code" => {
                    cfg.input = Input::str(
                        args.next()
                            .unwrap_or_else(|| missing_value("the value of `-c` is not passed")),
                    );
                }
                "--no-std" => {
                    cfg.no_std = true;
                }
                "-?" | "-h" | "--help" => {
                    println!("{}", command_message());
                    if let "--mode" = args.next().as_ref().map(|s| &s[..]).unwrap_or("") {
                        println!("{}", mode_message());
                    }
                    process::exit(0);
                }
                "-m" | "--module" => {
                    let module = args
                        .next()
                        .unwrap_or_else(|| missing_value("the value of `-m` is not passed"))
                        .into_boxed_str();
                    cfg.module = Box::leak(module);
                }
                "--mode" => {
                    let mode = args
                        .next()
                        .unwrap_or_else(|| missing_value("the value of `--mode` is not passed"));
                    if let "-?" | "-h" | "--help" = &mode[..] {
                        println!("{}", mode_message());
                        process::exit(0);
                    }
                    cfg.mode = ErgMode::from_str(&mode).unwrap_or_else(|_| {
                        eprintln!("invalid mode: {mode}");
                        process::exit(1);
                    });
                }
                "--use-package" => {
                    let name = args
                        .next()
                        .unwrap_or_else(|| missing_value("`name` of `--use-package` is not passed"))
                        .into_boxed_str();
                    let as_name = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("`as_name` of `--use-package` is not passed")
                        })
                        .into_boxed_str();
                    let version = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("`version` of `--use-package` is not passed")
                        })
                        .into_boxed_str();
                    packages.push(Package::new(
                        Box::leak(name),
                        Box::leak(as_name),
                        Box::leak(version),
                        None,
                    ));
                }
                "--use-pylyzer" => {
                    cfg.use_pylyzer = true;
                }
                "--decls-from-py" => {
                    cfg.decls_from_py = true;
                }
                /* `erg fmt` */
                "--check" => {
                    cfg.fmt.check = true;
                }
                "--stdout" => {
                    cfg.fmt.stdout = true;
                }
                "--indent" => {
                    cfg.fmt.indent = parse_usize(args.next(), "--indent", 1);
                }
                "--max-blank-lines" => {
                    cfg.fmt.max_blank_lines = parse_usize(args.next(), "--max-blank-lines", 0);
                }
                "--max-width" => {
                    cfg.fmt.max_width = parse_usize(args.next(), "--max-width", 1);
                }
                "--exclude" => {
                    let pattern = args
                        .next()
                        .unwrap_or_else(|| missing_value("the value of `--exclude` is not passed"))
                        .into_boxed_str();
                    excludes.push(Box::leak(pattern) as &'static str);
                }
                "--use-local-package" => {
                    let name = args
                        .next()
                        .unwrap_or_else(|| missing_value("`name` of `--use-package` is not passed"))
                        .into_boxed_str();
                    let as_name = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("`as_name` of `--use-package` is not passed")
                        })
                        .into_boxed_str();
                    let version = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("`version` of `--use-package` is not passed")
                        })
                        .into_boxed_str();
                    let path = args
                        .next()
                        .unwrap_or_else(|| missing_value("`path` of `--use-package` is not passed"))
                        .into_boxed_str();
                    packages.push(Package::new(
                        Box::leak(name),
                        Box::leak(as_name),
                        Box::leak(version),
                        Some(Box::leak(path)),
                    ));
                }
                "--ping" => {
                    println!("pong");
                    process::exit(0);
                }
                "--ps1" => {
                    let ps1 = args
                        .next()
                        .unwrap_or_else(|| missing_value("the value of `--ps1` is not passed"))
                        .into_boxed_str();
                    cfg.ps1 = Box::leak(ps1);
                }
                "--ps2" => {
                    let ps2 = args
                        .next()
                        .unwrap_or_else(|| missing_value("the value of `--ps2` is not passed"))
                        .into_boxed_str();
                    cfg.ps2 = Box::leak(ps2);
                }
                "-o" | "--opt-level" | "--optimization-level" => {
                    cfg.opt_level = args
                        .next()
                        .unwrap_or_else(|| missing_value("the value of `-o` is not passed"))
                        .parse::<u8>()
                        .expect("the value of `-o` is not a number");
                }
                "--output-dir" | "--dest" | "--dist" | "--dest-dir" | "--dist-dir" => {
                    let output_dir = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("the value of `--output-dir` is not passed")
                        })
                        .into_boxed_str();
                    cfg.dist_dir = Some(Box::leak(output_dir));
                }
                "--py-command" | "--python-command" => {
                    let py_command = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("the value of `--py-command` is not passed")
                        })
                        .parse::<String>()
                        .expect("the value of `-py-command` is not a valid Python command");
                    let version = get_python_version(&py_command);
                    cfg.target_version = Some(supported_version(version, "--py-command"));
                    cfg.py_magic_num = Some(detect_magic_number(&py_command));
                    cfg.py_command = Some(Box::leak(py_command.into_boxed_str()));
                }
                "--hex-py-magic-num" | "--hex-python-magic-number" => {
                    let Some(s_hex_magic_num) = args.next() else {
                        eprintln!("the value of `--hex-py-magic-num` is not passed");
                        process::exit(2);
                    };
                    let byte = |range| {
                        let digits = s_hex_magic_num.get(range)?;
                        u8::from_str_radix(digits, 16).ok()
                    };
                    let (Some(first_byte), Some(second_byte)) = (byte(0..2), byte(2..4)) else {
                        eprintln!(
                            "the value of `--hex-py-magic-num` must begin with four hexadecimal digits, got `{s_hex_magic_num}`"
                        );
                        process::exit(2);
                    };
                    let py_magic_num = get_magic_num_from_bytes(&[first_byte, second_byte, 0, 0]);
                    let version = opt_ver_from_magic_num(py_magic_num);
                    cfg.target_version = Some(supported_version(version, "--hex-py-magic-num"));
                    cfg.py_magic_num = Some(py_magic_num);
                }
                "--py-magic-num" | "--python-magic-number" => {
                    let py_magic_num = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("the value of `--py-magic-num` is not passed")
                        })
                        .parse::<u32>()
                        .expect("the value of `--py-magic-num` is not a number");
                    let version = opt_ver_from_magic_num(py_magic_num);
                    cfg.target_version = Some(supported_version(version, "--py-magic-num"));
                    cfg.py_magic_num = Some(py_magic_num);
                }
                "--py-server-timeout" => {
                    cfg.py_server_timeout = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("the value of `--py-server-timeout` is not passed")
                        })
                        .parse::<u64>()
                        .expect("the value of `--py-server-timeout` is not a number");
                }
                "-q" | "--quiet-startup" | "--quiet-repl" => {
                    cfg.quiet_repl = true;
                }
                "-t" | "--show-type" => {
                    cfg.show_type = true;
                }
                "--target-version" => {
                    let target_version = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("the value of `--target-version` is not passed")
                        })
                        .parse::<PythonVersion>()
                        .expect("the value of `--target-version` is not a valid Python version");
                    let version = supported_version(Some(target_version), "--target-version");
                    cfg.target_version = Some(version);
                }
                "--transpile-target" | "--target" => {
                    let transpile_target = args
                        .next()
                        .unwrap_or_else(|| {
                            missing_value("the value of `--transpile-target` is not passed")
                        })
                        .into_boxed_str();
                    cfg.transpile_target = Some(TranspileTarget::from(&transpile_target[..]));
                }
                "-v" | "--verbose" => {
                    cfg.verbose = args
                        .next()
                        .unwrap_or_else(|| missing_value("the value of `--verbose` is not passed"))
                        .parse::<u8>()
                        .expect("the value of `--verbose` is not a number");
                }
                "-V" | "--version" => {
                    println!("Erg {}", env!("CARGO_PKG_VERSION"));
                    process::exit(0);
                }
                "--build-features" => {
                    #[cfg(feature = "debug")]
                    print!("debug ");
                    #[cfg(feature = "backtrace")]
                    println!("backtrace");
                    #[cfg(feature = "els")]
                    print!("els ");
                    #[cfg(feature = "py_compat")]
                    print!("py_compat ");
                    #[cfg(feature = "japanese")]
                    print!("japanese ");
                    #[cfg(feature = "simplified_chinese")]
                    print!("simplified_chinese ");
                    #[cfg(feature = "traditional_chinese")]
                    print!("traditional_chinese ");
                    #[cfg(feature = "unicode")]
                    print!("unicode ");
                    #[cfg(feature = "pretty")]
                    print!("pretty ");
                    #[cfg(feature = "large_thread")]
                    print!("large_thread");
                    #[cfg(feature = "no_std")]
                    println!("no_std");
                    #[cfg(feature = "full-repl")]
                    println!("full-repl");
                    #[cfg(feature = "experimental")]
                    println!("experimental");
                    #[cfg(feature = "pylib")]
                    println!("pylib");
                    #[cfg(feature = "log-level-error")]
                    println!("log-level-error");
                    #[cfg(feature = "parallel")]
                    println!("parallel");
                    println!();
                    process::exit(0);
                }
                other if other.starts_with('-') => {
                    if let Some(option) = get_similar_name(OPTIONS.iter().copied(), other) {
                        eprintln!("invalid option: {other} (did you mean `{option}`?)");
                    } else {
                        eprintln!("invalid option: {other}");
                    }
                    eprintln!(
                        "
USAGE:
    erg [OPTIONS] [SUBCOMMAND] [ARGS]...

    For more information try `erg --help`"
                    );
                    process::exit(2);
                }
                _ => {
                    if let Ok(mode) = ErgMode::from_str(&arg) {
                        cfg.mode = mode;
                        if cfg.mode == ErgMode::Pack {
                            for arg in args {
                                runtime_args.push(Box::leak(arg.into_boxed_str()));
                            }
                            break;
                        }
                    } else {
                        let path = PathBuf::from_str(&arg)
                            .unwrap_or_else(|_| panic!("invalid file path: {arg}"));
                        let path = normalize_path(path);
                        cfg.input = Input::file(path);
                        match args.next().as_ref().map(|s| &s[..]) {
                            Some("--") => {
                                for arg in args {
                                    runtime_args.push(Box::leak(arg.into_boxed_str()));
                                }
                            }
                            Some(some) => {
                                println!("invalid argument: {some}");
                                println!(
                                    "Do not pass options after the file path. If you want to pass runtime arguments, use `--` before them."
                                );
                                process::exit(1);
                            }
                            _ => {}
                        }
                        break;
                    }
                }
            }
        }
        if cfg.input.is_repl() && cfg.mode != ErgMode::LanguageServer {
            let is_stdin_piped = !stdin().is_terminal();
            let input = if is_stdin_piped {
                let mut buffer = String::new();
                stdin().read_to_string(&mut buffer).unwrap();
                Input::pipe(buffer)
            } else {
                Input::repl()
            };
            cfg.input = input;
        }
        cfg.runtime_args = ArcArray::from(runtime_args);
        cfg.packages = ArcArray::from(packages);
        cfg.fmt.exclude = ArcArray::from(excludes);
        cfg
    }
}

/// Parses the `usize` value of an option, rejecting anything below `min`.
///
/// The version an option selects, if Erg supports it. Bytecode for one version
/// crashes another, so there is no guessing here.
fn supported_version(version: Option<PythonVersion>, name: &str) -> PythonVersion {
    match version {
        Some(version) if version.is_supported() => version,
        Some(version) => {
            eprintln!(
                "`{name}` selects Python {version}, which is not supported (supported: {})",
                PythonVersion::supported_range()
            );
            process::exit(2);
        }
        None => {
            eprintln!(
                "`{name}` does not select a supported Python (supported: {})",
                PythonVersion::supported_range()
            );
            process::exit(2);
        }
    }
}

/// Exits the way an unknown option does. A mistyped flag is a user error, and
/// a Rust panic with a backtrace note is not how to report one.
///
/// The minimum is there for `--indent 0`, which flattens every block. The
/// formatter's verification then refuses the result, so the user was told
/// "formatting would change the program" -- the message that means the
/// formatter has a bug -- rather than that the flag makes no sense.
fn parse_usize(arg: Option<String>, name: &str, min: usize) -> usize {
    let Some(value) = arg else {
        eprintln!("the value of `{name}` is not passed");
        process::exit(2);
    };
    match value.parse::<usize>() {
        Ok(parsed) if parsed >= min => parsed,
        Ok(_) => {
            eprintln!("the value of `{name}` must be at least {min}");
            process::exit(2);
        }
        Err(_) => {
            eprintln!("the value of `{name}` must be a number, got `{value}`");
            process::exit(2);
        }
    }
}

/// An option at the end of the command line, without its value: an error of the
/// user, to be reported like the others and not a panic.
fn missing_value<T>(msg: &str) -> T {
    eprintln!("{msg}");
    process::exit(2)
}

#[cfg(test)]
mod tests {
    use super::ErgMode;

    /// Every name `erg --help` prints has to be one `--mode` accepts. `exec`
    /// was advertised in two places and accepted in neither -- it fell through
    /// to being read as a file path, so `erg exec foo.er` reported `foo.er` as
    /// an invalid argument.
    #[test]
    fn every_advertised_subcommand_is_accepted() {
        for name in [
            "lex",
            "parse",
            "desugar",
            "typecheck",
            "lower",
            "tc",
            "check",
            "fullcheck",
            "compile",
            "transpile",
            "run",
            "exec",
            "execute",
            "server",
            "language-server",
            "lint",
            "read",
            "dis",
            "pack",
            "pydecl",
            "fmt",
        ] {
            assert!(
                ErgMode::try_from(name).is_ok(),
                "`{name}` is documented but not accepted"
            );
        }
    }
}
