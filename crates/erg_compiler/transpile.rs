use std::fmt::Write as _;
use std::fs::{File, create_dir_all};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

use erg_common::Str;
use erg_common::error::{Location, MultiErrorDisplay};
use erg_common::log;
use erg_common::set::Set as HashSet;
use erg_common::traits::{ExitStatus, Locational, New, Runnable, Stream};
use erg_common::{config::ErgConfig, dict};
use erg_common::{config::TranspileTarget, dict::Dict as HashMap};

use erg_parser::ast::{AST, ConstExpr, ParamPattern, TypeSpec, VarName};
use erg_parser::token::TokenKind;

use crate::artifact::{
    BuildRunnable, Buildable, CompleteArtifact, ErrorArtifact, IncompleteArtifact,
};
use crate::build_package::PackageBuilder;
use crate::codegen::{PyCodeGenerator, forget_type_of, loop_body_needs_frame};
use crate::context::{Context, ContextProvider, ModuleContext};
use crate::desugar_hir::HIRDesugarer;
use crate::error::{CompileError, CompileErrors, CompileResult};
use crate::hir::mutable_cast_class;
use crate::hir::{
    Accessor, Args, BinOp, Block, Call, ClassDef, Def, Dict, Expr, GenNew, GuardClause, HIR,
    Identifier, Lambda, List, Literal, NonDefaultParamSignature, Params, PatchDef, ReDef, Record,
    Set, Signature, Tuple, UnaryOp,
};
use crate::link_hir::{
    HIRLinker, IMPORT_LOCAL, IMPORT_MODULE, MAIN_MODULE, RUNTIME_MODULE, SeparateModule,
};
use crate::module::SharedCompilerResource;
use crate::ty::typaram::OpKind;
use crate::ty::value::{GenTypeObj, ValueObj};
use crate::ty::{Field, HasType, Type, VisibilityModifier};
use crate::varinfo::{AbsLocation, VarInfo};

/// patch method -> function
/// patch attr -> variable
fn debind(ident: &Identifier) -> Option<Str> {
    match ident.vi.py_name.as_ref().map(|s| &s[..]) {
        Some(name) if name.starts_with("Function::") => {
            Some(Str::from(name.replace("Function::", "")))
        }
        Some(patch_method) if patch_method.contains("::") || patch_method.contains('.') => {
            Some(Str::rc(patch_method))
        }
        _ => None,
    }
}

fn demangle(name: &str) -> String {
    let mut name = name
        .trim_start_matches("::<module>")
        .replace("::", "__")
        .replace('.', "_")
        .replace('!', "__erg_proc__")
        .replace('$', "__erg_shared__")
        // the module of a patch is a path: `::sub/pat.Rev.twice`
        .replace(['/', '\\', '-', ' '], "_");
    // in the body of a class, `__name` would be `_Class__name`
    if name.starts_with("__") && !name.ends_with("__") {
        name.push_str("__");
    }
    name
}

// TODO:
fn replace_non_symbolic(name: &str) -> String {
    let mut replaced = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '\'' => replaced.push_str("__single_quote__"),
            ' ' => replaced.push_str("__space__"),
            '+' => replaced.push_str("__plus__"),
            '-' => replaced.push_str("__minus__"),
            '*' => replaced.push_str("__star__"),
            '/' => replaced.push_str("__slash__"),
            '%' => replaced.push_str("__percent__"),
            '!' => replaced.push_str("__erg_proc__"),
            '$' => replaced.push_str("erg_shared__"),
            _ => replaced.push(c),
        }
    }
    replaced
}

/// Python's keywords: a name that is one of them gets a `_` so that it can be
/// a parameter (and a keyword argument).
const PY_KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

/// Whether `name` can be a Python identifier as it is.
fn is_py_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
        && !PY_KEYWORDS.contains(&name)
}

/// The Python name of a parameter: its own name, as the bytecode backend spells
/// it, so that a keyword argument and a `**kwargs` key match it; a Python
/// keyword gets a `_`. Used for the definition, the references and the
/// keyword arguments alike.
fn param_name(name: &str) -> String {
    let name = replace_non_symbolic(name);
    if PY_KEYWORDS.contains(&&name[..]) {
        format!("{name}_")
    } else {
        name
    }
}

/// The Python name of a private attribute or method: one name for the whole
/// class (`x__`), where a private variable gets a name per definition
/// (`x_L3_C4`). An attribute is reached through its object, so there is no
/// shadowing to keep apart, and the field assignments of the generated
/// `__init__` know nothing but the field's name.
fn private_attr_name(name: &str) -> String {
    format!("{}__", replace_non_symbolic(name))
}

fn push_indent(code: &mut String, level: usize) {
    for _ in 0..level {
        code.push_str("    ");
    }
}

/// Core runtime modules, in definition order: a module must appear after any
/// module whose classes its own class definitions inherit from
/// (e.g. `_erg_bool` defines `class Bool(Nat)`, so it comes after `_erg_nat`).
/// In dependency order: the modules are inlined into one prelude with their
/// cross-imports stripped, so a module has to come after everything it uses.
/// (`_erg_result` subclasses `_erg_type`'s `MutType`, and listing it first left
/// every transpiled program raising `NameError: name 'MutType' is not defined`.)
const CORE_MODULES: &[(&str, &str)] = &[
    ("_erg_control", include_str!("lib/core/_erg_control.py")),
    ("_erg_type", include_str!("lib/core/_erg_type.py")),
    ("_erg_result", include_str!("lib/core/_erg_result.py")),
    ("_erg_int", include_str!("lib/core/_erg_int.py")),
    ("_erg_nat", include_str!("lib/core/_erg_nat.py")),
    ("_erg_bool", include_str!("lib/core/_erg_bool.py")),
    ("_erg_str", include_str!("lib/core/_erg_str.py")),
    ("_erg_float", include_str!("lib/core/_erg_float.py")),
    ("_erg_ratio", include_str!("lib/core/_erg_ratio.py")),
    ("_erg_range", include_str!("lib/core/_erg_range.py")),
    (
        "_erg_contains_operator",
        include_str!("lib/core/_erg_contains_operator.py"),
    ),
    (
        "_erg_mutate_operator",
        include_str!("lib/core/_erg_mutate_operator.py"),
    ),
    ("_erg_list", include_str!("lib/core/_erg_list.py")),
    ("_erg_dict", include_str!("lib/core/_erg_dict.py")),
    ("_erg_set", include_str!("lib/core/_erg_set.py")),
    ("_erg_bytes", include_str!("lib/core/_erg_bytes.py")),
    (
        "_erg_convertors",
        include_str!("lib/core/_erg_convertors.py"),
    ),
    ("_erg_patch", include_str!("lib/core/_erg_patch.py")),
    ("_erg_import", include_str!("lib/core/_erg_import.py")),
    ("_erg_iterable", include_str!("lib/core/_erg_iterable.py")),
    ("_erg_traits", include_str!("lib/core/_erg_traits.py")),
    (
        "_erg_std_prelude",
        include_str!("lib/core/_erg_std_prelude.py"),
    ),
];

/// Modules required by each feature (transitive closure, in `CORE_MODULES` order)
const RANGE_OPS_MODULES: &[&str] = &[
    "_erg_control",
    "_erg_type",
    "_erg_result",
    "_erg_int",
    "_erg_nat",
    "_erg_str",
    "_erg_range",
];
const CONTAINS_OP_MODULES: &[&str] = &[
    "_erg_type",
    "_erg_result",
    "_erg_range",
    "_erg_contains_operator",
];
const BUILTIN_TYPES_MODULES: &[&str] = &[
    "_erg_control",
    "_erg_type",
    "_erg_result",
    "_erg_int",
    "_erg_nat",
    "_erg_bool",
    "_erg_str",
    "_erg_float",
    "_erg_range",
    "_erg_contains_operator",
    "_erg_list",
    "_erg_dict",
    "_erg_set",
    "_erg_bytes",
];
/// `Ratio` subclasses `Fraction` and lives next to `RatioMut`, which needs `MutType`
const RATIO_MODULES: &[&str] = &["_erg_control", "_erg_type", "_erg_result", "_erg_ratio"];
/// `mutate_operator` builds a `RatioMut`, which needs `MutType`
const MUTATE_OP_MODULES: &[&str] = &[
    "_erg_control",
    "_erg_type",
    "_erg_result",
    "_erg_ratio",
    "_erg_mutate_operator",
];
const CONVERTORS_MODULES: &[&str] = &[
    "_erg_control",
    "_erg_type",
    "_erg_result",
    "_erg_int",
    "_erg_nat",
    "_erg_str",
    "_erg_float",
    "_erg_convertors",
];

/// The core modules are inlined into a single prelude, so their cross-imports
/// must be removed.
/// The core modules are inlined into one prelude, so the imports they make of
/// each other have to go -- a whole statement at a time: a parenthesised import
/// list runs over as many lines as it likes, and dropping only its first line
/// left the rest of the names, and the closing paren, behind.
fn strip_erg_imports(src: &str) -> String {
    let mut stripped = String::with_capacity(src.len());
    let mut unclosed = 0usize;
    for line in src.lines() {
        let opened = line.matches('(').count();
        let closed = line.matches(')').count();
        if unclosed > 0 {
            unclosed = unclosed + opened - closed.min(unclosed + opened);
            continue;
        }
        if line.trim_start().starts_with("from _erg") {
            unclosed = opened - closed.min(opened);
            continue;
        }
        stripped.push_str(line);
        stripped.push('\n');
    }
    stripped
}

fn stripped_module_src(name: &str) -> &'static str {
    static STRIPPED: [OnceLock<String>; CORE_MODULES.len()] =
        [const { OnceLock::new() }; CORE_MODULES.len()];
    let idx = CORE_MODULES
        .iter()
        .position(|(mod_name, _)| *mod_name == name)
        .unwrap_or_else(|| unreachable!("unknown core module: {name}"));
    STRIPPED[idx].get_or_init(|| strip_erg_imports(CORE_MODULES[idx].1))
}

pub enum Enclosure {
    /// ()
    Paren,
    /// []
    Bracket,
    /// {}
    Brace,
    None,
}

impl Enclosure {
    pub const fn open(&self) -> char {
        match self {
            Enclosure::Paren => '(',
            Enclosure::Bracket => '[',
            Enclosure::Brace => '{',
            Enclosure::None => ' ',
        }
    }

    pub const fn close(&self) -> char {
        match self {
            Enclosure::Paren => ')',
            Enclosure::Bracket => ']',
            Enclosure::Brace => '}',
            Enclosure::None => ' ',
        }
    }
}

#[derive(Debug, Clone)]
pub enum LastLineOperation {
    Discard,
    Return,
    StoreTmp(Str),
}

use LastLineOperation::*;

impl LastLineOperation {
    pub const fn is_return(&self) -> bool {
        matches!(self, LastLineOperation::Return)
    }

    pub const fn is_store_tmp(&self) -> bool {
        matches!(self, LastLineOperation::StoreTmp(_))
    }
}

#[derive(Debug)]
pub enum TranspiledFile {
    PyScript(PyScript),
    Json(Json),
}

impl TranspiledFile {
    pub fn code(&self) -> &str {
        match self {
            Self::PyScript(script) => &script.code,
            Self::Json(json) => &json.code,
        }
    }

    pub fn into_code(self) -> String {
        match self {
            Self::PyScript(script) => script.code,
            Self::Json(json) => json.code,
        }
    }

    pub fn filename(&self) -> &str {
        match self {
            Self::PyScript(script) => &script.filename,
            Self::Json(json) => &json.filename,
        }
    }

    /// The files the program needs besides itself.
    pub fn modules(&self) -> &[PyModule] {
        match self {
            Self::PyScript(script) => &script.modules,
            Self::Json(_) => &[],
        }
    }

    pub fn extension(&self) -> &str {
        match self {
            Self::PyScript(_) => "py",
            Self::Json(_) => "json",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PyScript {
    pub filename: Str,
    pub code: String,
    /// The Erg modules the program imports, and the runtime they share with it.
    /// Empty if it imports none: the runtime is then a part of `code`.
    pub modules: Vec<PyModule>,
}

/// A Python file that a transpiled program imports.
#[derive(Debug, Clone)]
pub struct PyModule {
    /// Relative to the directory of the program
    pub path: PathBuf,
    pub code: String,
}

#[derive(Debug, Clone)]
pub struct Json {
    pub filename: Str,
    pub code: String,
}

/// Generates a `PyScript` from an String or other File inputs.
#[derive(Debug)]
pub struct Transpiler {
    pub cfg: ErgConfig,
    builder: PackageBuilder,
    shared: SharedCompilerResource,
    script_generator: PyScriptGenerator,
}

impl Default for Transpiler {
    fn default() -> Self {
        Self::new(ErgConfig::default())
    }
}

impl New for Transpiler {
    fn new(cfg: ErgConfig) -> Self {
        let shared = SharedCompilerResource::new(cfg.copy());
        Self {
            shared: shared.clone(),
            builder: PackageBuilder::new_with_cache(cfg.copy(), "<module>".into(), shared),
            script_generator: PyScriptGenerator::new(),
            cfg,
        }
    }
}

impl Runnable for Transpiler {
    type Err = CompileError;
    type Errs = CompileErrors;
    const NAME: &'static str = "Erg transpiler";

    #[inline]
    fn cfg(&self) -> &ErgConfig {
        &self.cfg
    }
    #[inline]
    fn cfg_mut(&mut self) -> &mut ErgConfig {
        &mut self.cfg
    }

    #[inline]
    fn finish(&mut self) {}

    fn initialize(&mut self) {
        self.builder.initialize();
        // mod_cache will be cleared by the builder
        // self.mod_cache.initialize();
    }

    fn clear(&mut self) {
        self.builder.clear();
    }

    fn exec(&mut self) -> Result<ExitStatus, Self::Errs> {
        let mut path = self.cfg.dump_path();
        let src = self.cfg.input.read();
        let artifact = self.transpile(src, "exec").map_err(|eart| {
            eart.warns.write_all_stderr();
            eart.errors
        })?;
        artifact.warns.write_all_stderr();
        path.set_extension(artifact.object.extension());
        let dir = path.parent().map(PathBuf::from).unwrap_or_default();
        let mut f = File::create(path).unwrap();
        f.write_all(artifact.object.code().as_bytes()).unwrap();
        for module in artifact.object.modules() {
            let path = dir.join(&module.path);
            if let Some(parent) = path.parent() {
                create_dir_all(parent).unwrap();
            }
            let mut f = File::create(path).unwrap();
            f.write_all(module.code.as_bytes()).unwrap();
        }
        Ok(ExitStatus::compile_passed(artifact.warns.len()))
    }

    fn eval(&mut self, src: String) -> Result<String, CompileErrors> {
        let artifact = self.transpile(src, "eval").map_err(|eart| {
            eart.warns.write_all_stderr();
            eart.errors
        })?;
        artifact.warns.write_all_stderr();
        Ok(artifact.object.into_code())
    }

    fn completeness_checker(&self) -> Option<erg_common::stdin::CompletenessChecker> {
        Some(Box::new(erg_parser::parse::check_code_completeness))
    }
}

impl ContextProvider for Transpiler {
    fn dir(&self) -> HashMap<&VarName, &VarInfo> {
        self.builder.dir()
    }

    fn get_receiver_ctx(&self, receiver_name: &str) -> Option<&Context> {
        self.builder.get_receiver_ctx(receiver_name)
    }

    fn get_var_info(&self, name: &str) -> Option<(&VarName, &VarInfo)> {
        self.builder.get_var_info(name)
    }
}

impl Buildable<TranspiledFile> for Transpiler {
    fn inherit(cfg: ErgConfig, shared: SharedCompilerResource) -> Self {
        let mod_name = Str::from(cfg.input.file_stem());
        Self::new_with_cache(cfg, mod_name, shared)
    }
    fn inherit_with_name(cfg: ErgConfig, mod_name: Str, shared: SharedCompilerResource) -> Self {
        Self::new_with_cache(cfg, mod_name, shared)
    }
    fn build(
        &mut self,
        src: String,
        mode: &str,
    ) -> Result<CompleteArtifact<TranspiledFile>, IncompleteArtifact<TranspiledFile>> {
        self.transpile(src, mode)
            .map_err(|err| IncompleteArtifact::new(None, err.errors, err.warns))
    }
    fn build_from_ast(
        &mut self,
        ast: AST,
        mode: &str,
    ) -> Result<CompleteArtifact<TranspiledFile>, IncompleteArtifact<TranspiledFile>> {
        self.transpile_from_ast(ast, mode)
            .map_err(|err| IncompleteArtifact::new(None, err.errors, err.warns))
    }
    fn pop_context(&mut self) -> Option<ModuleContext> {
        self.builder.pop_context()
    }
    fn get_context(&self) -> Option<&ModuleContext> {
        self.builder.get_context()
    }
}

impl BuildRunnable<TranspiledFile> for Transpiler {}

impl Transpiler {
    pub fn new(cfg: ErgConfig) -> Self {
        New::new(cfg)
    }

    pub fn new_with_cache(cfg: ErgConfig, mod_name: Str, shared: SharedCompilerResource) -> Self {
        Self {
            shared: shared.clone(),
            builder: PackageBuilder::new_with_cache(cfg.copy(), mod_name, shared),
            script_generator: PyScriptGenerator::new(),
            cfg,
        }
    }

    pub fn transpile(
        &mut self,
        src: String,
        mode: &str,
    ) -> Result<CompleteArtifact<TranspiledFile>, ErrorArtifact> {
        log!(info "the transpiling process has started.");
        let artifact = self.builder.build(src, mode)?;
        let file = self.lower(artifact.object)?;
        log!(info "code:\n{}", file.code());
        log!(info "the transpiling process has completed");
        Ok(CompleteArtifact::new(file, artifact.warns))
    }

    pub fn transpile_from_ast(
        &mut self,
        ast: AST,
        mode: &str,
    ) -> Result<CompleteArtifact<TranspiledFile>, ErrorArtifact> {
        log!(info "the transpiling process has started.");
        let artifact = self.builder.build_from_ast(ast, mode)?;
        let file = self.lower(artifact.object)?;
        log!(info "code:\n{}", file.code());
        log!(info "the transpiling process has completed");
        Ok(CompleteArtifact::new(file, artifact.warns))
    }

    fn lower(&mut self, hir: HIR) -> CompileResult<TranspiledFile> {
        match self.cfg.transpile_target {
            Some(TranspileTarget::Json) => {
                let linker = HIRLinker::new(&self.cfg, &self.shared.mod_cache);
                let hir = HIRDesugarer::desugar(linker.link(hir));
                let mut generator = JsonGenerator::new(self.cfg.copy());
                Ok(TranspiledFile::Json(generator.transpile(hir)?))
            }
            _ => {
                let linker = HIRLinker::new(&self.cfg, &self.shared.mod_cache);
                let (hir, package, modules) = linker.link_separately(hir);
                let hir = HIRDesugarer::desugar(hir);
                self.script_generator.filename = self.cfg.input.enclosed_name().to_string();
                Ok(TranspiledFile::PyScript(
                    self.script_generator
                        .transpile_package(hir, package, modules),
                ))
            }
        }
    }

    pub fn transpile_module(&mut self) -> Result<CompleteArtifact<TranspiledFile>, ErrorArtifact> {
        let src = self.cfg.input.read();
        self.transpile(src, "exec")
    }

    pub fn pop_mod_ctx(&mut self) -> Option<ModuleContext> {
        self.builder.pop_context()
    }

    pub fn dir(&mut self) -> HashMap<&VarName, &VarInfo> {
        ContextProvider::dir(self)
    }

    pub fn get_receiver_ctx(&self, receiver_name: &str) -> Option<&Context> {
        ContextProvider::get_receiver_ctx(self, receiver_name)
    }

    pub fn get_var_info(&self, name: &str) -> Option<(&VarName, &VarInfo)> {
        ContextProvider::get_var_info(self, name)
    }
}

#[derive(Debug, Default)]
pub struct PyScriptGenerator {
    loaded_mods: HashSet<&'static str>,
    /// The package of the modules the program imports, which holds the runtime then.
    /// `None` if it imports none: the runtime goes into the prelude.
    package: Option<Str>,
    level: usize,
    fresh_var_n: usize,
    namedtuple_loaded: bool,
    ratio_loaded: bool,
    abc_loaded: bool,
    /// What was imported from Python's own modules
    loaded_names: HashSet<String>,
    /// The path of the source, which `?` records in the trace of an error
    filename: String,
    /// The names of the subroutines around what is being written, the innermost last
    subr_names: Vec<Str>,
    /// Whether what is being written is a loop body with a function of its own,
    /// whose `?` and `return` have to be handed out through the loop
    is_loop_body: bool,
    /// The subroutine such a body is written in (`None`: the top level)
    loop_host: Option<Str>,
    /// Module-level text that goes above the program: the runtime modules and
    /// the imports it makes.
    prelude: String,
    /// Statements that have to stand before the one being written, at its
    /// indentation.
    ///
    /// A multi-line `if` (a `match`, a lambda of several chunks) is not an
    /// expression in Python, so it is written as a function and called. That
    /// function used to go into the prelude, at module level, where it could
    /// see none of the locals around it -- so every definition inside a block
    /// was written `global`, which made it one variable for the whole program:
    /// a recursive call overwrote its caller's, and every closure made in a
    /// loop shared one. Defined where it is used instead, it closes over them
    /// the way Python's own scoping says.
    pending: Vec<String>,
}

impl PyScriptGenerator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Transpiles a program and the Erg modules it imports, each to a file of its own.
    ///
    /// The runtime becomes a file too. With a copy of it in every file there would be as
    /// many classes `Nat`, and the value of one module would not be `in Nat` in another.
    fn transpile_package(
        &mut self,
        main: HIR,
        package: Str,
        modules: Vec<SeparateModule>,
    ) -> PyScript {
        self.package = (!modules.is_empty()).then(|| package.clone());
        if modules.is_empty() {
            return self.transpile(main);
        }
        let path = |name: &str| PathBuf::from(&package[..]).join(format!("{name}.py"));
        let mut files = vec![];
        let mut loaded_mods = HashSet::new();
        for module in modules {
            let mut generator = Self {
                filename: module.cfg.input.enclosed_name().to_string(),
                package: Some(package.clone()),
                ..Self::default()
            };
            let script = generator.transpile(HIRDesugarer::desugar(module.hir));
            loaded_mods.extend(generator.loaded_mods);
            files.push(PyModule {
                path: path(&module.name),
                code: script.code,
            });
        }
        let mut script = self.transpile(main);
        // Before it imports them. It is `__main__` only if it is what is run.
        let main_module = format!("\"{package}.{MAIN_MODULE}\"");
        if files.iter().any(|file| file.code.contains(&main_module)) {
            script.code = format!(
                "__import__(\"sys\").modules[{main_module}] = __import__(\"sys\").modules[__name__]\n{}",
                script.code
            );
        }
        loaded_mods.extend(self.loaded_mods.iter().copied());
        if !loaded_mods.is_empty() {
            let mut code = String::new();
            for (name, _) in CORE_MODULES {
                if loaded_mods.contains(name) {
                    code += stripped_module_src(name);
                }
            }
            // `import *` leaves out what begins with `_`, unless told otherwise
            code += "__all__ = [name for name in globals() if not name.startswith(\"__\")]\n";
            files.push(PyModule {
                path: path(RUNTIME_MODULE),
                code,
            });
        }
        script.modules = files;
        script
    }

    pub fn transpile(&mut self, hir: HIR) -> PyScript {
        let mut code = String::new();
        for chunk in hir.module.into_iter() {
            self.write_stmt(chunk, &Discard, &mut code);
        }
        code = std::mem::take(&mut self.prelude) + &code;
        if let Some(package) = &self.package
            && !self.loaded_mods.is_empty()
        {
            code = format!("from {package}.{RUNTIME_MODULE} import *\n{code}");
        }
        PyScript {
            filename: hir.name,
            code,
            modules: vec![],
        }
    }

    fn load_namedtuple_if_not(&mut self) {
        if !self.namedtuple_loaded {
            self.prelude += "from collections import namedtuple as NamedTuple__\n";
            self.namedtuple_loaded = true;
        }
    }

    /// `Ratio` is a `fractions.Fraction` subclass at run time, as it is in the
    /// bytecode backend. Without this a decimal literal transpiled to a Python
    /// float, so the two backends disagreed: `0.1 + 0.2` was 0.30000000000000004
    /// here and 0.3 there.
    fn load_ratio_if_not(&mut self) {
        if !self.ratio_loaded {
            self.load_modules_if_not(RATIO_MODULES);
            self.ratio_loaded = true;
        }
    }

    fn load_module_if_not(&mut self, name: &'static str) {
        if self.loaded_mods.insert(name) && self.package.is_none() {
            self.prelude += stripped_module_src(name);
        }
    }

    fn load_modules_if_not(&mut self, names: &[&'static str]) {
        for name in names {
            self.load_module_if_not(name);
        }
    }

    /// What defines a name of the run time (`emit_load_name_instr` does the same), and
    /// the expression to write for a name that Python has no variable for.
    fn load_runtime_name(&mut self, name: &str) -> Option<&'static str> {
        match name {
            "if__" | "for__" | "while__" | "with__" | "discard__" | "assert__" | "early_exit__" => {
                self.load_builtin_controls_if_not();
            }
            "int__" | "nat__" | "str__" | "float__" | "bool__" | "succ__" | "pred__" => {
                self.load_convertors_if_not()
            }
            "add" | "sub" | "mul" | "truediv" | "floordiv" | "mod" | "pow" | "eq" | "ne" | "lt"
            | "le" | "gt" | "ge" | "and_" | "or_" | "xor" | "lshift" | "rshift" | "pos" | "neg"
            | "invert" | "is_" | "is_not" | "call" => self.import_name_if_not("operator", name),
            "glue_patch__" | "glued__" | "collection_of__" | "bound__" => {
                self.load_builtin_types_if_not();
                self.load_module_if_not("_erg_patch");
            }
            "convert_mut__" | "cell_as__" | "func_as__" | "set_type__" => {
                self.load_builtin_types_if_not();
            }
            IMPORT_LOCAL => self.load_module_if_not("_erg_import"),
            "CodeType" => self.import_name_if_not("types", name),
            "Eq" | "Ord" | "Hash" | "Add" | "Sub" | "Mul" | "Div" | "Pos" | "Neg" => {
                self.load_builtin_types_if_not();
                self.load_module_if_not("_erg_traits");
            }
            "Record" | "Never" | "Dimension" | "pow__" => self.load_std_prelude_if_not(),
            "Error" | "Option" | "OptionMut" | "Result" | "Either" => self.load_result_if_not(),
            name if name.starts_with("result_") => self.load_result_if_not(),
            name if name.starts_with("iterable_") => self.load_module_if_not("_erg_iterable"),
            "NoneType" => return Some("type(None)"),
            "list_iterator" => return Some("type(iter([]))"),
            "set_iterator" => return Some("type(iter(set()))"),
            "dict_items" => return Some("type(iter({}))"),
            "dict_keys" => return Some("type({}.keys())"),
            "dict_values" => return Some("type({}.values())"),
            _ => {}
        }
        None
    }

    fn import_name_if_not(&mut self, module: &str, name: &str) {
        if self.loaded_names.insert(name.to_string()) {
            self.prelude += &format!("from {module} import {name}\n");
        }
    }

    fn load_result_if_not(&mut self) {
        self.load_modules_if_not(&["_erg_type", "_erg_result"]);
    }

    fn load_std_prelude_if_not(&mut self) {
        self.load_ratio_if_not();
        self.load_module_if_not("_erg_std_prelude");
    }

    // TODO: name escaping
    fn load_range_ops_if_not(&mut self) {
        self.load_modules_if_not(RANGE_OPS_MODULES);
    }

    fn load_contains_op_if_not(&mut self) {
        self.load_modules_if_not(CONTAINS_OP_MODULES);
    }

    fn load_mutate_op_if_not(&mut self) {
        self.load_modules_if_not(MUTATE_OP_MODULES);
    }

    fn load_builtin_types_if_not(&mut self) {
        self.load_modules_if_not(BUILTIN_TYPES_MODULES);
    }

    fn load_builtin_controls_if_not(&mut self) {
        self.load_module_if_not("_erg_control");
    }

    fn load_convertors_if_not(&mut self) {
        self.load_modules_if_not(CONVERTORS_MODULES);
    }

    fn write_escaped_str(s: &str, out: &mut String) {
        for c in s.chars() {
            match c {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                // '\'' => out.push_str("\\'"),
                '\0' => out.push_str("\\0"),
                _ => out.push(c),
            }
        }
    }

    /// `s` as a Python string literal. The value and not the source text, which is
    /// already decoded and has lost track of what was escaped in it.
    fn write_str_lit(s: &str, out: &mut String) {
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => write!(out, "\\u{:04x}", c as u32).unwrap(),
                c => out.push(c),
            }
        }
        out.push('"');
    }

    /// Builds the transpiled `expr` as a standalone string.
    /// Only for contexts that need a `String` value (e.g. `join`);
    /// prefer writing through [`Self::write_expr`] directly.
    fn expr_to_string(&mut self, expr: Expr) -> String {
        let mut code = String::new();
        self.write_expr(expr, &mut code);
        code
    }

    /// Writes the transpiled `expr` to `out`.
    /// Auxiliary definitions (tmp functions, imports, etc.) go to `self.prelude`.
    fn write_expr(&mut self, expr: Expr, out: &mut String) {
        // What Python computes is of Python's class (`abs(x)` is a `float`), so it is
        // wrapped as `PyCodeGenerator::emit_expr` does
        let is_computed = matches!(expr, Expr::Call(_) | Expr::BinOp(_) | Expr::UnaryOp(_));
        let class = expr.ref_t().derefine().qual_name();
        let is_wrapped = matches!(
            &class[..],
            "Bool" | "Nat" | "Int" | "Float" | "Str" | "Bytes" | "List" | "Dict" | "Set"
        );
        if !is_computed || !is_wrapped {
            return self.write_raw_expr(expr, out);
        }
        self.load_builtin_types_if_not();
        out.push_str(&class);
        out.push('(');
        self.write_raw_expr(expr, out);
        out.push(')');
    }

    /// Writes `expr` where the class of its value does not matter: a condition, or a
    /// chunk whose value is discarded.
    fn write_raw_expr(&mut self, mut expr: Expr, out: &mut String) {
        // `f::return x` leaves the function it is written in, so what surrounds it can be
        // neither an expression nor a function made up for the purpose
        if Self::is_jump_stmt(&expr) {
            let tmp = Str::from(format!("jump_tmp_{}__", self.fresh_var_n));
            self.fresh_var_n += 1;
            let mut code = String::new();
            self.write_stmt(expr, &StoreTmp(tmp.clone()), &mut code);
            self.pending.push(code);
            out.push_str(&tmp);
            return;
        }
        if Self::jumps(&expr) {
            self.keep_eval_order(&mut expr);
        }
        match expr {
            Expr::Literal(lit) => self.write_lit(lit, out),
            Expr::Call(call) => self.write_call(call, out),
            Expr::BinOp(bin) => self.write_binop(bin, out),
            Expr::UnaryOp(unary) => self.write_unaryop(unary, out),
            Expr::List(list) => match list {
                List::Normal(lis) => {
                    self.load_builtin_types_if_not();
                    out.push_str("List([");
                    for elem in lis.elems.pos_args {
                        self.write_expr(elem.expr, out);
                        out.push(',');
                    }
                    out.push_str("])");
                }
                // `[x; n]` is `List([x]) * n`, as the bytecode backend builds it;
                // `[x; _]` has no length and is an `UnsizedList`.
                List::WithLength(lis) => {
                    self.load_builtin_types_if_not();
                    match lis.len {
                        Some(len) => {
                            out.push_str("(List([");
                            self.write_expr(*lis.elem, out);
                            out.push_str("]) * (");
                            self.write_expr(*len, out);
                            out.push_str("))");
                        }
                        None => {
                            out.push_str("UnsizedList(");
                            self.write_expr(*lis.elem, out);
                            out.push(')');
                        }
                    }
                }
                // Comprehensions are desugared by the parser (into `list(map(...))`).
                other => todo!("transpiling {other}"),
            },
            Expr::Set(set) => match set {
                Set::Normal(st) => {
                    self.load_builtin_types_if_not();
                    out.push_str("Set({");
                    for elem in st.elems.pos_args {
                        self.write_expr(elem.expr, out);
                        out.push(',');
                    }
                    out.push_str("})");
                }
                // One element, whatever the length says, which is what
                // `codegen.rs::emit_set` builds; the two backends have to agree,
                // and `{x; 0}` denoting a one-element set is a question for both.
                Set::WithLength(st) => {
                    self.load_builtin_types_if_not();
                    out.push_str("Set({");
                    self.write_expr(*st.elem, out);
                    out.push_str("})");
                }
            },
            Expr::Record(rec) => self.write_record(rec, out),
            Expr::Tuple(tuple) => match tuple {
                Tuple::Normal(tup) => {
                    out.push('(');
                    for elem in tup.elems.pos_args {
                        self.write_expr(elem.expr, out);
                        out.push(',');
                    }
                    out.push(')');
                }
            },
            Expr::Dict(dict) => match dict {
                Dict::Normal(dic) => {
                    self.load_builtin_types_if_not();
                    out.push_str("Dict({");
                    for kv in dic.kvs {
                        out.push('(');
                        self.write_expr(kv.key, out);
                        out.push_str("): (");
                        self.write_expr(kv.value, out);
                        out.push_str("),");
                    }
                    out.push_str("})");
                }
                other => todo!("transpiling {other}"),
            },
            Expr::Accessor(acc) => self.write_acc(acc, out),
            Expr::Def(def) => self.write_def(def, out),
            Expr::Lambda(lambda) => self.write_lambda(lambda, out),
            Expr::ClassDef(classdef) => self.write_classdef(classdef, out),
            Expr::PatchDef(patchdef) => self.write_patchdef(patchdef, out),
            Expr::ReDef(redef) => self.write_attrdef(redef, out),
            // TODO:
            Expr::Compound(comp) => {
                for expr in comp.into_iter() {
                    let start = out.len();
                    self.write_expr(expr, out);
                    if out.len() > start {
                        out.push('\n');
                        push_indent(out, self.level);
                    }
                }
            }
            Expr::Import(acc) => {
                let full_name = acc
                    .qual_name()
                    .map_or(acc.show(), |s| s.replace(".__init__", ""));
                let root = PyCodeGenerator::get_root(&acc);
                self.prelude += &format!(
                    "{} = __import__(\"{full_name}\")\n",
                    Self::transpile_ident(root)
                );
            }
            // `n as Int!`: the value is converted to the class it is cast to
            Expr::TypeAsc(tasc) => {
                let cast = tasc
                    .spec
                    .kind()
                    .is_force_cast()
                    .then(|| mutable_cast_class(&tasc.spec.spec_t, tasc.expr.ref_t()))
                    .flatten();
                if let Some(class) = cast {
                    self.load_builtin_types_if_not();
                    out.push_str(class);
                    out.push('(');
                }
                self.write_expr(*tasc.expr, out);
                if cast.is_some() {
                    out.push(')');
                }
            }
            Expr::Code(_) => todo!("transpiling importing user-defined code"),
            Expr::Dummy(_) => {}
        }
    }

    fn write_lit(&mut self, lit: Literal, out: &mut String) {
        // `Fraction`'s *string* constructor parses decimals and scientific
        // notation exactly; passing the text unquoted would go through a float
        // and give `Ratio(0.1)` its binary value rather than 1/10.
        if let Some(text) = lit.ratio_text() {
            self.load_ratio_if_not();
            out.push_str("Ratio(\"");
            Self::write_escaped_str(&text, out);
            out.push_str("\")");
            return;
        }
        if let ValueObj::Str(s) = &lit.value {
            self.load_builtin_types_if_not();
            out.push_str("Str(");
            Self::write_str_lit(s, out);
            out.push(')');
            return;
        }
        if matches!(
            &lit.value,
            ValueObj::Bool(_) | ValueObj::Int(_) | ValueObj::Nat(_) | ValueObj::Float(_)
        ) {
            self.load_builtin_types_if_not();
            write!(out, "{}(", lit.value.class()).unwrap();
            Self::write_escaped_str(&lit.token.content, out);
            out.push(')');
        } else {
            Self::write_escaped_str(&lit.token.content, out);
        }
    }

    fn write_record(&mut self, rec: Record, out: &mut String) {
        self.load_namedtuple_if_not();
        let mut attrs = "[".to_string();
        let mut values = "(".to_string();
        for attr in rec.attrs.into_iter() {
            attrs.push('\'');
            attrs += &Self::transpile_field_ident(attr.sig.into_ident());
            attrs += "',";
            self.write_value_block(attr.body.block, &mut values);
            values.push(',');
        }
        attrs += "]";
        values += ")";
        out.push_str("NamedTuple__('Record', ");
        out.push_str(&attrs);
        out.push(')');
        out.push_str(&values);
    }

    /// The value of a block (`x = ...`), which is a function if it takes several chunks
    fn write_value_block(&mut self, mut block: Block, out: &mut String) {
        if block.len() == 1 {
            return self.write_expr(block.remove(0), out);
        }
        let mut code = String::new();
        if block.iter().any(Self::jumps) {
            let tmp = Str::from(format!("jump_tmp_{}__", self.fresh_var_n));
            self.fresh_var_n += 1;
            self.write_stmts(block, StoreTmp(tmp.clone()), &mut code);
            out.push_str(&tmp);
        } else {
            let name = format!("instant_block_{}__", self.fresh_var_n);
            self.fresh_var_n += 1;
            push_indent(&mut code, self.level);
            code += &format!("def {name}():\n");
            self.write_block(block, Return, &mut code);
            out.push_str(&name);
            out.push_str("()");
        }
        self.pending.push(code);
    }

    fn write_helper_binop(&mut self, helper: &str, bin: BinOp, out: &mut String) {
        out.push_str(helper);
        out.push('(');
        self.write_expr(*bin.lhs, out);
        out.push(',');
        self.write_expr(*bin.rhs, out);
        out.push(')');
    }

    fn write_binop(&mut self, bin: BinOp, out: &mut String) {
        match bin.op.kind {
            TokenKind::Closed | TokenKind::LeftOpen | TokenKind::RightOpen | TokenKind::Open => {
                self.load_range_ops_if_not();
                out.push_str(match bin.op.kind {
                    TokenKind::Closed => "ClosedRange(",
                    TokenKind::LeftOpen => "LeftOpenRange(",
                    TokenKind::RightOpen => "RightOpenRange(",
                    TokenKind::Open => "OpenRange(",
                    _ => unreachable!(),
                });
                self.write_expr(*bin.lhs, out);
                out.push(',');
                self.write_expr(*bin.rhs, out);
                out.push(')');
            }
            TokenKind::ContainsOp => {
                self.load_contains_op_if_not();
                self.write_helper_binop("contains_operator", bin, out);
            }
            // an Erg type may be a run-time object that Python's `|` does not take
            TokenKind::OrOp if bin.lhs.ref_t().is_type() => {
                self.load_module_if_not("_erg_type");
                self.write_helper_binop("UnionType", bin, out);
            }
            TokenKind::Less | TokenKind::LessEq | TokenKind::Gre | TokenKind::GreEq
                if PyCodeGenerator::is_type_inclusion_cmp(&bin) =>
            {
                self.load_module_if_not("_erg_type");
                let helper = match bin.op.kind {
                    TokenKind::Less => "is_lt",
                    TokenKind::LessEq => "is_le",
                    TokenKind::Gre => "is_gt",
                    _ => "is_ge",
                };
                self.write_helper_binop(helper, bin, out);
            }
            // the operand types are not known here (`f x = x / 2`)
            TokenKind::Slash if bin.is_dynamic_div() => {
                self.load_std_prelude_if_not();
                self.write_helper_binop("true_div", bin, out);
            }
            // `a / b` and `a ** b` are exact when the result is a `Ratio`, the
            // same way the bytecode backend emits them: `Ratio(a)` makes the
            // whole operation exact whatever `b` is.
            TokenKind::Slash | TokenKind::Pow if bin.ref_t().derefine() == Type::Ratio => {
                self.load_ratio_if_not();
                out.push_str("(Ratio(");
                self.write_expr(*bin.lhs, out);
                out.push_str(") ");
                out.push_str(&bin.op.content);
                out.push(' ');
                self.write_expr(*bin.rhs, out);
                out.push(')');
            }
            _ => {
                out.push('(');
                self.write_expr(*bin.lhs, out);
                out.push(' ');
                // `is!`/`isnot!` are procedures in Erg -- comparing identity is
                // observing something the program did not compute -- but Python
                // spells them without the bang, and `isnot` is two words.
                out.push_str(match bin.op.kind {
                    TokenKind::IsOp => "is",
                    TokenKind::IsNotOp => "is not",
                    _ => &bin.op.content,
                });
                out.push(' ');
                self.write_expr(*bin.rhs, out);
                out.push(')');
            }
        }
    }

    /// `x?`: `x`, unless it is an error, which the subroutine returns at once
    /// (`PyCodeGenerator::emit_try_instr`)
    fn write_try(&mut self, unary: UnaryOp, out: &mut String) {
        self.load_result_if_not();
        let tmp = Str::from(format!("try_tmp_{}__", self.fresh_var_n));
        self.fresh_var_n += 1;
        let line = unary.op.ln_begin().unwrap_or(0);
        let mut code = String::new();
        self.write_stmt(*unary.expr, &StoreTmp(tmp.clone()), &mut code);
        // nothing to return from at the top level
        let host = self.return_host();
        let can_return = host.is_some();
        let name = host.unwrap_or(Str::ever("<module>"));
        if can_return && self.is_loop_body {
            self.load_builtin_controls_if_not();
        }
        push_indent(&mut code, self.level);
        code += &format!("if is_err({tmp}): ");
        code += match (can_return, self.is_loop_body) {
            (false, _) => "panic_err(",
            (true, false) => "return push_err_frame(",
            (true, true) => "return early_exit__(push_err_frame(",
        };
        code += &format!("{tmp}, ");
        Self::write_str_lit(&name, &mut code);
        code += &format!(", {line}, ");
        Self::write_str_lit(&self.filename, &mut code);
        code += if can_return && self.is_loop_body {
            "))\n"
        } else {
            ")\n"
        };
        self.pending.push(code);
        out.push_str(&tmp);
    }

    /// Whether it makes no difference when `expr` is evaluated
    fn is_pure(expr: &Expr) -> bool {
        match expr {
            Expr::Literal(_) | Expr::Lambda(_) | Expr::Accessor(Accessor::Ident(_)) => true,
            Expr::Accessor(Accessor::Attr(attr)) => Self::is_pure(&attr.obj),
            _ => false,
        }
    }

    /// A `return` in an operand is written above the expression, and so runs before the
    /// operands to the left of it. Those are evaluated above it too, in their order.
    fn keep_eval_order(&mut self, expr: &mut Expr) {
        fn args(args: &mut Args) -> Vec<&mut Expr> {
            let pos = args.pos_args.iter_mut().map(|arg| &mut arg.expr);
            let var = args.var_args.as_deref_mut().map(|arg| &mut arg.expr);
            let kw = args.kw_args.iter_mut().map(|arg| &mut arg.expr);
            let kw_var = args.kw_var.as_deref_mut().map(|arg| &mut arg.expr);
            pos.chain(var).chain(kw).chain(kw_var).collect()
        }
        let operands: Vec<&mut Expr> = match expr {
            Expr::BinOp(bin) => vec![&mut bin.lhs, &mut bin.rhs],
            Expr::Call(call) => {
                let mut operands = vec![call.obj.as_mut()];
                operands.extend(args(&mut call.args));
                operands
            }
            Expr::List(List::Normal(list)) => args(&mut list.elems),
            Expr::List(List::WithLength(list)) => {
                let len = list.len.as_deref_mut();
                std::iter::once(list.elem.as_mut()).chain(len).collect()
            }
            Expr::Tuple(Tuple::Normal(tuple)) => args(&mut tuple.elems),
            Expr::Set(Set::Normal(set)) => args(&mut set.elems),
            Expr::Dict(Dict::Normal(dict)) => dict
                .kvs
                .iter_mut()
                .flat_map(|kv| [&mut kv.key, &mut kv.value])
                .collect(),
            Expr::Record(rec) => {
                let is_jump = |attr: &Def| attr.body.block.iter().any(Self::jumps);
                let last = rec.attrs.iter().rposition(is_jump).unwrap_or(0);
                for attr in rec.attrs.iter_mut().take(last) {
                    if attr.body.block.len() > 1 || !Self::is_pure(&attr.body.block[0]) {
                        let t = attr.body.block.last().unwrap().t();
                        let block = std::mem::replace(&mut attr.body.block, Block::empty());
                        let tmp = self.eval_above(block, t);
                        attr.body.block.push(tmp);
                    }
                }
                return;
            }
            _ => return,
        };
        let Some(last) = operands.iter().rposition(|operand| Self::jumps(operand)) else {
            return;
        };
        for operand in operands.into_iter().take(last) {
            if !Self::is_pure(operand) {
                let t = operand.t();
                let block = Block::new(vec![std::mem::take(operand)]);
                *operand = self.eval_above(block, t);
            }
        }
    }

    /// Evaluates `block` above the statement being written, and refers to its value
    fn eval_above(&mut self, block: Block, t: Type) -> Expr {
        let tmp = Str::from(format!("operand_tmp_{}__", self.fresh_var_n));
        self.fresh_var_n += 1;
        let mut code = String::new();
        self.write_stmts(block, StoreTmp(tmp.clone()), &mut code);
        self.pending.push(code);
        let mut ident = Identifier::public(&tmp);
        ident.vi.t = t;
        Expr::Accessor(Accessor::Ident(ident))
    }

    fn write_unaryop(&mut self, unary: UnaryOp, out: &mut String) {
        if unary.op.kind == TokenKind::Try {
            return self.write_try(unary, out);
        }
        if unary.op.kind == TokenKind::Mutate {
            self.load_mutate_op_if_not();
            out.push_str("mutate_operator(");
        } else {
            out.push('(');
            out.push_str(&unary.op.content);
        }
        self.write_expr(*unary.expr, out);
        out.push(')');
    }

    fn write_acc(&mut self, acc: Accessor, out: &mut String) {
        // class wrapper (e.g. `Nat(x)`) for accessors of builtin types
        let class = match acc.ref_t().derefine() {
            v @ (Type::Bool | Type::Nat | Type::Int | Type::Float | Type::Str) => {
                self.load_builtin_types_if_not();
                Some(v.qual_name())
            }
            other => {
                let name = other.qual_name();
                if matches!(&name[..], "Bytes" | "List" | "Dict" | "Set") {
                    self.load_builtin_types_if_not();
                    Some(name)
                } else {
                    None
                }
            }
        };
        match acc {
            Accessor::Ident(ident) => {
                let is_param = ident.vi.is_parameter();
                match &ident.inspect()[..] {
                    "Str" | "Bytes" | "Bool" | "Nat" | "Int" | "Float" | "List" | "Dict"
                    | "Set" | "Str!" | "Bytes!" | "Bool!" | "Nat!" | "Int!" | "Float!"
                    | "List!" => {
                        self.load_builtin_types_if_not();
                    }
                    "Ratio!" => self.load_ratio_if_not(),
                    _ => {}
                }
                let name = Self::transpile_ident(ident);
                let special = if is_param {
                    None
                } else {
                    self.load_runtime_name(&name)
                };
                if let Some(class) = &class {
                    out.push_str(class);
                    out.push('(');
                }
                out.push_str(special.unwrap_or(&name));
                if class.is_some() {
                    out.push(')');
                }
            }
            Accessor::Attr(attr) => {
                // the class wrapper is not applied to debinded patch methods
                if let Some(name) = debind(&attr.ident) {
                    self.write_patch_method(&attr.obj, &name, out);
                } else {
                    if let Some(class) = &class {
                        out.push_str(class);
                        out.push('(');
                    }
                    let is_field = Self::is_record_type(attr.obj.ref_t());
                    let is_global =
                        matches!(&*attr.obj, Expr::Call(call) if Self::is_self_module(call));
                    out.push('(');
                    self.write_expr(*attr.obj, out);
                    out.push_str(").");
                    out.push_str(&if is_global {
                        // `module::x`: a variable, and named as one
                        Self::transpile_ident(attr.ident)
                    } else if is_field {
                        Self::transpile_field_ident(attr.ident)
                    } else {
                        Self::transpile_attr_ident(attr.ident)
                    });
                    if class.is_some() {
                        out.push(')');
                    }
                }
            }
        }
    }

    fn write_call(&mut self, mut call: Call, out: &mut String) {
        match call.obj.local_name() {
            // a statement in Python: where a value is wanted, the call of a function
            Some("assert" | "for" | "for!" | "while" | "while!") => {
                let name = format!("stmt_{}__", self.fresh_var_n);
                self.fresh_var_n += 1;
                let mut code = String::new();
                push_indent(&mut code, self.level);
                code += &format!("def {name}():\n");
                self.write_block(Block::new(vec![Expr::Call(call)]), Discard, &mut code);
                self.pending.push(code);
                out.push_str(&name);
                out.push_str("()");
            }
            Some("not") => {
                out.push_str("(not (");
                self.write_raw_expr(call.args.remove(0), out);
                out.push_str("))");
            }
            // `del x`; a patch method (`Del P1.foo`) is a function of the module
            Some("Del") => {
                out.push_str("del ");
                match call.args.remove(0) {
                    Expr::Accessor(Accessor::Attr(attr)) if debind(&attr.ident).is_some() => {
                        out.push_str(&demangle(&debind(&attr.ident).unwrap()));
                    }
                    Expr::Accessor(Accessor::Ident(ident)) => {
                        out.push_str(&Self::transpile_ident(ident));
                    }
                    other => self.write_expr(other, out),
                }
            }
            Some("if" | "if!") => self.write_if(call, out),
            Some("match" | "match!") => self.write_match(call, out),
            _ => self.write_simple_call(call, out),
        }
    }

    /// `for__(iterable, body)` / `while__(cond, body)`: the loop written as a
    /// call, with the body a function of its own.
    fn write_loop_call(&mut self, helper: &str, args: Vec<Expr>, out: &mut String) {
        self.load_builtin_controls_if_not();
        // the function a `?` or `return` in the lambdas leaves
        let host = self.return_host();
        // nothing to return from at the top level
        let carries = host.is_some() && args.iter().any(Self::jumps_in_body);
        let mut call = format!("{helper}(");
        for arg in args {
            if let Expr::Lambda(lambda) = arg {
                let outer_host = std::mem::replace(&mut self.loop_host, host.clone());
                let outer_body = std::mem::replace(&mut self.is_loop_body, true);
                self.write_lambda_named(lambda, &mut call);
                self.loop_host = outer_host;
                self.is_loop_body = outer_body;
            } else {
                self.write_expr(arg, &mut call);
            }
            call.push(',');
        }
        call.push(')');
        if !carries {
            out.push_str(&call);
            return;
        }
        let tmp = format!("loop_tmp_{}__", self.fresh_var_n);
        self.fresh_var_n += 1;
        // a loop in a loop: the outer one has to stop too
        let value = if self.is_loop_body { "" } else { ".value" };
        let mut code = String::new();
        push_indent(&mut code, self.level);
        code += &format!("{tmp} = {call}\n");
        push_indent(&mut code, self.level);
        code += &format!("if {tmp} is not None: return {tmp}{value}\n");
        self.pending.push(code);
        out.push_str(&tmp);
    }

    /// The subroutine `?` and `return` leave
    fn return_host(&self) -> Option<Str> {
        if self.is_loop_body {
            self.loop_host.clone()
        } else {
            self.subr_names.last().cloned()
        }
    }

    fn jumps_in_body(expr: &Expr) -> bool {
        matches!(expr, Expr::Lambda(lambda) if lambda.body.iter().any(Self::jumps))
    }

    /// `for! xs, i => ...`
    ///
    /// The body is a procedure called once per element, so a binding of its
    /// own -- its parameter, a local -- is fresh on every iteration, and a
    /// closure made in the body keeps that iteration's value. Python's `for`
    /// reuses one variable for the whole loop, so a body one of whose own
    /// bindings is captured is written as a function called per element
    /// instead: the same decision, by the same predicate, that the bytecode
    /// backend makes when it declines to splice the body in.
    fn write_for(&mut self, mut call: Call, out: &mut String) {
        let iter = call.args.remove(0);
        let body = call.args.remove(0);
        let mut block = match body {
            Expr::Lambda(block) if !loop_body_needs_frame(&block) => block,
            // a body that needs a frame of its own, or one written as a
            // procedure elsewhere (`for! xs, body!`): a call per element
            body => return self.write_loop_call("for__", vec![iter, body], out),
        };
        out.push_str("for ");
        let non_default = block.params.non_defaults.first().unwrap();
        let param_token = match &non_default.raw.pat {
            ParamPattern::VarName(name) => name.token(),
            ParamPattern::Discard(token) => token,
            _ => unreachable!(),
        };
        out.push_str(&Self::transpile_name(
            &VisibilityModifier::Private,
            param_token.inspect(),
            &non_default.vi,
        ));
        out.push_str(" in ");
        self.write_expr(iter, out);
        out.push_str(":\n");
        let body = Self::body_with_binds(&mut block.params, block.body);
        self.write_block(body, Discard, out);
    }

    /// `while! cond, body`, on the same terms as `write_for`.
    fn write_while(&mut self, mut call: Call, out: &mut String) {
        let cond = call.args.remove(0);
        let body = call.args.remove(0);
        let (mut cond, block) = match (cond, body) {
            (Expr::Lambda(cond), Expr::Lambda(block)) if !loop_body_needs_frame(&block) => {
                (cond, block)
            }
            (cond, body) => return self.write_loop_call("while__", vec![cond, body], out),
        };
        if cond.body.len() == 1 && !Self::jumps(&cond.body[0]) {
            out.push_str("while ");
            self.write_raw_expr(cond.body.remove(0), out);
            out.push_str(":\n");
        } else {
            // the statements of the condition are run every time
            let tmp = Str::from(format!("while_tmp_{}__", self.fresh_var_n));
            self.fresh_var_n += 1;
            out.push_str("while True:\n");
            self.write_block(cond.body, StoreTmp(tmp.clone()), out);
            push_indent(out, self.level + 1);
            *out += &format!("if not {tmp}: break\n");
        }
        self.write_block(block.body, Discard, out);
    }

    /// A branch written as a subroutine elsewhere (`if c, f`) is a call of it
    fn branch_block(branch: Expr) -> Block {
        match branch {
            Expr::Lambda(lambda) => lambda.body,
            other => Block::new(vec![other.call_expr(Args::empty())]),
        }
    }

    fn write_if(&mut self, mut call: Call, out: &mut String) {
        // the condition is written after the then-clause, but must be
        // transpiled first to keep the evaluation (side effect) order
        let mut cond = String::new();
        self.write_raw_expr(call.args.remove(0), &mut cond);
        let mut then_block = Self::branch_block(call.args.remove(0));
        let else_block = call.args.try_remove(0).map(Self::branch_block);
        if then_block.len() == 1 && else_block.as_ref().is_none_or(|blk| blk.len() == 1) {
            // in parentheses, because the clauses may be conditional expressions too:
            // `a if b else c if d else e` is `a if b else (c if d else e)`
            out.push('(');
            self.write_raw_expr(then_block.remove(0), out);
            out.push_str(" if ");
            out.push_str(&cond);
            out.push_str(" else ");
            if let Some(mut else_block) = else_block {
                self.write_raw_expr(else_block.remove(0), out);
            } else {
                out.push_str("None");
            }
            out.push(')');
            return;
        }
        let tmp = Str::from(format!("if_tmp_{}__", self.fresh_var_n));
        self.fresh_var_n += 1;
        let tmp_func = Str::from(format!("if_tmp_func_{}__", self.fresh_var_n));
        self.fresh_var_n += 1;
        let mut code = String::new();
        push_indent(&mut code, self.level);
        code += &format!("def {tmp_func}():\n");
        self.level += 1;
        push_indent(&mut code, self.level);
        code += &format!("if {cond}:\n");
        self.write_block(then_block, StoreTmp(tmp.clone()), &mut code);
        push_indent(&mut code, self.level);
        code += "else:\n";
        if let Some(else_block) = else_block {
            self.write_block(else_block, StoreTmp(tmp.clone()), &mut code);
        } else {
            push_indent(&mut code, self.level + 1);
            code += &format!("{tmp} = None\n");
        }
        push_indent(&mut code, self.level);
        code += &format!("return {tmp}\n");
        self.level -= 1;
        // defined where it is called, so that it closes over the locals around
        // it -- see `pending`
        self.pending.push(code);
        out.push_str(&tmp_func);
        out.push_str("()");
    }

    /// The values an arm compares with (`1 -> ...`, `(x: {1, 2}) -> ...`), as a Python
    /// pattern. `None` if the arm asks for more than that.
    fn literal_pattern(params: &Params) -> Option<String> {
        let target = params.non_defaults.first()?;
        let Some(t_spec) = target.raw.t_spec.as_ref() else {
            return params.guards.is_empty().then(|| "_".to_string());
        };
        let TypeSpec::Enum(values) = &t_spec.t_spec else {
            return None;
        };
        if params
            .guards
            .iter()
            .any(|guard| matches!(guard, GuardClause::Bind(_)))
        {
            return None;
        }
        // the name of a constant: `case N:` would bind `N`
        if values
            .pos_args()
            .any(|value| !matches!(value.expr, ConstExpr::Lit(_)))
        {
            return None;
        }
        let patterns = ValueObj::vec_from_const_args(values.clone())
            .iter()
            .map(|value| match value {
                ValueObj::Str(s) => {
                    let mut lit = String::new();
                    Self::write_str_lit(s, &mut lit);
                    Some(lit)
                }
                ValueObj::Nat(_) | ValueObj::Int(_) | ValueObj::Bool(_) | ValueObj::None => {
                    Some(value.to_string())
                }
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        (!patterns.is_empty()).then(|| patterns.join(" | "))
    }

    /// The name an arm binds the whole value to
    fn match_param_name(params: &Params) -> Option<String> {
        let target = params.non_defaults.first()?;
        match &target.raw.pat {
            ParamPattern::VarName(name) if &name.inspect()[..] != "_" => Some(
                Self::transpile_name(&VisibilityModifier::Private, name.inspect(), &target.vi),
            ),
            _ => None,
        }
    }

    /// A Python `match` if the arms only compare with literals, and otherwise what the
    /// bytecode backend does: the guards of each arm one after another.
    fn write_match(&mut self, mut call: Call, out: &mut String) {
        let tmp = Str::from(format!("match_tmp_{}__", self.fresh_var_n));
        self.fresh_var_n += 1;
        let tmp_func = Str::from(format!("match_tmp_func_{}__", self.fresh_var_n));
        self.fresh_var_n += 1;
        let target = self.expr_to_string(call.args.remove(0));
        let mut code = String::new();
        push_indent(&mut code, self.level);
        // passed and not read inside: an arm may bind the very name that is matched on
        let subject = format!("match_subject_{}__", self.fresh_var_n);
        self.fresh_var_n += 1;
        code += &format!("def {tmp_func}({subject}):\n");
        self.level += 1;
        let exit = format!("return {tmp}\n");
        let op = StoreTmp(tmp);
        let arms = Self::match_arms(call.args);
        if let Some(patterns) = Self::literal_patterns(&arms) {
            self.write_literal_arms(arms, patterns, &subject, &op, &mut code);
            push_indent(&mut code, self.level);
            code += &exit;
        } else {
            self.write_match_arms(arms, &subject, &op, &exit, &mut code);
        }
        self.level -= 1;
        self.pending.push(code);
        out.push_str(&tmp_func);
        out.push('(');
        out.push_str(&target);
        out.push(')');
    }

    fn match_arms(mut args: Args) -> Vec<Lambda> {
        let mut arms = vec![];
        while let Some(arm) = args.try_remove(0) {
            // the type checker accepts nothing else
            let Expr::Lambda(arm) = arm else {
                unreachable!("not a match arm: {arm}")
            };
            arms.push(arm);
        }
        arms
    }

    fn literal_patterns(arms: &[Lambda]) -> Option<Vec<String>> {
        arms.iter()
            .map(|arm| Self::literal_pattern(&arm.params))
            .collect()
    }

    fn write_literal_arms(
        &mut self,
        arms: Vec<Lambda>,
        patterns: Vec<String>,
        subject: &str,
        op: &LastLineOperation,
        code: &mut String,
    ) {
        push_indent(code, self.level);
        *code += &format!("match {subject}:\n");
        self.level += 1;
        let last = arms.len().saturating_sub(1);
        for (i, (arm, pattern)) in arms.into_iter().zip(patterns).enumerate() {
            push_indent(code, self.level);
            // Python refuses a pattern that matches anything unless it is the last one
            // ("makes remaining patterns unreachable"); with a guard it is none
            let guard = if i < last { " if True" } else { "" };
            *code += &match Self::match_param_name(&arm.params) {
                Some(param) if pattern == "_" => format!("case {param}{guard}:\n"),
                Some(param) => format!("case ({pattern}) as {param}:\n"),
                None if pattern == "_" => format!("case _{guard}:\n"),
                None => format!("case {pattern}:\n"),
            };
            self.write_block(arm.body, op.clone(), code);
        }
        self.level -= 1;
    }

    fn write_match_arms(
        &mut self,
        arms: Vec<Lambda>,
        subject: &str,
        op: &LastLineOperation,
        exit: &str,
        code: &mut String,
    ) {
        let last = arms.len().saturating_sub(1);
        for (i, arm) in arms.into_iter().enumerate() {
            self.write_match_arm(arm, subject, op, exit, i == last, code);
        }
    }

    /// An arm that is left by `exit` if all of its guards hold, and falls through to
    /// the next one otherwise. The last arm is taken without asking.
    fn write_match_arm(
        &mut self,
        mut arm: Lambda,
        subject: &str,
        op: &LastLineOperation,
        exit: &str,
        is_last: bool,
        code: &mut String,
    ) {
        let level = self.level;
        let param = Self::match_param_name(&arm.params);
        // `(_: Int) -> ...`: the guard refers to it even so
        let param = param.unwrap_or_else(|| "_".to_string());
        push_indent(code, self.level);
        *code += &format!("{param} = {subject}\n");
        let target = arm.params.non_defaults.first();
        let target = target.and_then(|param| param.inspect()).cloned();
        for guard in std::mem::take(&mut arm.params.guards) {
            // what a guard needs defined goes right above it
            let outer = std::mem::take(&mut self.pending);
            let mut line = String::new();
            let is_cond = match guard {
                GuardClause::Bind(def) => {
                    self.write_def(def, &mut line);
                    false
                }
                GuardClause::Condition(_) if is_last => {
                    self.pending = outer;
                    continue;
                }
                GuardClause::Condition(mut cond) => {
                    if Self::is_invalid_guard(&cond) {
                        self.pending = outer;
                        continue;
                    }
                    if let Some(target) = &target {
                        forget_type_of(target, &mut cond);
                    }
                    line.push_str("if ");
                    self.write_raw_expr(cond, &mut line);
                    line.push(':');
                    true
                }
            };
            for stmt in std::mem::replace(&mut self.pending, outer) {
                code.push_str(&stmt);
            }
            push_indent(code, self.level);
            code.push_str(&line);
            code.push('\n');
            if is_cond {
                self.level += 1;
            }
        }
        // `write_block` indents by itself
        self.level -= 1;
        self.write_block(arm.body, op.clone(), code);
        self.level += 1;
        push_indent(code, self.level);
        code.push_str(exit);
        self.level = level;
    }

    /// Guards are not type-checked, and `emit_match_pattern` leaves these out too
    fn is_invalid_guard(cond: &Expr) -> bool {
        let Expr::BinOp(bin) = cond else {
            return false;
        };
        let is_illegal = |expr: &Expr| expr.var_info().is_some_and(|vi| vi == &VarInfo::ILLEGAL);
        bin.op.is(TokenKind::ContainsOp) && (is_illegal(&bin.lhs) || is_illegal(&bin.rhs))
    }

    /// `module`, which the linker writes as `__import__(__name__)`
    fn is_self_module(call: &Call) -> bool {
        call.obj.local_name() == Some("__import__")
            && call.attr_name.is_none()
            && call
                .args
                .get_left_or_key("Path")
                .is_some_and(|arg| arg.local_name() == Some("__name__"))
    }

    /// The function a patch method is: a variable of the module that defines the patch
    fn write_patch_method(&mut self, obj: &Expr, func_name: &str, out: &mut String) {
        let name = demangle(func_name);
        if let Some(module) = obj.module_of_patch() {
            out.push('(');
            self.write_expr(module.clone(), out);
            out.push_str(").");
        } else {
            self.load_runtime_name(&name);
        }
        out.push_str(&name);
    }

    fn write_simple_call(&mut self, call: Call, out: &mut String) {
        // a plain `str`, as in `PyCodeGenerator::emit_call_local`
        if matches!(
            call.obj.local_name(),
            Some("pyimport" | "py" | "__import__")
        ) && let Some(Expr::Literal(lit)) = call.args.get_left_or_key("Path")
            && let ValueObj::Str(name) = &lit.value
        {
            out.push_str("__import__(");
            Self::write_str_lit(name, out);
            out.push(')');
            return;
        }
        if call.obj.local_name() == Some(IMPORT_LOCAL) {
            self.load_runtime_name(IMPORT_LOCAL);
            out.push_str(IMPORT_LOCAL);
            out.push('(');
            for (i, arg) in call.args.pos_args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if let Expr::Literal(Literal {
                    value: ValueObj::Str(value),
                    ..
                }) = &arg.expr
                {
                    Self::write_str_lit(value, out);
                }
            }
            out.push(')');
            return;
        }
        if call.obj.local_name() == Some(IMPORT_MODULE)
            && let Some(Expr::Literal(lit)) = call.args.get_left_or_key("Path")
            && let ValueObj::Str(name) = &lit.value
        {
            if self.loaded_names.insert(IMPORT_MODULE.to_string()) {
                self.prelude += "from importlib import import_module as import_module__\n";
            }
            out.push_str("import_module__(");
            Self::write_str_lit(name, out);
            out.push(')');
            return;
        }
        // `module`: `__import__("a.b")` would be `a`
        if Self::is_self_module(&call) {
            out.push_str("__import__(\"sys\").modules[__name__]");
            return;
        }
        match call.obj.local_name() {
            Some("Structural") if call.attr_name.is_none() => {
                self.load_module_if_not("_erg_type");
                out.push_str("StructuralType");
                return self.write_args(call.args, false, Enclosure::Paren, out);
            }
            // `ListIterator(Int)`: Python's class takes no parameters
            Some(
                name @ ("ListIterator" | "SetIterator" | "DictItems" | "DictKeys" | "DictValues"),
            ) if call.attr_name.is_none() => {
                let name = match name {
                    "ListIterator" => "list_iterator",
                    "SetIterator" => "set_iterator",
                    "DictItems" => "dict_items",
                    "DictKeys" => "dict_keys",
                    _ => "dict_values",
                };
                out.push_str(self.load_runtime_name(name).unwrap());
                return;
            }
            _ => {}
        }
        if Self::is_jump_call(&call, "yield") {
            let mut args = call.args;
            out.push_str("(yield ");
            match args.try_remove(0) {
                Some(value) => self.write_expr(value, out),
                None => out.push_str("None"),
            }
            out.push(')');
            return;
        }
        let is_type_app = match &call.attr_name {
            // `Box.new(...)`: `Box` is a type to apply, its `new` is not
            Some(attr) => attr.ref_t().is_poly_meta_type(),
            None => {
                call.obj.ref_t().is_poly_meta_type() && call.obj.local_name() != Some("classof")
            }
        };
        let enc = if is_type_app {
            Enclosure::Bracket
        } else {
            Enclosure::Paren
        };
        let is_py_api = if let Some(attr) = &call.attr_name {
            let is_py_api = attr.is_py_api();
            if let Some(name) = debind(attr) {
                self.write_patch_method(&call.obj, &name, out);
                out.push('(');
                // `1.foo()`: the receiver is the first argument of the patch's
                // function; `P1.foo(1)`: the patch only names the function, and
                // the receiver is among the arguments already
                if !call.obj.ref_t().is_patch() {
                    self.write_expr(*call.obj, out);
                    out.push_str(", ");
                }
                self.write_args(call.args, is_py_api, Enclosure::None, out);
                out.push(')');
                return;
            }
            is_py_api
        } else {
            call.obj.is_py_api()
        };
        out.push('(');
        self.write_expr(*call.obj, out);
        out.push(')');
        if let Some(attr) = call.attr_name {
            out.push('.');
            out.push_str(&Self::transpile_attr_ident(attr));
        }
        self.write_args(call.args, is_py_api, enc, out);
    }

    fn write_args(&mut self, mut args: Args, is_py_api: bool, enc: Enclosure, out: &mut String) {
        out.push(enc.open());
        while let Some(arg) = args.try_remove_pos(0) {
            self.write_expr(arg.expr, out);
            out.push(',');
        }
        if let Some(var_args) = args.var_args.take() {
            out.push('*');
            self.write_expr(var_args.expr, out);
            out.push(',');
        }
        while let Some(arg) = args.try_remove_kw(0) {
            // the parameter is named by `param_name`, so the keyword is too; a
            // Python API's keywords are its own
            if is_py_api {
                out.push_str(&arg.keyword.content);
            } else {
                out.push_str(&param_name(&arg.keyword.content));
            }
            out.push('=');
            self.write_expr(arg.expr, out);
            out.push(',');
        }
        if let Some(kw_var) = args.kw_var.take() {
            out.push_str("**");
            self.write_expr(kw_var.expr, out);
            out.push(',');
        }
        out.push(enc.close());
    }

    fn transpile_ident(ident: Identifier) -> String {
        if &ident.inspect()[..] == "Self" {
            // the class being defined (or its constructor), by the class's name
            let ty = ident
                .vi
                .t
                .singleton_value()
                .and_then(|tp| <&Type>::try_from(tp).ok())
                .or_else(|| ident.vi.t.return_t());
            if let Some(ty) = ty {
                let name = ty.local_name();
                return Self::transpile_name(&ident.vi.vis.modifier, &name, &ident.vi);
            }
        }
        Self::transpile_name(ident.vis(), ident.inspect(), &ident.vi)
    }

    /// An attribute (a record field, a class member): a private one is named
    /// by [`private_attr_name`], not per definition.
    fn transpile_attr_ident(ident: Identifier) -> String {
        // restricted (`::[<: Self]x`) counts as private here: the record
        // literal that fills it is written with private attributes
        if !ident.vis().is_public() && ident.vi.py_name.is_none() && &ident.inspect()[..] != "_" {
            private_attr_name(ident.inspect())
        } else {
            Self::transpile_ident(ident)
        }
    }

    /// A field of a record. Unlike that of a class, a private one has a plain name, as in
    /// the bytecode backend: a pattern (`{x; y}`) matches a record by the names alone.
    fn transpile_field_ident(ident: Identifier) -> String {
        if !ident.vis().is_public() && ident.vi.py_name.is_none() {
            param_name(ident.inspect())
        } else {
            Self::transpile_ident(ident)
        }
    }

    fn is_record_type(t: &Type) -> bool {
        match t {
            Type::Ref(t) | Type::RefMut { before: t, .. } => Self::is_record_type(t),
            _ => match t.union_types() {
                Some(types) => types.iter().all(Self::is_record_type),
                None => t.is_record(),
            },
        }
    }

    fn transpile_name(vis: &VisibilityModifier, name: &Str, vi: &VarInfo) -> String {
        if let Some(py_name) = &vi.py_name {
            return demangle(py_name);
        }
        // A public raw identifier (`'test_one'`, `'name'!`) is spelled exactly, as in
        // the bytecode backend: `unittest` finds the test by that name. The bytecode
        // backend can name a variable anything; Python source cannot, so `'2t+3'`
        // keeps the escaped spelling.
        // A private one is mangled like any other private name. Spelled exactly, it is
        // a module global under a name the programmer picked to sidestep the compiler's
        // own name checks, so `'Int' = 1` used to overwrite the prelude's `Int` class.
        if vis.is_public()
            && let Some(inner) = name.strip_prefix('\'')
        {
            // `'name'!` is a procedure: the marker sits outside the closing quote.
            // Trimming instead of stripping ate every trailing `!` and `'`.
            let inner = inner.strip_suffix('!').unwrap_or(inner);
            if let Some(inner) = inner.strip_suffix('\'')
                && is_py_identifier(inner)
            {
                return inner.to_string();
            }
        }
        let name = replace_non_symbolic(name);
        if vis.is_public() || &name == "_" {
            name.to_string()
        } else if vi.is_parameter() {
            // a keyword argument (`write_args`) and a `**kwargs` key have to
            // match the parameter
            param_name(&name)
        } else {
            let def_line = vi.def_loc.loc.ln_begin().unwrap_or(0);
            let def_col = vi.def_loc.loc.col_begin().unwrap_or(0);
            let line_mangling = match (def_line, def_col) {
                (0, 0) => "".to_string(),
                (0, _) => format!("_C{def_col}"),
                (_, 0) => format!("_L{def_line}"),
                (_, _) => format!("_L{def_line}_C{def_col}"),
            };
            format!("{name}{line_mangling}")
        }
    }

    /// The body of a subroutine, with what its parameters are destructured into
    /// (`f([a, b]) = ...`) bound at the top.
    fn body_with_binds(params: &mut Params, body: Block) -> Block {
        let binds =
            std::mem::take(&mut params.guards)
                .into_iter()
                .filter_map(|guard| match guard {
                    GuardClause::Bind(def) => Some(Expr::Def(def)),
                    GuardClause::Condition(_) => None,
                });
        Block::new(binds.chain(body).collect())
    }

    /// The parameters in Erg's order: `non_defaults, *var_params, defaults,
    /// **kw_var_params`. Python reads the same order the same way -- a default after
    /// `*args` is keyword-only, which is what a call can pass it as -- so writing the
    /// defaults first would bind `f(1, 2, 3)` of `f(a, *args, b := 10)` to `b = 2`.
    fn write_params(&mut self, params: Params, out: &mut String) {
        for non_default in params.non_defaults {
            self.write_param_name(non_default, out);
            out.push(',');
        }
        if let Some(var_params) = params.var_params {
            out.push('*');
            self.write_param_name(*var_params, out);
            out.push(',');
        }
        for default in params.defaults {
            self.write_param_name(default.sig, out);
            out.push_str(" = ");
            self.write_expr(default.default_val, out);
            out.push(',');
        }
        if let Some(kw_var_params) = params.kw_var_params {
            out.push_str("**");
            self.write_param_name(*kw_var_params, out);
            out.push(',');
        }
    }

    fn write_param_name(&mut self, param: NonDefaultParamSignature, out: &mut String) {
        match param.raw.pat {
            // `_` names a parameter whose value is discarded, and stays `_`
            // everywhere else; Python has no such spelling and rejects the
            // name twice in one signature (`__exit__ self, _, _, _`)
            ParamPattern::VarName(name) if &name.inspect()[..] == "_" => {
                write!(out, "_{}", self.fresh_var_n).unwrap();
                self.fresh_var_n += 1;
            }
            // `ref self` / `ref! self` name the parameter like a plain one
            ParamPattern::VarName(name) | ParamPattern::Ref(name) | ParamPattern::RefMut(name) => {
                out.push_str(&Self::transpile_name(
                    &VisibilityModifier::Private,
                    name.inspect(),
                    &param.vi,
                ));
            }
            ParamPattern::Discard(_) => {
                write!(out, "_{}", self.fresh_var_n).unwrap();
                self.fresh_var_n += 1;
            }
            other => todo!("transpiling the parameter pattern {other}"),
        }
    }

    /// Whether `expr` is written as a statement, which has no value in Python
    fn is_stmt(expr: &Expr) -> bool {
        matches!(expr, Expr::Call(call) if Self::is_stmt_call(call))
    }

    fn is_stmt_call(call: &Call) -> bool {
        call.attr_name.is_none()
            && matches!(
                call.obj.local_name(),
                Some("assert" | "Del" | "for" | "for!" | "while" | "while!")
            )
    }

    /// `f::return x` / `f.yield x`
    fn is_jump_call(call: &Call, kind: &str) -> bool {
        call.attr_name
            .as_ref()
            .is_some_and(|attr| &attr.inspect()[..] == kind)
            && (kind == "yield" || call.obj.ref_t().is_callable())
    }

    /// Whether a `return` (or a `?`, or a `yield`) in `expr` is one of the function that `expr` is
    /// written in. The blocks of a control structure belong to that function, as they do
    /// in the bytecode backend.
    fn jumps(expr: &Expr) -> bool {
        let any = |args: &Args| {
            args.pos_args.iter().any(|arg| Self::jumps(&arg.expr))
                || args.var_args.iter().any(|arg| Self::jumps(&arg.expr))
                || args.kw_args.iter().any(|arg| Self::jumps(&arg.expr))
                || args.kw_var.iter().any(|arg| Self::jumps(&arg.expr))
        };
        match expr {
            Expr::Call(call) => {
                let is_control = call.attr_name.is_none()
                    && match call.obj.local_name() {
                        Some("if" | "if!" | "match" | "match!" | "with!") => true,
                        // a body that is a function hands its `return` out
                        Some("for" | "for!" | "while" | "while!") => true,
                        _ => false,
                    };
                Self::is_jump_call(call, "return")
                    || Self::is_jump_call(call, "yield")
                    || Self::jumps(&call.obj)
                    || any(&call.args)
                    || is_control
                        && call.args.pos_args.iter().any(|arg| match &arg.expr {
                            Expr::Lambda(block) => block.body.iter().any(Self::jumps),
                            _ => false,
                        })
            }
            Expr::BinOp(bin) => Self::jumps(&bin.lhs) || Self::jumps(&bin.rhs),
            Expr::UnaryOp(unary) => unary.op.is(TokenKind::Try) || Self::jumps(&unary.expr),
            Expr::TypeAsc(tasc) => Self::jumps(&tasc.expr),
            Expr::Accessor(Accessor::Attr(attr)) => Self::jumps(&attr.obj),
            Expr::Def(def) => {
                matches!(def.sig, Signature::Var(_)) && def.body.block.iter().any(Self::jumps)
            }
            Expr::ReDef(redef) => redef.block.iter().any(Self::jumps),
            Expr::List(List::Normal(list)) => any(&list.elems),
            Expr::List(List::WithLength(list)) => {
                Self::jumps(&list.elem) || list.len.iter().any(|len| Self::jumps(len))
            }
            Expr::Tuple(Tuple::Normal(tuple)) => any(&tuple.elems),
            Expr::Set(Set::Normal(set)) => any(&set.elems),
            Expr::Set(Set::WithLength(set)) => Self::jumps(&set.elem),
            Expr::Dict(Dict::Normal(dict)) => dict
                .kvs
                .iter()
                .any(|kv| Self::jumps(&kv.key) || Self::jumps(&kv.value)),
            Expr::Record(rec) => rec
                .attrs
                .iter()
                .any(|attr| attr.body.block.iter().any(Self::jumps)),
            Expr::Compound(block) => block.iter().any(Self::jumps),
            _ => false,
        }
    }

    /// Whether `expr` has to be written as a statement because of a `return` in it
    fn is_jump_stmt(expr: &Expr) -> bool {
        match expr {
            Expr::Call(call) if Self::is_jump_call(call, "return") => true,
            Expr::Call(call) if call.attr_name.is_none() => {
                matches!(
                    call.obj.local_name(),
                    Some(
                        "if" | "if!"
                            | "match"
                            | "match!"
                            | "with!"
                            | "assert"
                            | "for"
                            | "for!"
                            | "while"
                            | "while!"
                    )
                ) && Self::jumps(expr)
            }
            // the right side may not be evaluated
            Expr::BinOp(bin) => {
                matches!(bin.op.kind, TokenKind::AndOp | TokenKind::OrOp) && Self::jumps(&bin.rhs)
            }
            _ => false,
        }
    }

    /// Writes a line. What it needs defined goes above it, and belongs to this block, not
    /// to the one the statement is nested in.
    fn write_line(&mut self, out: &mut String, write: impl FnOnce(&mut Self, &mut String)) {
        let outer = std::mem::take(&mut self.pending);
        let mut line = String::new();
        write(self, &mut line);
        for stmt in std::mem::replace(&mut self.pending, outer) {
            out.push_str(&stmt);
        }
        if !line.is_empty() {
            push_indent(out, self.level);
            out.push_str(&line);
            out.push('\n');
        }
    }

    /// The statement form of `is_jump_stmt`. Gives back what has no other form than the
    /// usual one.
    fn write_jump_stmt(
        &mut self,
        expr: Expr,
        op: &LastLineOperation,
        out: &mut String,
    ) -> Option<Expr> {
        let mut call = match expr {
            Expr::Call(call) => call,
            Expr::BinOp(bin) => {
                let tmp = match op {
                    StoreTmp(tmp) => tmp.clone(),
                    _ => {
                        self.fresh_var_n += 1;
                        Str::from(format!("jump_tmp_{}__", self.fresh_var_n - 1))
                    }
                };
                let not = if bin.op.is(TokenKind::OrOp) {
                    "not "
                } else {
                    ""
                };
                self.write_stmt(*bin.lhs, &StoreTmp(tmp.clone()), out);
                push_indent(out, self.level);
                *out += &format!("if {not}{tmp}:\n");
                self.write_block(Block::new(vec![*bin.rhs]), StoreTmp(tmp.clone()), out);
                if op.is_return() {
                    push_indent(out, self.level);
                    *out += &format!("return {tmp}\n");
                }
                return None;
            }
            other => return Some(other),
        };
        if Self::is_jump_call(&call, "return") {
            self.write_line(out, |generator, line| {
                line.push_str("return ");
                if generator.is_loop_body {
                    generator.load_builtin_controls_if_not();
                    line.push_str("early_exit__(");
                }
                match call.args.try_remove(0) {
                    Some(value) => generator.write_expr(value, line),
                    None => line.push_str("None"),
                }
                if generator.is_loop_body {
                    line.push(')');
                }
            });
            return None;
        }
        match call.obj.local_name() {
            Some("if" | "if!") => {
                let cond = call.args.remove(0);
                self.write_line(out, |generator, line| {
                    line.push_str("if ");
                    generator.write_raw_expr(cond, line);
                    line.push(':');
                });
                self.write_block(Self::branch_block(call.args.remove(0)), op.clone(), out);
                let else_block = call.args.try_remove(0).map(Self::branch_block);
                if else_block.is_some() || op.is_store_tmp() {
                    push_indent(out, self.level);
                    out.push_str("else:\n");
                }
                match (else_block, op) {
                    (Some(block), _) => self.write_block(block, op.clone(), out),
                    (None, StoreTmp(tmp)) => {
                        push_indent(out, self.level + 1);
                        *out += &format!("{tmp} = None\n");
                    }
                    // a block that returns its value has nothing after this
                    (None, _) => {}
                }
            }
            Some("match" | "match!") => {
                let subject = format!("match_subject_{}__", self.fresh_var_n);
                self.fresh_var_n += 1;
                let target = call.args.remove(0);
                self.write_line(out, |generator, line| {
                    *line += &format!("{subject} = ");
                    generator.write_expr(target, line);
                });
                let arms = Self::match_arms(call.args);
                if let Some(patterns) = Self::literal_patterns(&arms) {
                    self.write_literal_arms(arms, patterns, &subject, op, out);
                } else {
                    // a loop only to have something that an arm can leave
                    push_indent(out, self.level);
                    out.push_str("while True:\n");
                    self.level += 1;
                    self.write_match_arms(arms, &subject, op, "break\n", out);
                    self.level -= 1;
                }
            }
            Some("with!") if matches!(call.args.get(1), Some(Expr::Lambda(_))) => {
                let obj = call.args.remove(0);
                let Expr::Lambda(mut block) = call.args.remove(0) else {
                    unreachable!()
                };
                self.write_line(out, |generator, line| {
                    line.push_str("with ");
                    generator.write_expr(obj, line);
                    if let Some(name) = Self::match_param_name(&block.params) {
                        *line += &format!(" as {name}");
                    }
                    line.push(':');
                });
                let body = Self::body_with_binds(&mut block.params, block.body);
                self.write_block(body, op.clone(), out);
            }
            _ => return Some(Expr::Call(call)),
        }
        None
    }

    /// Write a chunk of a block. Only here can it be a statement.
    fn write_chunk(&mut self, chunk: Expr, is_discarded: bool, out: &mut String) {
        let mut call = match chunk {
            Expr::Call(call) if Self::is_stmt_call(&call) => call,
            // `x: Int` only declares `x`
            Expr::TypeAsc(tasc)
                if is_discarded
                    && !tasc.spec.kind().is_force_cast()
                    && matches!(tasc.expr.as_ref(), Expr::Accessor(_)) =>
            {
                return;
            }
            // The value of a block is not wrapped here but where it is used, as in
            // `PyCodeGenerator::emit_chunk`: the type of an `if` may leave out the `None`
            // of a branch, which the type of the subroutine has.
            other => return self.write_raw_expr(other, out),
        };
        match call.obj.local_name() {
            Some("assert") => {
                out.push_str("assert ");
                self.write_raw_expr(call.args.remove(0), out);
                if let Some(msg) = call.args.try_remove(0) {
                    out.push_str(", ");
                    self.write_expr(msg, out);
                }
            }
            Some("for" | "for!") => self.write_for(call, out),
            Some("while" | "while!") => self.write_while(call, out),
            _ => self.write_call(call, out),
        }
    }

    fn write_block(&mut self, block: Block, last_op: LastLineOperation, out: &mut String) {
        let start = out.len();
        let is_empty = block.is_empty();
        self.level += 1;
        self.write_stmts(block, last_op, out);
        // only declarations
        if out.len() == start && !is_empty {
            push_indent(out, self.level);
            out.push_str("pass\n");
        }
        self.level -= 1;
    }

    fn write_stmts(&mut self, block: Block, last_op: LastLineOperation, out: &mut String) {
        let last = block.len().saturating_sub(1);
        for (i, chunk) in block.into_iter().enumerate() {
            let op = if i == last { &last_op } else { &Discard };
            self.write_stmt(chunk, op, out);
        }
    }

    fn write_stmt(&mut self, mut chunk: Expr, op: &LastLineOperation, out: &mut String) {
        if Self::is_jump_stmt(&chunk) {
            match self.write_jump_stmt(chunk, op, out) {
                Some(usual) => chunk = usual,
                None => return,
            }
        }
        if let Expr::Compound(block) = chunk {
            return self.write_stmts(block, op.clone(), out);
        }
        let is_stmt = Self::is_stmt(&chunk);
        self.write_line(out, |generator, line| {
            match op {
                Return if !is_stmt => line.push_str("return "),
                StoreTmp(tmp) if !is_stmt => *line += &format!("{tmp} = "),
                _ => {}
            }
            let start = line.len();
            generator.write_chunk(chunk, matches!(op, Discard), line);
            if line.len() == start {
                line.clear();
            }
        });
        // what a statement is worth
        if let (true, StoreTmp(tmp)) = (is_stmt, op) {
            push_indent(out, self.level);
            *out += &format!("{tmp} = None\n");
        }
    }

    fn write_lambda(&mut self, lambda: Lambda, out: &mut String) {
        let outer_body = std::mem::replace(&mut self.is_loop_body, false);
        self.write_lambda_named(lambda, out);
        self.is_loop_body = outer_body;
    }

    fn write_lambda_named(&mut self, lambda: Lambda, out: &mut String) {
        self.subr_names
            .push(Str::from(format!("<lambda_{}>", lambda.id)));
        self.write_lambda_func(lambda, out);
        self.subr_names.pop();
    }

    fn write_lambda_func(&mut self, mut lambda: Lambda, out: &mut String) {
        lambda.body = Self::body_with_binds(&mut lambda.params, lambda.body);
        if lambda.body.len() == 1 {
            // One chunk can be the body of a Python `lambda` -- unless writing
            // it asks for statements of its own (a multi-line `if` becomes a
            // function), which no `lambda` can hold. That is only known once
            // it is written, so it is written aside first.
            let outer = std::mem::take(&mut self.pending);
            let mut expr = String::new();
            self.level += 1;
            self.write_raw_expr(lambda.body.remove(0), &mut expr);
            self.level -= 1;
            let needed = std::mem::replace(&mut self.pending, outer);
            if needed.is_empty() {
                out.push_str("(lambda ");
                self.write_params(lambda.params, out);
                out.push(':');
                out.push_str(&expr);
                out.push(')');
                return;
            }
            let name = format!("lambda_{}__", self.fresh_var_n);
            self.fresh_var_n += 1;
            let mut code = String::new();
            push_indent(&mut code, self.level);
            code += &format!("def {name}(");
            self.write_params(lambda.params, &mut code);
            code += "):\n";
            for stmt in needed {
                code.push_str(&stmt);
            }
            push_indent(&mut code, self.level + 1);
            code += "return ";
            code.push_str(&expr);
            code.push('\n');
            self.pending.push(code);
            out.push_str(&name);
            return;
        }
        let name = format!("lambda_{}__", self.fresh_var_n);
        self.fresh_var_n += 1;
        let mut code = String::new();
        push_indent(&mut code, self.level);
        code += &format!("def {name}(");
        self.write_params(lambda.params, &mut code);
        code += "):\n";
        self.write_block(lambda.body, Return, &mut code);
        self.pending.push(code);
        out.push_str(&name);
    }

    /// `T = Trait {.f = Self -> Int}`: a class with an abstract method for each
    /// requirement (`PyCodeGenerator::emit_trait_block`)
    fn write_trait_def(&mut self, mut def: Def, out: &mut String) {
        if !self.abc_loaded {
            self.abc_loaded = true;
            self.prelude +=
                "from abc import ABCMeta as ABCMeta__, abstractmethod as abstractmethod__\n";
        }
        let is_structural = def.def_kind().is_structural_trait();
        let Expr::Call(mut trait_call) = def.body.block.remove(0) else {
            unreachable!()
        };
        if is_structural && let Some(Expr::Call(inner)) = trait_call.args.remove_left_or_key("Type")
        {
            trait_call = inner;
        }
        let is_poly = def.sig.ident().ref_t().is_poly_meta_type();
        let name = Self::transpile_ident(def.sig.into_ident());
        *out += &format!("class {name}(metaclass=ABCMeta__):\n");
        let attrs = match trait_call.args.remove_left_or_key("Requirement") {
            Some(Expr::Record(req)) => req.attrs.into_iter().collect(),
            _ => vec![],
        };
        if is_poly {
            // `It[Int]`, as in `write_classdef`
            self.load_module_if_not("_erg_type");
            push_indent(out, self.level + 1);
            out.push_str("__class_getitem__ = classmethod(GenericAlias)\n");
        } else if attrs.is_empty() {
            push_indent(out, self.level + 1);
            out.push_str("pass\n");
        }
        for attr in attrs {
            let name = Self::transpile_attr_ident(attr.sig.into_ident());
            push_indent(out, self.level + 1);
            out.push_str("@abstractmethod__\n");
            push_indent(out, self.level + 1);
            *out += &format!("def {name}(): return None\n");
        }
    }

    fn write_def(&mut self, mut def: Def, out: &mut String) {
        if def.def_kind().is_trait() {
            return self.write_trait_def(def, out);
        }
        match def.sig {
            Signature::Var(var) => {
                // `n as Int! = !1`: the value is converted to the class it is cast to
                let cast = var
                    .t_spec
                    .as_ref()
                    .filter(|spec| spec.kind().is_force_cast())
                    .and_then(|_| def.body.block.last())
                    .and_then(|last| mutable_cast_class(&var.ident.vi.t, last.ref_t()));
                out.push_str(&Self::transpile_ident(var.ident));
                out.push_str(" = ");
                if let Some(class) = cast {
                    self.load_builtin_types_if_not();
                    out.push_str(class);
                    out.push('(');
                }
                self.write_value_block(def.body.block, out);
                if cast.is_some() {
                    out.push(')');
                }
            }
            Signature::Subr(mut subr) => {
                def.body.block = Self::body_with_binds(&mut subr.params, def.body.block);
                // `Override` and `Inheritable` are checked at compile time and
                // mean nothing at run time. The set has no order of its own;
                // sorting keeps the output the same from one run to the next.
                let mut decos = subr
                    .decorators
                    .into_iter()
                    .filter(|deco| {
                        !matches!(deco.show_acc().as_deref(), Some("Override" | "Inheritable"))
                    })
                    .map(|deco| (deco.loc(), self.expr_to_string(deco)))
                    .collect::<Vec<_>>();
                // `decorators` is a set; the order they compose in is the order they were
                // written in, which is what their locations say. Sorting the *text* put
                // `@staticmethod` under `@functools.cache` and changed what the two mean.
                decos.sort_by_key(|(loc, _)| (loc.ln_begin(), loc.col_begin()));
                for (_, deco) in decos {
                    out.push('@');
                    out.push_str(&deco);
                    out.push('\n');
                    push_indent(out, self.level);
                }
                let outer_body = std::mem::replace(&mut self.is_loop_body, false);
                let outer_host = self.loop_host.take();
                self.subr_names.push(subr.ident.inspect().clone());
                out.push_str("def ");
                out.push_str(&Self::transpile_ident(subr.ident));
                out.push('(');
                self.write_params(subr.params, out);
                out.push_str("):\n");
                self.write_block(def.body.block, Return, out);
                self.subr_names.pop();
                self.is_loop_body = outer_body;
                self.loop_host = outer_host;
            }
            Signature::Glob(_) => todo!(),
        }
    }

    /// The expression the superclass of a `Subclass` is referred to by: the `Super`
    /// argument of `Inherit` when it is a name (or `B(Int)`), else the class's own name.
    fn sup_class_expr(obj: &GenTypeObj, require_or_sup: Option<Box<Expr>>) -> Option<Expr> {
        let GenTypeObj::Subclass(sub) = obj else {
            return None;
        };
        require_or_sup
            .and_then(|expr| expr.into_class_acc(sub.sup.typ()))
            .or_else(|| Expr::try_from_type(sub.sup.typ().derefine()).ok())
    }

    /// `class C(Base):` with the `__init__` and `new` the bytecode backend
    /// generates (`PyCodeGenerator::emit_class_block`).
    fn write_classdef(&mut self, mut classdef: ClassDef, body: &mut String) {
        let class_name = Self::transpile_ident(classdef.sig.ident().clone());
        let is_subclass = matches!(classdef.obj.as_ref(), GenTypeObj::Subclass(_));
        // `Y = Inherit X` => `class Y(X)`; `N = Inherit 1..10` => `class N(Nat)`.
        // A subclass is one at run time too: it has the superclass's methods, and
        // `isinstance` agrees with the type checker.
        let sup = Self::sup_class_expr(classdef.obj.as_ref(), classdef.require_or_sup.take());
        let sup_name = sup
            .clone()
            .map(|sup| self.expr_to_string(sup))
            .unwrap_or_default();
        writeln!(body, "class {class_name}({sup_name}):").unwrap();
        // the class body is written aside: a class that inherits its `__init__` and
        // defines nothing of its own leaves it empty, which Python does not accept
        let out = &mut String::new();
        if !classdef.obj.typ().is_monomorphic() {
            // `Box[Int]` at run time forwards to `Box`
            self.load_module_if_not("_erg_type");
            push_indent(out, self.level + 1);
            out.push_str("__class_getitem__ = classmethod(GenericAlias)\n");
        }
        let mut methods = ClassDef::take_all_methods(classdef.methods_list);
        let user_init = methods.user_init_to_inline();
        self.write_init_method(
            &class_name,
            &classdef.constructor,
            user_init,
            is_subclass,
            out,
        );
        match classdef.gen_new {
            GenNew::Defined => {}
            GenNew::FromCall => self.write_new_func(&class_name, &classdef.constructor, out),
            // the type checker gave this `new` the superclass's signature, so the
            // arguments go on as they are and the subclass is made from the object the
            // superclass's `new` built
            GenNew::FromSuper => {
                let sup = if sup.is_some() {
                    &sup_name
                } else {
                    &class_name
                };
                push_indent(out, self.level + 1);
                writeln!(
                    out,
                    "def new(*args, **kwargs): return {class_name}({sup}.new(*args, **kwargs))"
                )
                .unwrap();
            }
        }
        // `__del__!` runs as Python's `__del__`
        if let Some(del) = methods.take_user_del() {
            methods.insert(0, Expr::Def(del));
        }
        // a private method is reached as an attribute, under the attribute's name
        for chunk in methods.iter_mut() {
            if let Expr::Def(def) = chunk {
                let ident = def.sig.ident_mut();
                if !ident.vis().is_public() && ident.vi.py_name.is_none() {
                    let name = private_attr_name(ident.inspect());
                    ident.vi.py_name = Some(Str::from(name));
                }
            }
        }
        self.write_block(methods, Discard, out);
        if out.trim().is_empty() {
            push_indent(out, self.level + 1);
            out.push_str("pass\n");
        }
        body.push_str(out);
    }

    /// `__init__` as the bytecode backend generates it: the constructor's one
    /// parameter is spread over the fields (`Class {rec}`), kept as `base__`
    /// (`Class Int`) or absent (`Class()`); a subclass without one forwards
    /// `*args, **kwargs` to the superclass. The user's `__init__!` body runs
    /// after that.
    fn write_init_method(
        &mut self,
        class_name: &str,
        constructor: &Type,
        user_init: Option<Def>,
        is_subclass: bool,
        out: &mut String,
    ) {
        let first = constructor
            .non_default_params()
            .and_then(|params| params.first())
            .cloned();
        // A subclass that adds no field of its own and has no `__init__!` body needs no
        // `__init__` at all: Python's inheritance already forwards to the superclass's.
        // The forwarder that used to be written could not name the class it belongs to
        // -- `super(type(self), self)` is the *instance's* class, so a third class down
        // the chain called the same frame again and recursed until the stack ran out.
        if is_subclass && first.is_none() && user_init.is_none() {
            return;
        }
        // the user's body refers to `self` by the name its parameter got
        let self_name = user_init
            .as_ref()
            .and_then(|def| def.sig.params())
            .and_then(|params| params.non_defaults.first())
            .and_then(|param| match &param.raw.pat {
                ParamPattern::VarName(name) => Some(Self::transpile_name(
                    &VisibilityModifier::Private,
                    name.inspect(),
                    &param.vi,
                )),
                _ => None,
            })
            .unwrap_or_else(|| "self".to_string());
        // The receiver's name comes from the user, so the names made up here step aside:
        // `__init__! param__` wrote `def __init__(param__, param__)`, a `SyntaxError`
        // that made the whole module unloadable.
        let distinct = |name: &str| {
            let mut name = name.to_string();
            while name == self_name {
                name.push('_');
            }
            name
        };
        let (param__, args, kwargs) = (distinct("param__"), distinct("args"), distinct("kwargs"));
        let body_level = self.level + 2;
        let mut body = String::new();
        push_indent(out, self.level + 1);
        if is_subclass && first.is_none() {
            writeln!(out, "def __init__({self_name}, *{args}, **{kwargs}):").unwrap();
            push_indent(&mut body, body_level);
            // the class being defined, not `type(self)`: the latter is the *instance's*
            // class, so a third class down the chain inherits this frame and calls it
            // again forever
            writeln!(
                body,
                "super({class_name}, {self_name}).__init__(*{args}, **{kwargs})"
            )
            .unwrap();
        } else if let Some(param) = first {
            writeln!(out, "def __init__({self_name}, {param__}):").unwrap();
            match param.typ() {
                Type::Record(rec) => {
                    for field in rec.keys() {
                        let name = if !field.vis.is_public() {
                            private_attr_name(&field.symbol)
                        } else {
                            replace_non_symbolic(&field.symbol)
                        };
                        push_indent(&mut body, body_level);
                        // the argument is a record: see `transpile_field_ident`
                        let source = if field.vis.is_public() {
                            name.clone()
                        } else {
                            param_name(&field.symbol)
                        };
                        writeln!(body, "{self_name}.{name} = {param__}.{source}").unwrap();
                    }
                }
                _ => {
                    push_indent(&mut body, body_level);
                    writeln!(body, "{self_name}.base__ = {param__}").unwrap();
                }
            }
        } else {
            writeln!(out, "def __init__({self_name}):").unwrap();
        }
        if let Some(init) = user_init {
            self.level += 1;
            self.subr_names.push("__init__".into());
            self.write_block(init.body.block, Discard, &mut body);
            self.subr_names.pop();
            self.level -= 1;
        }
        if body.is_empty() {
            push_indent(&mut body, body_level);
            body.push_str("pass\n");
        }
        out.push_str(&body);
    }

    /// `new`, when the class does not define one: the constructor's
    /// parameters, passed on to the class.
    fn write_new_func(&mut self, class_name: &str, constructor: &Type, out: &mut String) {
        // FIXME: var params, default params, kw var params (as the bytecode backend)
        let params = constructor
            .non_default_params()
            .map(|params| {
                (0..params.len())
                    .map(|i| format!("param{i}__"))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
            .join(", ");
        push_indent(out, self.level + 1);
        writeln!(out, "def new({params}): return {class_name}({params})").unwrap();
    }

    fn write_patchdef(&mut self, patch_def: PatchDef, out: &mut String) {
        for chunk in patch_def.methods.into_iter() {
            let mut def = match chunk {
                Expr::Def(def) => def,
                // a doc comment
                Expr::Literal(_) => continue,
                other => unreachable!("not a method: {other}"),
            };
            let name = format!(
                "{}{}",
                patch_def.sig.ident().to_string_notype(),
                def.sig.ident().to_string_notype(),
            );
            let name = demangle(&name);
            def.sig.ident_mut().raw.name = VarName::from_str(Str::from(name));
            push_indent(out, self.level);
            self.write_def(def, out);
            out.push('\n');
        }
    }

    fn write_attrdef(&mut self, redef: ReDef, out: &mut String) {
        // an assignment target: no class wrapper (`Nat(x) = ...` is not Python)
        match redef.attr {
            Accessor::Ident(ident) => out.push_str(&Self::transpile_ident(ident)),
            Accessor::Attr(attr) => {
                out.push('(');
                self.write_expr(*attr.obj, out);
                out.push_str(").");
                out.push_str(&Self::transpile_attr_ident(attr.ident));
            }
        }
        out.push_str(" = ");
        self.write_value_block(redef.block, out);
    }
}

#[derive(Debug, Default)]
pub struct JsonGenerator {
    cfg: ErgConfig,
    binds: HashMap<AbsLocation, ValueObj>,
    errors: CompileErrors,
}

impl JsonGenerator {
    pub fn new(cfg: ErgConfig) -> Self {
        Self {
            cfg,
            binds: HashMap::new(),
            errors: CompileErrors::empty(),
        }
    }

    pub fn transpile(&mut self, hir: HIR) -> CompileResult<Json> {
        // a private definition is not written
        let code = hir
            .module
            .into_iter()
            .map(|chunk| self.transpile_expr(chunk))
            .filter(|code| !code.is_empty())
            .collect::<Vec<_>>()
            .join(",\n");
        if self.errors.is_empty() {
            Ok(Json {
                filename: hir.name,
                code: format!("{{\n{code}\n}}"),
            })
        } else {
            Err(self.errors.take_all().into())
        }
    }

    fn value_to_json(value: &ValueObj) -> String {
        let join = |values: &[ValueObj]| {
            let values = values.iter().map(Self::value_to_json);
            format!("[{}]", values.collect::<Vec<_>>().join(", "))
        };
        match value {
            ValueObj::Str(s) => Self::str_to_json(s),
            ValueObj::Bool(b) => b.to_string(),
            ValueObj::None => "null".to_string(),
            ValueObj::Ratio(n, d) => (*n as f64 / *d as f64).to_string(),
            ValueObj::List(values) | ValueObj::Tuple(values) => join(values),
            ValueObj::Dict(dict) => {
                let kvs = dict.iter().map(|(k, v)| {
                    format!("{}: {}", Self::value_to_json(k), Self::value_to_json(v))
                });
                format!("{{{}}}", kvs.collect::<Vec<_>>().join(", "))
            }
            ValueObj::Record(rec) => {
                let kvs = rec.iter().map(|(k, v)| {
                    format!(
                        "{}: {}",
                        Self::str_to_json(&k.symbol),
                        Self::value_to_json(v)
                    )
                });
                format!("{{{}}}", kvs.collect::<Vec<_>>().join(", "))
            }
            other => other.to_string(),
        }
    }

    /// The escapes `write_str_lit` uses are JSON's too
    fn str_to_json(s: &str) -> String {
        let mut code = String::new();
        PyScriptGenerator::write_str_lit(s, &mut code);
        code
    }

    fn not_const(&mut self, loc: Location) -> String {
        self.errors.push(CompileError::not_const_expr(
            self.cfg.input.clone(),
            line!() as usize,
            loc,
            "".into(),
        ));
        "".to_string()
    }

    fn expr_into_value(&self, expr: Expr) -> Option<ValueObj> {
        match expr {
            Expr::List(List::Normal(lis)) => {
                let mut vals = vec![];
                for elem in lis.elems.pos_args {
                    let val = self.expr_into_value(elem.expr)?;
                    vals.push(val);
                }
                Some(ValueObj::List(vals.into()))
            }
            Expr::List(List::WithLength(lis)) => {
                let len = lis
                    .len
                    .and_then(|len| self.expr_into_value(*len))
                    .and_then(|v| usize::try_from(&v).ok())?;
                let vals = vec![self.expr_into_value(*lis.elem)?; len];
                Some(ValueObj::List(vals.into()))
            }
            Expr::Tuple(Tuple::Normal(tup)) => {
                let mut vals = vec![];
                for elem in tup.elems.pos_args {
                    let val = self.expr_into_value(elem.expr)?;
                    vals.push(val);
                }
                Some(ValueObj::Tuple(vals.into()))
            }
            Expr::Dict(Dict::Normal(dic)) => {
                let mut kvs = dict! {};
                for kv in dic.kvs {
                    let key = self.expr_into_value(kv.key)?;
                    let val = self.expr_into_value(kv.value)?;
                    kvs.insert(key, val);
                }
                Some(ValueObj::Dict(kvs))
            }
            Expr::Record(rec) => {
                let mut attrs = dict! {};
                for mut attr in rec.attrs {
                    let field = Field::from(attr.sig.ident());
                    let val = self.expr_into_value(attr.body.block.remove(0))?;
                    attrs.insert(field, val);
                }
                Some(ValueObj::Record(attrs))
            }
            Expr::Literal(lit) => Some(lit.value),
            Expr::Accessor(acc) => self.binds.get(&acc.var_info().def_loc).cloned(),
            Expr::BinOp(bin) => {
                let lhs = self.expr_into_value(*bin.lhs)?;
                let rhs = self.expr_into_value(*bin.rhs)?;
                lhs.try_binary(rhs, OpKind::try_from(bin.op.kind).ok()?)
            }
            _ => None,
        }
    }

    fn transpile_def(&mut self, mut def: Def) -> String {
        self.register_def(&def);
        if def.sig.vis().is_public() {
            let expr = self.transpile_expr(def.body.block.remove(0));
            format!("\"{}\": {expr}", def.sig.inspect())
        } else {
            "".to_string()
        }
    }

    fn register_def(&mut self, def: &Def) {
        if let Some(val) = def
            .body
            .block
            .first()
            .cloned()
            .and_then(|expr| self.expr_into_value(expr))
        {
            self.binds.insert(def.sig.ident().vi.def_loc.clone(), val);
        }
    }

    fn transpile_expr(&mut self, expr: Expr) -> String {
        match expr {
            Expr::Literal(lit) => match &lit.value {
                ValueObj::Str(_) | ValueObj::Bool(_) | ValueObj::None => {
                    Self::value_to_json(&lit.value)
                }
                _ => lit.token.content.to_string(),
            },
            Expr::Accessor(acc) => {
                if let Some(val) = self.binds.get(&acc.var_info().def_loc) {
                    Self::value_to_json(val)
                } else {
                    replace_non_symbolic(&acc.to_string())
                }
            }
            Expr::List(list) => match list {
                List::Normal(lis) => {
                    let mut code = "[".to_string();
                    for (i, elem) in lis.elems.pos_args.into_iter().enumerate() {
                        if i > 0 {
                            code += ", ";
                        }
                        code += &self.transpile_expr(elem.expr);
                    }
                    code += "]";
                    code
                }
                // `[x; _]` has no length to write out
                other => {
                    let loc = other.loc();
                    match self.expr_into_value(Expr::List(other)) {
                        Some(value) => Self::value_to_json(&value),
                        None => self.not_const(loc),
                    }
                }
            },
            Expr::Tuple(tup) => match tup {
                Tuple::Normal(tup) => {
                    let mut code = "[".to_string();
                    for (i, elem) in tup.elems.pos_args.into_iter().enumerate() {
                        if i > 0 {
                            code += ", ";
                        }
                        code += &self.transpile_expr(elem.expr);
                    }
                    code += "]";
                    code
                }
            },
            Expr::Record(rec) => {
                let mut code = "".to_string();
                for (i, mut attr) in rec.attrs.into_iter().enumerate() {
                    if i > 0 {
                        code += ", ";
                    }
                    let expr = self.transpile_expr(attr.body.block.remove(0));
                    code += &format!("\"{}\": {expr}", attr.sig.inspect());
                }
                format!("{{{code}}}")
            }
            Expr::Dict(dic) => match dic {
                Dict::Normal(dic) => {
                    let mut code = "".to_string();
                    for (i, kv) in dic.kvs.into_iter().enumerate() {
                        if i > 0 {
                            code += ", ";
                        }
                        code += &format!(
                            "{}: {}",
                            self.transpile_expr(kv.key),
                            self.transpile_expr(kv.value)
                        );
                    }
                    format!("{{{code}}}")
                }
                Dict::Comprehension(other) => todo!("{other}"),
            },
            Expr::Def(def) => self.transpile_def(def),
            other => {
                let loc = other.loc();
                match self.expr_into_value(other) {
                    Some(value) => Self::value_to_json(&value),
                    None => self.not_const(loc),
                }
            }
        }
    }
}
