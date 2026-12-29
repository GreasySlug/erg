use std::ffi::OsStr;
use std::fmt;
use std::fs::{File, metadata, remove_file};
use std::io::{BufRead, BufReader, Write, stdout};
use std::marker::PhantomData;
use std::option::Option;
use std::path::Path;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, SystemTime};

use erg_common::config::ErgMode;

use erg_common::config::ErgConfig;
use erg_common::consts::{ELS, ERG_MODE, PARALLEL, PYTHON_MODE};
use erg_common::debug_power_assert;
use erg_common::dict::Dict;
use erg_common::env::is_std_decl_path;
use erg_common::error::MultiErrorDisplay;
use erg_common::io::Input;
#[allow(unused)]
use erg_common::log;
use erg_common::pathutil::{NormalizedPathBuf, mod_name, project_entry_dir_of};
use erg_common::set::Set;
use erg_common::spawn::spawn_new_thread;
use erg_common::str::Str;
use erg_common::traits::{ExitStatus, New, Runnable, Stream};

use erg_common::vfs::VFS;
use erg_parser::ast::{
    AST, ClassAttr, Expr, InlineModule, Module, Record, RecordAttrOrIdent, VarName,
};
use erg_parser::build_ast::{ASTBuildable, ASTBuilder as DefaultASTBuilder};
use erg_parser::parse::SimpleParser;

use crate::GenericHIRBuilder;
use crate::artifact::{
    BuildRunnable, Buildable, CompleteArtifact, ErrorArtifact, IncompleteArtifact,
};
use crate::context::{Context, ContextProvider, ModuleContext};
use crate::error::{CompileError, CompileErrors};
use crate::lower::GenericASTLowerer;
use crate::module::{ModuleGraph, SharedCompilerResource};
use crate::ty::ValueObj;
use crate::varinfo::VarInfo;

/// Preprocess `.pyi` (Python type stub) source text to Erg-compatible syntax.
///
/// Converts Python stub syntax to type ascriptions that the Erg parser can handle:
/// - `def func(a: int, b: int = ...) -> int: ...` → `func: (a: Int, b := Int) -> Int`
/// - `x: int = ...` → `x: Int`
/// - `class C: ...` → `C: Obj` (the body is not read)
/// - Removes comments, `import`, `from ... import`, `@decorator`, `...`, `pass`
///
/// Types which cannot be written are `Obj`, the first declaration of a name wins
/// (`@overload`, `if sys.version_info`), and a declaration the Erg parser rejects
/// declares the name as `Obj`, so that one line cannot lose the whole module.
/// Each declaration is on the line on which it starts in the stub.
fn preprocess_pyi(src: &str) -> String {
    let mut result = String::with_capacity(src.len());
    let mut declared = Set::new();
    // the indentation of the `class` or `def` whose body is being skipped
    let mut skipped: Option<usize> = None;
    for (line, nlines) in pyi_logical_lines(src) {
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start().len();
        if skipped.is_some_and(|skipped| indent > skipped) {
            result.push_str(&"\n".repeat(nlines));
            continue;
        }
        if !trimmed.is_empty() {
            skipped = None;
        }
        let decl = if let Some(rest) = trimmed.strip_prefix("class ") {
            skipped = Some(indent);
            let name = rest.split(['(', '[', ':']).next().unwrap_or("").trim();
            Some((name, "Obj".to_string()))
        } else if let Some(rest) = trimmed.strip_prefix("def ") {
            skipped = Some(indent);
            pyi_func(rest, false)
        } else if let Some(rest) = trimmed.strip_prefix("async def ") {
            skipped = Some(indent);
            pyi_func(rest, true)
        } else {
            pyi_var(trimmed)
        };
        if let Some((name, typ)) = decl
            && is_py_identifier(name)
            && !declared.contains(name)
        {
            let full = format!("{name}: {typ}");
            let fallback = format!("{name}: Obj");
            if let Some(decl) = [full, fallback]
                .into_iter()
                .find(|decl| SimpleParser::parse(decl.clone()).is_ok())
            {
                declared.insert(name.to_string());
                result.push_str(&decl);
            }
        }
        result.push_str(&"\n".repeat(nlines));
    }
    result
}

/// Join the lines of brackets, strings and backslashes, and remove comments.
/// Returns each logical line with the number of lines it takes in the source.
fn pyi_logical_lines(src: &str) -> Vec<(String, usize)> {
    let mut lines = vec![];
    let mut line = String::new();
    let mut nlines = 1;
    let mut depth = 0usize;
    // the quote and its length (1 or 3) of the string being read
    let mut quote: Option<(char, usize)> = None;
    let mut chars = src.chars().filter(|&c| c != '\r').peekable();
    while let Some(c) = chars.next() {
        if let Some((q, len)) = quote {
            if c == '\n' {
                nlines += 1;
                line.push(' ');
                // an unterminated string ends with its line
                if len == 1 {
                    quote = None;
                }
                continue;
            }
            line.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    nlines += usize::from(next == '\n');
                    line.push(if next == '\n' { ' ' } else { next });
                }
            } else if c == q {
                let mut closed = 1;
                while closed < len && chars.peek() == Some(&q) {
                    line.extend(chars.next());
                    closed += 1;
                }
                if closed == len {
                    quote = None;
                }
            }
            continue;
        }
        match c {
            '#' => while chars.next_if(|&c| c != '\n').is_some() {},
            '"' | '\'' => {
                line.push(c);
                let mut n = 1;
                while n < 3 && chars.peek() == Some(&c) {
                    line.extend(chars.next());
                    n += 1;
                }
                // `n == 2` is an empty string
                if n != 2 {
                    quote = Some((c, n));
                }
            }
            '\\' if chars.peek() == Some(&'\n') => {
                chars.next();
                nlines += 1;
                line.push(' ');
            }
            '\n' if depth > 0 => {
                nlines += 1;
                line.push(' ');
            }
            '\n' => {
                lines.push((std::mem::take(&mut line), nlines));
                nlines = 1;
            }
            _ => {
                if matches!(c, '(' | '[' | '{') {
                    depth += 1;
                } else if matches!(c, ')' | ']' | '}') {
                    depth = depth.saturating_sub(1);
                }
                line.push(c);
            }
        }
    }
    if !line.is_empty() {
        lines.push((line, nlines));
    }
    lines
}

/// Split at the `delim`s which are not in brackets or strings.
fn split_top_level(s: &str, delim: char) -> Vec<&str> {
    let mut parts = vec![];
    let mut start = 0;
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            // `delim` may be the closing bracket of what was opened before `s`
            _ if c == delim && depth == 0 => {
                parts.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            '"' | '\'' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

fn is_py_identifier(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// `x: int = ...` → (`x`, `Int`)
fn pyi_var(line: &str) -> Option<(&str, String)> {
    let (name, rest) = line.split_once(':')?;
    let typ = split_top_level(rest, '=')[0].trim();
    if typ.is_empty() {
        return None;
    }
    Some((name.trim_end(), pyi_type(typ, 0)))
}

/// `f(a: int, *, b: str = "") -> None: ...` → (`f`, `(a: Int, b := Str) -> NoneType`)
fn pyi_func(rest: &str, is_async: bool) -> Option<(&str, String)> {
    let paren = rest.find('(')?;
    // `def f[T](...)`
    let name = rest[..paren].split('[').next().unwrap_or("").trim();
    let after = &rest[paren + 1..];
    let params = split_top_level(after, ')')[0];
    let tail = after.get(params.len() + 1..).unwrap_or("");
    let ret = match split_top_level(tail, ':')[0].trim().strip_prefix("->") {
        _ if is_async => "Obj".to_string(),
        Some(ret) => pyi_type(ret.trim(), 0),
        None => "NoneType".to_string(),
    };
    let mut decls = vec![];
    // after a default or `*`, every parameter is declared as optional
    let mut optional = false;
    for param in split_top_level(params, ',') {
        let param = param.trim();
        if param.is_empty() || param == "/" {
            continue;
        }
        if param == "*" {
            optional = true;
            continue;
        }
        let parts = split_top_level(param, '=');
        let has_default = parts.len() > 1;
        let (param, typ) = match parts[0].split_once(':') {
            Some((param, typ)) => (param.trim(), pyi_type(typ.trim(), 0)),
            None => (parts[0].trim(), "Obj".to_string()),
        };
        // a float literal of Erg is a `Ratio`, which Python takes where it takes a `float`
        let typ = typ
            .split(" or ")
            .map(|t| if t == "Float" { "Ratio or Float" } else { t })
            .collect::<Vec<_>>()
            .join(" or ");
        if let Some(kwargs) = param.strip_prefix("**") {
            decls.push(format!("**{kwargs}: {typ}"));
        } else if let Some(args) = param.strip_prefix('*') {
            optional = true;
            decls.push(format!("*{args}: {typ}"));
        } else {
            optional |= has_default;
            let op = if optional { " :=" } else { ":" };
            decls.push(format!("{param}{op} {typ}"));
        }
    }
    Some((name, format!("({}) -> {ret}", decls.join(", "))))
}

/// The Erg type for a Python annotation. `Obj` if there is none to write.
fn pyi_type(ann: &str, depth: usize) -> String {
    const OBJ: &str = "Obj";
    let ann = ann.trim();
    if depth > 8 {
        return OBJ.to_string();
    }
    // forward reference: `"int"`
    for quote in ['"', '\''] {
        if let Some(inner) = ann
            .strip_prefix(quote)
            .and_then(|s| s.strip_suffix(quote))
            .filter(|s| !s.contains(quote))
        {
            return pyi_type(inner, depth + 1);
        }
    }
    let union = |types: Vec<&str>| {
        let types = types
            .into_iter()
            .map(|t| pyi_type(t, depth + 1))
            .collect::<Vec<_>>();
        if types.iter().any(|t| t == OBJ) {
            OBJ.to_string()
        } else {
            types.join(" or ")
        }
    };
    let alternatives = split_top_level(ann, '|');
    if alternatives.len() > 1 {
        return union(alternatives);
    }
    let (head, args) = match ann.split_once('[') {
        Some((head, args)) => {
            let Some(args) = args.strip_suffix(']') else {
                return OBJ.to_string();
            };
            let args = split_top_level(args, ',')
                .into_iter()
                .map(str::trim)
                .filter(|arg| !arg.is_empty())
                .collect();
            (head.trim(), args)
        }
        None => (ann, vec![]),
    };
    let head = head
        .strip_prefix("typing.")
        .or_else(|| head.strip_prefix("builtins."))
        .unwrap_or(head);
    let arg = |i: usize| pyi_type(args.get(i).copied().unwrap_or(OBJ), depth + 1);
    match head {
        "int" => "Int".into(),
        "float" => "Float".into(),
        "bool" => "Bool".into(),
        "str" => "Str".into(),
        "bytes" => "Bytes".into(),
        "complex" => "Complex".into(),
        "None" => "NoneType".into(),
        "Optional" if args.len() == 1 => union(vec![args[0], "None"]),
        "Union" if !args.is_empty() => union(args),
        "list" | "List" => format!("[{}; _]", arg(0)),
        "dict" | "Dict" if args.len() == 2 => format!("{{{}: {}}}", arg(0), arg(1)),
        "dict" | "Dict" => "{Obj: Obj}".into(),
        "set" | "Set" => format!("Set({}, _)", arg(0)),
        "tuple" | "Tuple" if args.len() == 2 && args[1] == "..." => {
            format!("HomogenousTuple({})", arg(0))
        }
        "tuple" | "Tuple" if args.len() == 1 => format!("({},)", arg(0)),
        "tuple" | "Tuple" if args.len() > 1 => {
            let elems = (0..args.len()).map(arg).collect::<Vec<_>>();
            format!("({})", elems.join(", "))
        }
        "Callable" => "GenericCallable".into(),
        _ => OBJ.to_string(),
    }
}

/// Convert `.pyi` source to Erg declarations. Uses the full converter
/// (`erg_pydecl`, a real Python parser) when the `pydecl` feature is
/// enabled, falling back to the line-based `preprocess_pyi` if the
/// conversion fails or the feature is off.
fn convert_pyi(src: &str) -> String {
    #[cfg(feature = "pydecl")]
    if let Ok(decl) = erg_pydecl::convert_pyi_to_decl(src) {
        return decl;
    }
    preprocess_pyi(src)
}

/// Convert annotated `.py` source to Erg declarations (`decls_from_py`).
/// Returns an empty declaration set when the module cannot be converted
/// (dynamic exports, parse error, or the `pydecl` feature is off): the
/// resulting empty module context preserves the untyped-pyimport behavior
/// (every attribute resolves to `Obj`).
fn convert_py(src: &str) -> String {
    #[cfg(feature = "pydecl")]
    if let Ok(decl) = erg_pydecl::convert_py_to_decl(src) {
        return decl;
    }
    #[cfg(not(feature = "pydecl"))]
    let _ = src;
    String::new()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckStatus {
    Succeed,
    Failed,
    Ongoing,
}

impl fmt::Display for CheckStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CheckStatus::Succeed => write!(f, "succeed"),
            CheckStatus::Failed => write!(f, "failed"),
            CheckStatus::Ongoing => write!(f, "ongoing"),
        }
    }
}

impl std::str::FromStr for CheckStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "succeed" => Ok(CheckStatus::Succeed),
            "failed" => Ok(CheckStatus::Failed),
            "ongoing" => Ok(CheckStatus::Ongoing),
            _ => Err(format!("invalid status: {s}")),
        }
    }
}

impl CheckStatus {
    pub const fn is_succeed(&self) -> bool {
        matches!(self, CheckStatus::Succeed)
    }
}

/// format:
/// ```python
/// #[pylyzer] succeed foo.py 1234567890
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PylyzerStatus {
    pub status: CheckStatus,
    pub file: PathBuf,
    pub timestamp: SystemTime,
    pub hash: u64,
}

impl fmt::Display for PylyzerStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "##[pylyzer] {} {} {} {}",
            self.status,
            self.file.display(),
            self.timestamp
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            self.hash,
        )
    }
}

impl std::str::FromStr for PylyzerStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut iter = s.split_whitespace();
        let pylyzer = iter.next().ok_or("no pylyzer")?;
        if pylyzer != "##[pylyzer]" {
            return Err("not pylyzer".to_string());
        }
        let status = iter.next().ok_or("no succeed")?;
        let status = status.parse()?;
        let file = iter.next().ok_or("no file")?;
        let file = PathBuf::from(file);
        let timestamp = iter.next().ok_or("no timestamp")?;
        let timestamp = SystemTime::UNIX_EPOCH
            .checked_add(std::time::Duration::from_secs(
                timestamp
                    .parse()
                    .map_err(|e| format!("timestamp parse error: {e}"))?,
            ))
            .ok_or("timestamp overflow")?;
        let hash = iter.next().ok_or("no hash")?;
        let hash = hash.parse().map_err(|e| format!("hash parse error: {e}"))?;
        Ok(PylyzerStatus {
            status,
            file,
            timestamp,
            hash,
        })
    }
}

enum Availability {
    Available,
    InProgress,
    NotFound,
    Unreadable,
    OutOfDate,
}

use Availability::*;

#[derive(Debug)]
pub struct ResolveError {
    path: NormalizedPathBuf,
    _submod_input: Input,
}

pub type ResolveResult<T> = Result<T, Vec<ResolveError>>;

#[derive(Debug, Clone)]
pub struct ASTEntry {
    name: Str,
    ast: AST,
}

impl ASTEntry {
    pub const fn new(name: Str, ast: AST) -> Self {
        Self { name, ast }
    }
}

/// Resolve dependencies and build a package.
/// This object should be a singleton.
///
/// Invariant condition: `build_module` must be idempotent.
/// That is, the only thing that may differ as a result of analyzing the same package is the elapsed time.
#[derive(Debug)]
pub struct GenericPackageBuilder<
    ASTBuilder: ASTBuildable = DefaultASTBuilder,
    HIRBuilder: Buildable = GenericHIRBuilder,
> {
    cfg: ErgConfig,
    shared: SharedCompilerResource,
    pub(crate) main_builder: HIRBuilder,
    cyclic: Vec<NormalizedPathBuf>,
    // key: inlined module, value: inliner module (child)
    inlines: Dict<NormalizedPathBuf, NormalizedPathBuf>,
    asts: Dict<NormalizedPathBuf, ASTEntry>,
    parse_errors: ErrorArtifact,
    _parser: PhantomData<fn() -> ASTBuilder>,
}

pub type PackageBuilder = GenericPackageBuilder<DefaultASTBuilder, GenericHIRBuilder>;
pub type PackageTypeChecker =
    GenericPackageBuilder<DefaultASTBuilder, GenericASTLowerer<DefaultASTBuilder>>;

impl<ASTBuilder: ASTBuildable, HIRBuilder: Buildable> Default
    for GenericPackageBuilder<ASTBuilder, HIRBuilder>
{
    fn default() -> Self {
        let cfg = ErgConfig::default();
        GenericPackageBuilder::new(cfg.copy(), SharedCompilerResource::new(cfg))
    }
}

impl<A: ASTBuildable, H: BuildRunnable> New for GenericPackageBuilder<A, H> {
    fn new(cfg: ErgConfig) -> Self {
        GenericPackageBuilder::new(cfg.copy(), SharedCompilerResource::new(cfg))
    }
}

impl<ASTBuilder: ASTBuildable, HIRBuilder: BuildRunnable> Runnable
    for GenericPackageBuilder<ASTBuilder, HIRBuilder>
{
    type Err = CompileError;
    type Errs = CompileErrors;
    const NAME: &'static str = "Erg package builder";

    #[inline]
    fn cfg(&self) -> &ErgConfig {
        self.main_builder.cfg()
    }
    #[inline]
    fn cfg_mut(&mut self) -> &mut ErgConfig {
        self.main_builder.cfg_mut()
    }

    #[inline]
    fn finish(&mut self) {
        self.main_builder.finish();
    }

    fn initialize(&mut self) {
        self.main_builder.initialize();
    }

    fn clear(&mut self) {
        self.finalize();
        self.main_builder.clear();
        // don't initialize the ownership checker
    }

    fn set_input(&mut self, input: Input) {
        self.cfg.input = input;
        self.main_builder.set_input(self.cfg.input.clone());
    }

    fn exec(&mut self) -> Result<ExitStatus, Self::Errs> {
        let src = self.cfg_mut().input.read();
        let artifact = self
            .build(src, self.cfg.input.mode())
            .map_err(|arti| arti.errors)?;
        artifact.warns.write_all_stderr();
        println!("{}", artifact.object);
        Ok(ExitStatus::compile_passed(artifact.warns.len()))
    }

    fn eval(&mut self, src: String) -> Result<String, Self::Errs> {
        let artifact = self.build(src, "eval").map_err(|arti| arti.errors)?;
        artifact.warns.write_all_stderr();
        Ok(artifact.object.to_string())
    }
}

impl<ASTBuilder: ASTBuildable, HIRBuilder: Buildable> Buildable
    for GenericPackageBuilder<ASTBuilder, HIRBuilder>
{
    fn inherit(cfg: ErgConfig, shared: SharedCompilerResource) -> Self {
        let mod_name = Str::from(cfg.input.file_stem());
        Self::new_with_cache(cfg, mod_name, shared)
    }
    fn inherit_with_name(cfg: ErgConfig, mod_name: Str, shared: SharedCompilerResource) -> Self {
        Self::new_with_cache(cfg, mod_name, shared)
    }
    fn build(&mut self, src: String, mode: &str) -> Result<CompleteArtifact, IncompleteArtifact> {
        self.build(src, mode)
    }
    fn build_from_ast(
        &mut self,
        ast: AST,
        mode: &str,
    ) -> Result<CompleteArtifact, IncompleteArtifact> {
        self.build_root(ast, mode)
    }
    fn pop_context(&mut self) -> Option<ModuleContext> {
        self.main_builder.pop_context()
    }
    fn get_context(&self) -> Option<&ModuleContext> {
        self.main_builder.get_context()
    }
}

impl<ASTBuilder: ASTBuildable + 'static, HIRBuilder: BuildRunnable + 'static> BuildRunnable
    for GenericPackageBuilder<ASTBuilder, HIRBuilder>
{
}

impl<ASTBuilder: ASTBuildable, HIRBuilder: Buildable + ContextProvider> ContextProvider
    for GenericPackageBuilder<ASTBuilder, HIRBuilder>
{
    fn dir(&self) -> Dict<&VarName, &VarInfo> {
        self.main_builder.dir()
    }

    fn get_receiver_ctx(&self, receiver_name: &str) -> Option<&Context> {
        self.main_builder.get_receiver_ctx(receiver_name)
    }

    fn get_var_info(&self, name: &str) -> Option<(&VarName, &VarInfo)> {
        self.main_builder.get_var_info(name)
    }
}

impl<ASTBuilder: ASTBuildable, HIRBuilder: Buildable>
    GenericPackageBuilder<ASTBuilder, HIRBuilder>
{
    pub fn new(cfg: ErgConfig, shared: SharedCompilerResource) -> Self {
        Self::new_with_cache(cfg, "<module>".into(), shared)
    }

    /// For batch compilation mode, `mod_name` of the entry point must be `<module>`.
    ///
    /// For ELS mode, `mod_name` must be the file name of the entry point.
    pub fn new_with_cache(cfg: ErgConfig, mod_name: Str, shared: SharedCompilerResource) -> Self {
        Self {
            cfg: cfg.copy(),
            shared: shared.clone(),
            main_builder: HIRBuilder::inherit_with_name(cfg, mod_name, shared),
            cyclic: vec![],
            inlines: Dict::new(),
            asts: Dict::new(),
            parse_errors: ErrorArtifact::new(CompileErrors::empty(), CompileErrors::empty()),
            _parser: PhantomData,
        }
    }

    pub fn shared(&self) -> &SharedCompilerResource {
        &self.shared
    }

    pub fn finalize(&mut self) {
        self.cyclic.clear();
        self.inlines.clear();
        self.asts.clear();
        self.parse_errors.clear();
    }

    pub fn build(
        &mut self,
        src: String,
        mode: &str,
    ) -> Result<CompleteArtifact, IncompleteArtifact> {
        let mut ast_builder = ASTBuilder::new(self.cfg.copy());
        let ast = match ast_builder.build_ast(src) {
            Ok(art) => art.ast,
            // continue analysis if ELS mode
            Err(iart) if self.cfg.mode == ErgMode::LanguageServer => {
                if let Some(ast) = iart.ast {
                    self.shared.warns.extend(iart.warns.into());
                    self.shared.errors.extend(iart.errors.into());
                    ast
                } else {
                    self.finalize();
                    return Err(IncompleteArtifact::new(
                        None,
                        iart.errors.into(),
                        iart.warns.into(),
                    ));
                }
            }
            Err(iart) => {
                self.finalize();
                return Err(IncompleteArtifact::new(
                    None,
                    iart.errors.into(),
                    iart.warns.into(),
                ));
            }
        };
        self.build_root(ast, mode)
    }

    pub fn build_module(&mut self) -> Result<CompleteArtifact, IncompleteArtifact> {
        let mut ast_builder = ASTBuilder::new(self.cfg.copy());
        let ast = match ast_builder.build_ast(self.cfg.input.read()) {
            Ok(art) => art.ast,
            Err(iart) if self.cfg.mode == ErgMode::LanguageServer => {
                if let Some(ast) = iart.ast {
                    self.shared.warns.extend(iart.warns.into());
                    self.shared.errors.extend(iart.errors.into());
                    ast
                } else {
                    self.finalize();
                    return Err(IncompleteArtifact::new(
                        None,
                        iart.errors.into(),
                        iart.warns.into(),
                    ));
                }
            }
            Err(iart) => {
                self.finalize();
                return Err(IncompleteArtifact::new(
                    None,
                    iart.errors.into(),
                    iart.warns.into(),
                ));
            }
        };
        self.build_root(ast, self.cfg.input.mode())
    }

    pub fn build_root(
        &mut self,
        mut ast: AST,
        mode: &str,
    ) -> Result<CompleteArtifact, IncompleteArtifact> {
        let cfg = self.cfg.copy();
        log!(info "Start dependency resolution process");
        // The language server has no main module, and its paths are absolute
        if self.cfg.mode != ErgMode::LanguageServer {
            self.shared.names.set_main(self.cfg.input.path());
        }
        let res = self.resolve(&mut ast, &cfg);
        // The language server keeps the graph from one check to the next. If `a` and `b`
        // import each other and `a` was checked first, the graph says that `a` depends on
        // `b` when `b` is checked, and `b`'s import of `a` is found to close the cycle
        // here, at the root. `a` is taken from the cache then.
        debug_assert!(
            res.is_ok() || self.cfg.mode == ErgMode::LanguageServer,
            "{:?}",
            res.unwrap_err()
        );
        log!(info "Dependency resolution process completed");
        log!("graph:\n{}", self.shared.graph.display());
        self.shared.errors.extend(self.parse_errors.errors.flush());
        self.shared.warns.extend(self.parse_errors.warns.flush());
        self.execute(ast, mode)
    }

    /// Analyze ASTs and make the dependencies graph.
    /// If circular dependencies are found, inline submodules to eliminate the circularity.
    fn resolve(&mut self, ast: &mut AST, cfg: &ErgConfig) -> ResolveResult<()> {
        let mut errs = vec![];
        for chunk in ast.module.iter_mut() {
            if let Err(err) = self.check_import(chunk, cfg) {
                errs.extend(err);
            }
        }
        if errs.is_empty() { Ok(()) } else { Err(errs) }
    }

    fn check_import(&mut self, expr: &mut Expr, cfg: &ErgConfig) -> ResolveResult<()> {
        let mut errs = vec![];
        match expr {
            Expr::Call(call) => {
                for pos in call.args.pos_args.iter_mut() {
                    if let Err(err) = self.check_import(&mut pos.expr, cfg) {
                        errs.extend(err);
                    }
                }
                if let Some(var) = call.args.var_args.as_mut()
                    && let Err(err) = self.check_import(&mut var.expr, cfg)
                {
                    errs.extend(err);
                }
                for kw in call.args.kw_args.iter_mut() {
                    if let Err(err) = self.check_import(&mut kw.expr, cfg) {
                        errs.extend(err);
                    }
                }
                if let Some(kw_var) = call.args.kw_var_args.as_mut()
                    && let Err(err) = self.check_import(&mut kw_var.expr, cfg)
                {
                    errs.extend(err);
                }
                if call.additional_operation().is_some_and(|op| op.is_import())
                    && let Err(err) = self.register(expr, cfg)
                {
                    errs.extend(err);
                }
            }
            Expr::Def(def) => {
                for expr in def.body.block.iter_mut() {
                    if let Err(err) = self.check_import(expr, cfg) {
                        errs.extend(err);
                    }
                }
            }
            Expr::ClassDef(class_def) => {
                for expr in class_def.def.body.block.iter_mut() {
                    if let Err(err) = self.check_import(expr, cfg) {
                        errs.extend(err);
                    }
                }
                for methods in class_def.methods_list.iter_mut() {
                    for attr in methods.attrs.iter_mut() {
                        if let ClassAttr::Def(def) = attr {
                            for chunk in def.body.block.iter_mut() {
                                if let Err(err) = self.check_import(chunk, cfg) {
                                    errs.extend(err);
                                }
                            }
                        }
                    }
                }
            }
            Expr::Methods(methods) => {
                for attr in methods.attrs.iter_mut() {
                    if let ClassAttr::Def(def) = attr {
                        for chunk in def.body.block.iter_mut() {
                            if let Err(err) = self.check_import(chunk, cfg) {
                                errs.extend(err);
                            }
                        }
                    }
                }
            }
            Expr::PatchDef(patch_def) => {
                for expr in patch_def.def.body.block.iter_mut() {
                    if let Err(err) = self.check_import(expr, cfg) {
                        errs.extend(err);
                    }
                }
                for methods in patch_def.methods_list.iter_mut() {
                    for attr in methods.attrs.iter_mut() {
                        if let ClassAttr::Def(def) = attr {
                            for chunk in def.body.block.iter_mut() {
                                if let Err(err) = self.check_import(chunk, cfg) {
                                    errs.extend(err);
                                }
                            }
                        }
                    }
                }
            }
            Expr::Record(Record::Normal(rec)) => {
                for attr in rec.attrs.iter_mut() {
                    for chunk in attr.body.block.iter_mut() {
                        if let Err(err) = self.check_import(chunk, cfg) {
                            errs.extend(err);
                        }
                    }
                }
            }
            Expr::Record(Record::Mixed(rec)) => {
                for attr in rec.attrs.iter_mut() {
                    if let RecordAttrOrIdent::Attr(def) = attr {
                        for chunk in def.body.block.iter_mut() {
                            if let Err(err) = self.check_import(chunk, cfg) {
                                errs.extend(err);
                            }
                        }
                    }
                }
            }
            Expr::Lambda(lambda) => {
                for chunk in lambda.body.iter_mut() {
                    if let Err(err) = self.check_import(chunk, cfg) {
                        errs.extend(err);
                    }
                }
            }
            Expr::Dummy(chunks) => {
                for chunk in chunks.iter_mut() {
                    if let Err(err) = self.check_import(chunk, cfg) {
                        errs.extend(err);
                    }
                }
            }
            Expr::Compound(chunks) => {
                for chunk in chunks.iter_mut() {
                    if let Err(err) = self.check_import(chunk, cfg) {
                        errs.extend(err);
                    }
                }
            }
            _ => {}
        }
        if errs.is_empty() { Ok(()) } else { Err(errs) }
    }

    fn analysis_in_progress(path: &Path) -> bool {
        let Ok(meta) = metadata(path) else {
            return false;
        };
        !is_std_decl_path(path) && meta.len() == 0
    }

    fn availability(path: &Path) -> Availability {
        let Ok(file) = File::open(path) else {
            return Availability::NotFound;
        };
        if is_std_decl_path(path) {
            return Availability::Available;
        }
        let mut line = "".to_string();
        let Ok(_) = BufReader::new(file).read_line(&mut line) else {
            return Availability::Unreadable;
        };
        if line.is_empty() {
            return Availability::InProgress;
        }
        let Ok(status) = line.parse::<PylyzerStatus>() else {
            return Availability::Available;
        };
        let Some(meta) = metadata(&status.file).ok() else {
            return Availability::NotFound;
        };
        let dummy_hash = meta.len();
        if status.hash != dummy_hash {
            Availability::OutOfDate
        } else {
            Availability::Available
        }
    }

    fn try_gen_py_decl_file(&self, __name__: &Str) -> Result<PathBuf, ()> {
        if let Ok(path) = self.cfg.input.resolve_py(Path::new(&__name__[..])) {
            if self.cfg.input.path() == path.as_path() {
                return Ok(path);
            }
            if self.cfg.use_pylyzer {
                let (out, err) = if self.cfg.mode == ErgMode::LanguageServer || self.cfg.quiet_repl
                {
                    (Stdio::null(), Stdio::null())
                } else {
                    (Stdio::inherit(), Stdio::inherit())
                };
                // pylyzer is a static analysis tool for Python (https://github.com/mtshiba/pylyzer).
                // It can convert a Python script to an Erg AST for code analysis.
                // There is also an option to output the analysis result as `d.er`. Use this if the system have pylyzer installed.
                // A type definition file may be generated even if not all type checks succeed.
                if let Ok(status) = Command::new("pylyzer")
                    .arg("--dump-decl")
                    .arg(path.to_str().unwrap_or_default())
                    .stdout(out)
                    .stderr(err)
                    .spawn()
                    .and_then(|mut child| child.wait())
                    && let Some(path) = self
                        .cfg
                        .input
                        .resolve_decl_path(Path::new(&__name__[..]), &self.cfg)
                {
                    let size = metadata(&path).or(Err(()))?.len();
                    // if pylyzer crashed
                    if !status.success() && size == 0 {
                        // The presence of the decl file indicates that the analysis is in progress or completed,
                        // so if pylyzer crashes in the middle of the analysis, delete the file.
                        remove_file(&path).unwrap();
                    } else {
                        return Ok(path);
                    }
                }
            }
            // A module without declarations is still a module (see `parse`): unless it is
            // registered, `resolve_decl_path` answers with the `.py` cached just above and
            // there is no module to look its attributes up in.
            // `./m` is beside the importing module: one found on `sys.path` or in the
            // working directory instead is not what Python will import at run time
            let relative = __name__.starts_with("./") || __name__.starts_with("../");
            if relative
                && self
                    .cfg
                    .input
                    .resolve_local_py(Path::new(&__name__[..]))
                    .is_err()
            {
                return Err(());
            }
            return Ok(path);
        }
        Err(())
    }

    fn register(&mut self, expr: &mut Expr, cfg: &ErgConfig) -> ResolveResult<()> {
        let Expr::Call(call) = expr else {
            unreachable!()
        };
        let Some(Expr::Literal(mod_name)) = call.args.get_left_or_key("Path") else {
            return Ok(());
        };
        let Ok(mod_name) = crate::hir::Literal::try_from(mod_name.token.clone()) else {
            return Ok(());
        };
        let ValueObj::Str(__name__) = &mod_name.value else {
            return Ok(());
        };
        if __name__ == "unsound"
            && call
                .additional_operation()
                .is_some_and(|op| op.is_erg_import())
        {
            if let Some(mod_ctx) = self.get_context() {
                mod_ctx.context.build_module_unsound();
            }
            return Ok(());
        }
        let path = Path::new(&__name__[..]);
        let resolved = if call.additional_operation().unwrap().is_erg_import() {
            cfg.input
                .resolve_real_path(path, cfg)
                .or_else(|| cfg.input.resolve_decl_path(path, cfg))
        } else {
            cfg.input
                .resolve_decl_path(path, cfg)
                .or_else(|| cfg.input.resolve_real_path(path, cfg))
        };
        let resolved = resolved.map(|path| self.shared.names.path_of(path));
        if resolved.is_some() {
            VFS.cache_path(cfg.input.clone(), path.to_path_buf(), resolved.clone());
        }
        let import_path = match resolved {
            Some(path) => path,
            None if ERG_MODE => {
                for _ in 0..600 {
                    if !Self::analysis_in_progress(path) {
                        break;
                    }
                    sleep(Duration::from_millis(100));
                }
                if matches!(Self::availability(path), OutOfDate | NotFound | Unreadable) {
                    if let Ok(path) = self.try_gen_py_decl_file(__name__) {
                        path
                    } else {
                        return Ok(());
                    }
                } else {
                    // error will be reported in `Context::import_erg_mod`
                    return Ok(());
                }
            }
            None => return Ok(()),
        };
        let from_path = NormalizedPathBuf::from(cfg.input.path());
        let import_cfg = cfg.inherit(import_path.clone());
        let import_path = NormalizedPathBuf::from(import_path.clone());
        self.shared.graph.add_node_if_none(&import_path);
        let mod_name = self.name_module(&import_path, __name__);
        // If we import `foo/bar`, we also need to import `foo`
        let first = __name__.split('/').next().unwrap_or_default();
        let root_path = if !first.is_empty() && first != "." && first != &__name__[..] {
            Some(Path::new(first))
        } else {
            None
        };
        let root_import_path = root_path
            .and_then(|path| cfg.input.resolve_path(path, cfg))
            .map(|path| self.shared.names.path_of(path));
        if let Some(root_import_path) = root_import_path.map(NormalizedPathBuf::from)
            && project_entry_dir_of(&root_import_path) != project_entry_dir_of(&from_path)
        {
            let root_import_cfg = cfg.inherit(root_import_path.to_path_buf());
            self.shared.graph.add_node_if_none(&root_import_path);
            let _ = self
                .shared
                .graph
                .inc_ref(&from_path, root_import_path.clone());
            if root_import_path == from_path
                || self.inlines.contains_key(&root_import_path)
                || self.asts.contains_key(&root_import_path)
            {
                // pass
            } else if let Some(mut ast) = self.parse(&root_import_path) {
                let _ = self.resolve(&mut ast, &root_import_cfg);
                let name = self.name_module(&root_import_path, &Str::rc(first));
                let entry = ASTEntry::new(name, ast);
                let prev = self.asts.insert(root_import_path, entry);
                debug_assert!(prev.is_none());
            }
        }
        // root -> a -> b -> a
        // b: submodule
        if let Err(_err) = self.shared.graph.inc_ref(&from_path, import_path.clone()) {
            return Err(vec![ResolveError {
                path: import_path,
                _submod_input: cfg.input.clone(),
            }]);
        }
        if import_path == from_path
            || self.inlines.contains_key(&import_path)
            || self.asts.contains_key(&import_path)
        {
            return Ok(());
        }
        let mut ast = self
            .parse(&import_path)
            .unwrap_or_else(|| AST::new(mod_name.clone(), Module::new(vec![])));
        if let Err(mut errs) = self.resolve(&mut ast, &import_cfg) {
            self.inlines.insert(import_path.clone(), from_path.clone());
            *expr = Expr::InlineModule(InlineModule::new(
                Input::file(import_path.to_path_buf()),
                ast,
                call.clone(),
            ));
            errs.retain(|ResolveError { path, .. }| path != &from_path);
            if errs.is_empty() {
                self.cyclic.push(from_path);
                return Ok(());
            } else {
                return Err(errs);
            }
        }
        let entry = ASTEntry::new(mod_name, ast);
        let prev = self.asts.insert(import_path, entry);
        debug_assert!(prev.is_none());
        Ok(())
    }

    /// The name of the module, for its types too. Declarations of Python modules are named
    /// as Python names them.
    fn name_module(&self, path: &NormalizedPathBuf, imported_as: &Str) -> Str {
        let file = path.to_string_lossy();
        if !file.ends_with(".er") || file.ends_with(".d.er") {
            return imported_as.clone();
        }
        let main_dir = self.cfg.input.dir();
        self.shared.names.register(path, &main_dir, imported_as)
    }

    /// Parse the file and build the AST. It may return `Some()` even if there are errors.
    fn parse(&mut self, import_path: &NormalizedPathBuf) -> Option<AST> {
        let Ok(src) = import_path.try_read() else {
            return None;
        };
        let src = if import_path.extension() == Some(OsStr::new("pyi")) {
            convert_pyi(&src)
        } else if !PYTHON_MODE && import_path.extension() == Some(OsStr::new("py")) {
            // in PYTHON_MODE (pylyzer) the generic parser handles `.py` itself.
            // Python is not to be read as Erg: without `decls_from_py` nothing is declared,
            // and every attribute of the module is `Obj`
            if self.cfg.decls_from_py {
                convert_py(&src)
            } else {
                String::new()
            }
        } else {
            src
        };
        let cfg = self.cfg.inherit(import_path.to_path_buf());
        let result = if import_path.extension() == Some(OsStr::new("er")) {
            let mut ast_builder = DefaultASTBuilder::new(cfg.copy());
            ast_builder.build_ast(src)
        } else {
            let mut ast_builder = ASTBuilder::new(cfg.copy());
            ast_builder.build_ast(src)
        };
        match result {
            Ok(art) => {
                self.parse_errors
                    .warns
                    .extend(CompileErrors::from(art.warns));
                Some(art.ast)
            }
            Err(iart) => {
                self.parse_errors
                    .errors
                    .extend(CompileErrors::from(iart.errors));
                self.parse_errors
                    .warns
                    .extend(CompileErrors::from(iart.warns));
                iart.ast
            }
        }
    }

    /// Launch the analysis processes in order according to the dependency graph.
    fn execute(&mut self, ast: AST, mode: &str) -> Result<CompleteArtifact, IncompleteArtifact> {
        log!(info "Start to spawn dependencies processes");
        let root = NormalizedPathBuf::from(self.cfg.input.path());
        let mut graph = self.shared.graph.clone_inner();
        let deps = self.build_deps_and_module(&root, &mut graph);
        log!(info "All dependencies have started to analyze");
        debug_power_assert!(self.asts.len(), ==, 0);
        if self.cfg.mode != ErgMode::LanguageServer {
            for path in self.shared.graph.ancestors(&root) {
                assert!(
                    self.shared.promises.is_registered(&path),
                    "{path} is not registered"
                );
            }
        }
        self.finalize();
        match self.main_builder.build_from_ast(ast, mode) {
            Ok(artifact) => Ok(CompleteArtifact::new(
                artifact.object.with_dependencies(deps),
                artifact.warns,
            )),
            Err(artifact) => Err(IncompleteArtifact::new(
                artifact.object.map(|hir| hir.with_dependencies(deps)),
                artifact.errors,
                artifact.warns,
            )),
        }
    }

    fn build_deps_and_module(
        &mut self,
        path: &NormalizedPathBuf,
        graph: &mut ModuleGraph,
    ) -> Set<NormalizedPathBuf> {
        let mut deps = Set::new();
        let mut ancestors = graph.ancestors(path).cloned().into_vec();
        let nmods = ancestors.len();
        let pad = nmods.to_string().len();
        let print_progress =
            nmods > 0 && !self.cfg.mode.is_language_server() && self.cfg.verbose >= 2;
        if print_progress && !self.inlines.contains_key(path) {
            let mut out = stdout().lock();
            write!(out, "Checking 0/{nmods}").unwrap();
            out.flush().unwrap();
        }
        while let Some(ancestor) = ancestors.pop() {
            if graph
                .parents(&ancestor)
                .is_none_or(|parents| parents.is_empty())
            {
                graph.remove(&ancestor);
                if let Some(entry) = self.asts.remove(&ancestor) {
                    deps.insert(ancestor.clone());
                    if print_progress {
                        let name = ancestor.file_name().unwrap_or_default().to_string_lossy();
                        let checked = nmods - ancestors.len();
                        let percentage = (checked as f64 / nmods as f64) * 100.0;
                        let spaces = " ".repeat(((100.0 - percentage) / 5.0) as usize);
                        let eqs = "=".repeat((percentage / 5.0) as usize);
                        let mut out = stdout().lock();
                        write!(
                            out,
                            "\rChecking [{eqs}{spaces}] {checked:>pad$}/{nmods}: {name:<30}"
                        )
                        .unwrap();
                        out.flush().unwrap();
                    }
                    self.start_analysis_process(entry.ast, entry.name, ancestor);
                } else {
                    self.build_inlined_module(&ancestor, graph);
                }
            } else {
                ancestors.insert(0, ancestor);
            }
        }
        if print_progress {
            println!();
        }
        deps
    }

    // REVIEW: should return dep files?
    fn build_inlined_module(&mut self, path: &NormalizedPathBuf, graph: &mut ModuleGraph) {
        if self.shared.get_module(path).is_some() {
            // do nothing
        } else if self.shared.promises.is_registered(path) {
            self.shared.promises.wait_until_finished(path);
        } else if let Some(inliner) = self.inlines.get(path).cloned() {
            self.build_deps_and_module(&inliner, graph);
            self.shared.promises.mark_as_joined(path.clone());
        }
        // Otherwise nothing imports the module any more: the graph outlives a check in the
        // language server, and so do the dependencies on a file that has been deleted.
        // If the `import` is still there, lowering reports it.
    }

    fn start_analysis_process(&self, ast: AST, __name__: Str, path: NormalizedPathBuf) {
        if self
            .main_builder
            .get_context()
            .is_some_and(|ctx| ctx.context.mod_registered(&path))
        {
            return;
        }
        // for cache comparing
        let raw_ast = if ELS {
            let mut cfg = self.cfg.inherit(path.to_path_buf());
            let src = cfg.input.read();
            SimpleParser::parse(src.clone())
                .ok()
                .map(|artifact| artifact.ast)
        } else {
            None
        };
        let name = __name__.clone();
        let _path = path.to_path_buf();
        let cfg = self.cfg.inherit(path.to_path_buf());
        let shared = self.shared.inherit(path.clone());
        let mode = if _path.to_string_lossy().ends_with(".d.er")
            || _path.to_string_lossy().ends_with(".pyi")
            || (!PYTHON_MODE && _path.to_string_lossy().ends_with(".py"))
        {
            "declare"
        } else {
            "exec"
        };
        if mode == "declare" {
            self.build_decl_mod(ast, path);
            return;
        }
        let run = move || {
            let mut builder = HIRBuilder::inherit_with_name(cfg, name, shared.clone());
            let cache = if mode == "exec" {
                &shared.mod_cache
            } else {
                &shared.py_mod_cache
            };
            match builder.build_from_ast(ast, mode) {
                Ok(artifact) => {
                    cache.register(
                        _path.clone(),
                        raw_ast,
                        Some(artifact.object),
                        builder.pop_context().unwrap(),
                        CheckStatus::Succeed,
                    );
                    shared.warns.extend(artifact.warns);
                }
                Err(artifact) => {
                    cache.register(
                        _path.clone(),
                        raw_ast,
                        artifact.object,
                        builder.pop_context().unwrap(),
                        CheckStatus::Failed,
                    );
                    shared.warns.extend(artifact.warns);
                    shared.errors.extend(artifact.errors);
                }
            }
        };
        if PARALLEL {
            let handle = spawn_new_thread(run, &__name__);
            self.shared.promises.insert(path, handle);
        } else {
            run();
            self.shared.promises.mark_as_joined(path);
        }
    }

    /// FIXME: bug with inter-process sharing of type variables (pyimport "math")
    fn build_decl_mod(&self, ast: AST, path: NormalizedPathBuf) {
        let py_mod_cache = &self.shared.py_mod_cache;
        let mut cfg = self.cfg.inherit(path.to_path_buf());
        let raw_ast = if ELS {
            let src = cfg.input.read();
            SimpleParser::parse(src.clone())
                .ok()
                .map(|artifact| artifact.ast)
        } else {
            None
        };
        let mut builder = HIRBuilder::inherit_with_name(cfg, mod_name(&path), self.shared.clone());
        match builder.build_from_ast(ast, "declare") {
            Ok(artifact) => {
                let ctx = builder.pop_context().unwrap();
                py_mod_cache.register(
                    path.clone(),
                    raw_ast,
                    Some(artifact.object),
                    ctx,
                    CheckStatus::Succeed,
                );
                self.shared.warns.extend(artifact.warns);
            }
            Err(artifact) => {
                let ctx = builder.pop_context().unwrap();
                py_mod_cache.register(
                    path.clone(),
                    raw_ast,
                    artifact.object,
                    ctx,
                    CheckStatus::Failed,
                );
                self.shared.warns.extend(artifact.warns);
                self.shared.errors.extend(artifact.errors);
            }
        }
        self.shared.promises.mark_as_joined(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_preprocess_pyi_basic() {
        let src = "x: int\ny: str\n";
        assert_eq!(preprocess_pyi(src), "x: Int\ny: Str\n");
    }

    #[test]
    fn test_preprocess_pyi_def_single_line() {
        let src = "def add(a: int, b: int) -> int: ...\n";
        assert_eq!(preprocess_pyi(src), "add: (a: Int, b: Int) -> Int\n");
    }

    #[test]
    fn test_preprocess_pyi_def_none_return() {
        let src = "def do_nothing() -> None: ...\n";
        assert_eq!(preprocess_pyi(src), "do_nothing: () -> NoneType\n");
    }

    #[test]
    fn test_preprocess_pyi_def_no_return() {
        let src = "def side_effect(x: int): ...\n";
        assert_eq!(preprocess_pyi(src), "side_effect: (x: Int) -> NoneType\n");
    }

    #[test]
    fn test_preprocess_pyi_def_multi_line() {
        let src = "def func(\n    a: int,  # ) a comment\n    b: int,\n) -> int: ...\ny: str\n";
        assert_eq!(
            preprocess_pyi(src),
            "func: (a: Int, b: Int) -> Int\n\n\n\ny: Str\n"
        );
    }

    #[test]
    fn test_preprocess_pyi_defaults() {
        let src = "def f(x: int = 1, /, y: str = \"),\", *, z: int): ...\n";
        assert_eq!(
            preprocess_pyi(src),
            "f: (x := Int, y := Str, z := Int) -> NoneType\n"
        );
    }

    #[test]
    fn test_preprocess_pyi_types() {
        let src = "def f() -> tuple[int, int]: ...\ndef g() -> Optional[int]: ...\n\
                   def h(x: \"str\") -> Foo: ... # type: ignore\ny: int | None = ...\n";
        assert_eq!(
            preprocess_pyi(src),
            "f: () -> (Int, Int)\ng: () -> Int or NoneType\n\
             h: (x: Str) -> Obj\ny: Int or NoneType\n"
        );
    }

    #[test]
    fn test_preprocess_pyi_float_param() {
        let src = "def f(x: float, y: Optional[float] = ...) -> float: ...\n";
        assert_eq!(
            preprocess_pyi(src),
            "f: (x: Ratio or Float, y := Ratio or Float or NoneType) -> Float\n"
        );
    }

    #[test]
    fn test_preprocess_pyi_overload() {
        let src = "@overload\ndef f(x: int) -> int: ...\n@overload\ndef f(x: str) -> str: ...\n\
                   async def g() -> int: ...\n";
        assert_eq!(
            preprocess_pyi(src),
            "\nf: (x: Int) -> Int\n\n\ng: () -> Obj\n"
        );
    }

    #[test]
    fn test_preprocess_pyi_invalid_decl() {
        // `do` is a keyword of Erg
        let src = "def f(do: int) -> int: ...\nx: int\n";
        assert_eq!(preprocess_pyi(src), "f: Obj\nx: Int\n");
    }

    #[test]
    fn test_preprocess_pyi_skip_imports() {
        let src = "from typing import (\n    Optional,\n)\nimport os\nx: int\n";
        assert_eq!(preprocess_pyi(src), "\n\n\n\nx: Int\n");
    }

    #[test]
    fn test_preprocess_pyi_skip_class_body() {
        let src = "class Foo:\n    x: int\n    def bar(self) -> int: ...\ny: str\n";
        assert_eq!(preprocess_pyi(src), "Foo: Obj\n\n\ny: Str\n");
    }

    #[test]
    fn test_preprocess_pyi_skip_decorators() {
        let src = "@overload\ndef f(x: int) -> int: ...\n";
        assert_eq!(preprocess_pyi(src), "\nf: (x: Int) -> Int\n");
    }

    #[test]
    fn test_preprocess_pyi_var_with_ellipsis() {
        let src = "VERSION: str = ...\n";
        assert_eq!(preprocess_pyi(src), "VERSION: Str\n");
    }

    #[test]
    fn test_preprocess_pyi_skip_untyped_assignments() {
        let src = "T = TypeVar('T')\n__all__ = ['x']\nx: int\n";
        assert_eq!(preprocess_pyi(src), "\n\nx: Int\n");
    }

    #[test]
    fn test_preprocess_pyi_skip_ellipsis_pass() {
        let src = "\"\"\"doc:\nx: int\n\"\"\"\n...\npass\nx: int\n";
        assert_eq!(preprocess_pyi(src), "\n\n\n\n\nx: Int\n");
    }
}
