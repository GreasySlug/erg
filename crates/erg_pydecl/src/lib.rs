//! Generates Erg type declarations from Python type stubs (`.pyi`)
//! and annotated Python sources (`.py`).
//!
//! The entry points are [`convert_pyi_to_decl`] and [`convert_py_to_decl`],
//! which parse Python source with a real Python parser and emit Erg
//! declaration source (the same syntax used by `.d.er` files, without
//! leading-dot visibility markers since all symbols are treated as public).
//!
//! Every generated declaration is validated with the Erg parser; items
//! that fail to parse are dropped instead of poisoning the whole module.
//!
//! Conversion policy (both modes):
//! - Functions are declared pure (`->`). Purity cannot be inferred;
//!   declarations are trusted unconditionally anyway.
//! - Unknown or unsupported annotations map to `Obj`.
//! - `@overload`: the first overload wins.
//! - `if` blocks on `sys.version_info`: the definitions are annotated with
//!   the versions they are for (`@since("3.13")` / `@until("3.12")`), so a
//!   name can have one for each. A class defined more than once has the
//!   annotation on its members too: they are told apart by it.
//! - Other `if` blocks (e.g. `sys.platform`): the first definition of a name
//!   wins, so the `if` branch takes precedence over `else`.
//! - Private names (leading `_`) are skipped; dunder methods are kept.
//!
//! `.py` mode additionally declares every public name it cannot type as
//! `Obj` (see [`convert_py_to_decl`]): a partial declaration set would turn
//! the module "typed" and make its undeclared attributes unresolvable,
//! which would be a regression from the untyped-import `Obj` fallback.

use std::collections::{HashMap, HashSet};
use std::fmt;

use erg_parser::parse::SimpleParser;
use rustpython_parser::Parse;
use rustpython_parser::ast;

mod version;

use version::{Condition, Declared, Versions};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertError(pub String);

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "failed to convert Python source: {}", self.0)
    }
}

impl std::error::Error for ConvertError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SrcKind {
    /// type stub: everything is annotated, bodies are `...`
    #[default]
    Pyi,
    /// ordinary source: partially annotated, must be declared exhaustively
    Py,
}

/// Convert Python type stub (`.pyi`) source into Erg declaration source.
pub fn convert_pyi_to_decl(src: &str) -> Result<String, ConvertError> {
    convert(src, SrcKind::Pyi)
}

/// Convert annotated Python source (`.py`) into Erg declaration source.
///
/// Annotations are converted like in `.pyi` mode; every other public
/// binding (unannotated assignments, imports, `self.attr` assignments in
/// `__init__`) is declared as `Obj`. Modules whose exports cannot be
/// enumerated statically (`from x import *`, module-level `__getattr__`)
/// yield an error; callers should fall back to untyped import.
pub fn convert_py_to_decl(src: &str) -> Result<String, ConvertError> {
    convert(src, SrcKind::Py)
}

fn convert(src: &str, kind: SrcKind) -> Result<String, ConvertError> {
    let suite = ast::Suite::parse(src, "<pydecl>").map_err(|e| ConvertError(e.to_string()))?;
    if kind == SrcKind::Py && has_dynamic_exports(&suite) {
        return Err(ConvertError(
            "module has dynamic exports (star import or module-level __getattr__)".into(),
        ));
    }
    let mut conv = Converter::new(kind);
    conv.collect(&suite);
    collect_rebound(&suite, Versions::ALL, &mut conv.rebound);
    let mut chunks = vec![];
    let mut seen = Declared::default();
    conv.emit_stmts(&suite, Versions::ALL, &mut chunks, &mut seen);
    conv.emit_imported(&mut chunks, &mut seen);
    Ok(assemble(chunks))
}

/// Ordinary modules can create exports the converter cannot see
/// (`from x import *`, module-level `__getattr__`). Declaring such a
/// module would make the invisible attributes unresolvable, so conversion
/// is aborted instead.
fn has_dynamic_exports(stmts: &[ast::Stmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        ast::Stmt::ImportFrom(imp) => imp.names.iter().any(|a| a.name.as_str() == "*"),
        ast::Stmt::FunctionDef(d) => d.name.as_str() == "__getattr__",
        ast::Stmt::If(s) => has_dynamic_exports(&s.body) || has_dynamic_exports(&s.orelse),
        ast::Stmt::Try(s) => {
            has_dynamic_exports(&s.body)
                || has_dynamic_exports(&s.orelse)
                || has_dynamic_exports(&s.finalbody)
                || s.handlers.iter().any(|h| {
                    let ast::ExceptHandler::ExceptHandler(h) = h;
                    has_dynamic_exports(&h.body)
                })
        }
        ast::Stmt::TryStar(s) => {
            has_dynamic_exports(&s.body)
                || has_dynamic_exports(&s.orelse)
                || has_dynamic_exports(&s.finalbody)
                || s.handlers.iter().any(|h| {
                    let ast::ExceptHandler::ExceptHandler(h) = h;
                    has_dynamic_exports(&h.body)
                })
        }
        _ => false,
    })
}

/// One generated declaration (a function/variable line or a whole class block).
struct Chunk {
    text: String,
    /// emitted instead when `text` fails to parse (e.g. a class header
    /// without its members)
    fallback: Option<String>,
}

/// Declares one name with `line` for `versions`.
fn push_line(chunks: &mut Vec<Chunk>, line: &str, versions: Versions) {
    for run in versions.runs() {
        let annotation = run.annotation(Versions::ALL, "");
        chunks.push(Chunk {
            text: format!("{annotation}{line}\n"),
            fallback: None,
        });
    }
}

/// The versions in which a name is bound by an import or an assignment
type Rebound = HashMap<String, Versions>;

/// Imports and aliases are not declared like definitions are, but the name exists:
/// ```python
/// if sys.version_info >= (3, 11):
///     from enum import StrEnum
/// else:
///     class StrEnum(str): ...
/// ```
/// `StrEnum` must not be said to exist until 3.10. It is declared as the class for
/// those versions too, so that it stays usable as a type.
fn collect_rebound(stmts: &[ast::Stmt], versions: Versions, out: &mut Rebound) {
    let mut bind = |name: &str, versions| {
        let bound = or_rebound(out, name, versions);
        out.insert(name.to_string(), bound);
    };
    for stmt in stmts {
        match stmt {
            ast::Stmt::ImportFrom(imp) => {
                for alias in &imp.names {
                    bind(alias.asname.as_ref().unwrap_or(&alias.name), versions);
                }
            }
            ast::Stmt::Import(imp) => {
                for alias in &imp.names {
                    let name = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    bind(name.split('.').next().unwrap_or(name), versions);
                }
            }
            // `x = 1` is declared
            ast::Stmt::Assign(assign) if literal_type(&assign.value).is_none() => {
                for target in &assign.targets {
                    if let ast::Expr::Name(name) = target {
                        bind(name.id.as_str(), versions);
                    }
                }
            }
            // `X: TypeAlias = Y`
            ast::Stmt::AnnAssign(ann) if ann.value.is_some() => {
                if let (ast::Expr::Name(name), "TypeAlias") =
                    (ann.target.as_ref(), deco_name(&ann.annotation))
                {
                    bind(name.id.as_str(), versions);
                }
            }
            _ => {}
        }
    }
    for stmt in stmts {
        if let ast::Stmt::If(if_) = stmt {
            let cond = Condition::of(&if_.test);
            for (body, holds) in [(&if_.body, cond.holds), (&if_.orelse, cond.fails)] {
                let versions = versions.and(holds);
                if !versions.is_empty() {
                    collect_rebound(body, versions, out);
                }
            }
        }
    }
}

fn or_rebound(rebound: &Rebound, name: &str, versions: Versions) -> Versions {
    rebound
        .get(name)
        .map_or(versions, |bound| bound.or(versions))
}

/// What the body of a class declares, each with the versions it is for.
#[derive(Default)]
struct ClassBody {
    members: Vec<(Versions, String)>,
    /// from `__init__`, which is preferred to `__new__`
    init: Vec<(Versions, String)>,
    new: Vec<(Versions, String)>,
    seen: Declared,
    rebound: Rebound,
}

impl ClassBody {
    fn push(&mut self, name: &str, versions: Versions, decl: String) {
        let rest = self
            .seen
            .rest(name, or_rebound(&self.rebound, name, versions));
        self.seen.insert(name, rest);
        self.members.push((rest, decl));
    }
}

fn parses_ok(src: &str) -> bool {
    SimpleParser::parse(src.to_string()).is_ok()
}

/// Join chunks, dropping any that the Erg parser rejects.
fn assemble(chunks: Vec<Chunk>) -> String {
    if chunks.is_empty() {
        return String::new();
    }
    let full = chunks.iter().map(|c| c.text.as_str()).collect::<String>();
    if parses_ok(&full) {
        return full;
    }
    let mut out = String::new();
    for chunk in &chunks {
        if parses_ok(&chunk.text) {
            out.push_str(&chunk.text);
        } else if let Some(fb) = &chunk.fallback
            && parses_ok(fb)
        {
            out.push_str(fb);
        }
    }
    out
}

enum MethodKind {
    /// module-level function or `@staticmethod`
    Plain,
    /// instance method: first param is dropped and re-emitted as `self: Class`
    Instance,
    /// `@classmethod`: first param is dropped
    Class,
    /// `@property` / `@cached_property`: emitted as an attribute
    Property,
}

struct FuncView<'a> {
    name: &'a str,
    args: &'a ast::Arguments,
    returns: Option<&'a ast::Expr>,
    decorators: &'a [ast::Expr],
    body: &'a [ast::Stmt],
    is_async: bool,
}

impl<'a> FuncView<'a> {
    fn from_stmt(stmt: &'a ast::Stmt) -> Option<Self> {
        match stmt {
            ast::Stmt::FunctionDef(d) => Some(FuncView {
                name: d.name.as_str(),
                args: &d.args,
                returns: d.returns.as_deref(),
                decorators: &d.decorator_list,
                body: &d.body,
                is_async: false,
            }),
            ast::Stmt::AsyncFunctionDef(d) => Some(FuncView {
                name: d.name.as_str(),
                args: &d.args,
                returns: d.returns.as_deref(),
                decorators: &d.decorator_list,
                body: &d.body,
                is_async: true,
            }),
            _ => None,
        }
    }
}

/// The trailing name of a decorator expression
/// (`@property` -> "property", `@functools.cached_property` -> "cached_property",
/// `@x.setter` -> "setter", `@overload(...)` -> "overload").
fn deco_name(expr: &ast::Expr) -> &str {
    match expr {
        ast::Expr::Name(n) => n.id.as_str(),
        ast::Expr::Attribute(a) => a.attr.as_str(),
        ast::Expr::Call(c) => deco_name(&c.func),
        _ => "",
    }
}

#[derive(Default)]
struct DecoInfo {
    skip: bool,
    property: bool,
    staticm: bool,
    classm: bool,
}

fn analyze_decos(decos: &[ast::Expr]) -> DecoInfo {
    let mut info = DecoInfo::default();
    for d in decos {
        match deco_name(d) {
            // property setters/deleters duplicate the getter declaration
            "setter" | "deleter" => info.skip = true,
            "property" | "cached_property" => info.property = true,
            "staticmethod" => info.staticm = true,
            "classmethod" => info.classm = true,
            _ => {}
        }
    }
    info
}

fn is_dunder(name: &str) -> bool {
    name.len() > 4 && name.starts_with("__") && name.ends_with("__")
}

/// Dunder methods that have special meaning for the converter or no
/// useful Erg counterpart.
fn is_skipped_dunder(name: &str) -> bool {
    matches!(
        name,
        "__init__"
            | "__new__"
            | "__call__"
            | "__init_subclass__"
            | "__class_getitem__"
            | "__getattr__"
            | "__getattribute__"
            | "__setattr__"
            | "__delattr__"
    )
}

fn is_ellipsis(expr: &ast::Expr) -> bool {
    matches!(
        expr,
        ast::Expr::Constant(c) if matches!(c.value, ast::Constant::Ellipsis)
    )
}

/// The type of a literal expression, if inferable.
fn literal_type(expr: &ast::Expr) -> Option<&'static str> {
    let ast::Expr::Constant(c) = expr else {
        return None;
    };
    match &c.value {
        ast::Constant::Bool(_) => Some("Bool"),
        ast::Constant::Int(_) => Some("Int"),
        ast::Constant::Float(_) => Some("Float"),
        ast::Constant::Str(_) => Some("Str"),
        ast::Constant::Bytes(_) => Some("Bytes"),
        _ => None,
    }
}

fn is_simple_str_literal(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii() && !c.is_ascii_control() && c != '"' && c != '\\')
}

fn expr_is_yield(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Yield(_) | ast::Expr::YieldFrom(_))
}

/// Whether a function body can produce a non-`None` value: a `return`
/// with a value, or any `yield` (generator). Nested functions/classes
/// have their own scope and are not descended into. Only statement-level
/// yields are detected; a yield buried deep inside an expression slips
/// through (acceptable: it only widens `NoneType` to a false negative
/// in rare hand-written generators).
fn body_returns_value(body: &[ast::Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        ast::Stmt::Return(r) => r.value.is_some(),
        ast::Stmt::Expr(e) => expr_is_yield(&e.value),
        ast::Stmt::Assign(a) => expr_is_yield(&a.value),
        ast::Stmt::AnnAssign(a) => a.value.as_deref().is_some_and(expr_is_yield),
        ast::Stmt::AugAssign(a) => expr_is_yield(&a.value),
        ast::Stmt::If(s) => body_returns_value(&s.body) || body_returns_value(&s.orelse),
        ast::Stmt::While(s) => body_returns_value(&s.body) || body_returns_value(&s.orelse),
        ast::Stmt::For(s) => body_returns_value(&s.body) || body_returns_value(&s.orelse),
        ast::Stmt::AsyncFor(s) => body_returns_value(&s.body) || body_returns_value(&s.orelse),
        ast::Stmt::With(s) => body_returns_value(&s.body),
        ast::Stmt::AsyncWith(s) => body_returns_value(&s.body),
        ast::Stmt::Try(s) => {
            body_returns_value(&s.body)
                || body_returns_value(&s.orelse)
                || body_returns_value(&s.finalbody)
                || s.handlers.iter().any(|h| {
                    let ast::ExceptHandler::ExceptHandler(h) = h;
                    body_returns_value(&h.body)
                })
        }
        ast::Stmt::TryStar(s) => {
            body_returns_value(&s.body)
                || body_returns_value(&s.orelse)
                || body_returns_value(&s.finalbody)
                || s.handlers.iter().any(|h| {
                    let ast::ExceptHandler::ExceptHandler(h) = h;
                    body_returns_value(&h.body)
                })
        }
        ast::Stmt::Match(m) => m.cases.iter().any(|c| body_returns_value(&c.body)),
        _ => false,
    })
}

/// Collect the plain names bound by an assignment target
/// (`a`, `a, b = ...`, `[a, b] = ...`, `a, *rest = ...`).
fn target_names(target: &ast::Expr, out: &mut Vec<String>) {
    match target {
        ast::Expr::Name(n) => out.push(n.id.to_string()),
        ast::Expr::Tuple(t) => t.elts.iter().for_each(|e| target_names(e, out)),
        ast::Expr::List(l) => l.elts.iter().for_each(|e| target_names(e, out)),
        ast::Expr::Starred(s) => target_names(&s.value, out),
        _ => {}
    }
}

/// `self.attr` target → `attr`
fn self_attr_name(target: &ast::Expr) -> Option<&str> {
    let ast::Expr::Attribute(attr) = target else {
        return None;
    };
    let ast::Expr::Name(base) = attr.value.as_ref() else {
        return None;
    };
    (base.id.as_str() == "self").then(|| attr.attr.as_str())
}

#[derive(Default)]
struct Converter {
    kind: SrcKind,
    /// locally defined (public) class names
    classes: HashSet<String>,
    /// those of `classes` with several definitions, e.g. one for each version
    redefined_classes: HashSet<String>,
    /// TypeVar/ParamSpec name -> optional `bound=` expression
    typevars: HashMap<String, Option<ast::Expr>>,
    /// import alias -> canonical name, for names imported from
    /// typing / typing_extensions / collections.abc / builtins
    known_imports: HashMap<String, String>,
    /// module aliases referring to typing (e.g. `import typing as t`)
    typing_mods: HashSet<String>,
    /// local type aliases: name -> aliased type expression
    aliases: HashMap<String, ast::Expr>,
    /// see [`collect_rebound`]
    rebound: Rebound,
    /// public names bound by import statements, in source order
    /// (Py mode only: declared as `Obj` after everything else)
    imported: Vec<String>,
}

impl Converter {
    fn new(kind: SrcKind) -> Self {
        Converter {
            kind,
            ..Default::default()
        }
    }

    fn is_py(&self) -> bool {
        self.kind == SrcKind::Py
    }
    /// Pass 1: collect classes, type variables, imports and aliases
    /// (recursing into `if` blocks) so that forward references resolve.
    fn collect(&mut self, stmts: &[ast::Stmt]) {
        for stmt in stmts {
            match stmt {
                ast::Stmt::ClassDef(cls) => {
                    if !cls.name.starts_with('_') {
                        let name = cls.name.to_string();
                        if !self.classes.insert(name.clone()) {
                            self.redefined_classes.insert(name);
                        }
                    }
                }
                ast::Stmt::ImportFrom(imp) => {
                    let module = imp.module.as_ref().map(|m| m.as_str()).unwrap_or("");
                    if matches!(
                        module,
                        "typing" | "typing_extensions" | "collections.abc" | "builtins"
                    ) {
                        for alias in &imp.names {
                            let name = alias.name.as_str();
                            let local = alias.asname.as_ref().map(|n| n.as_str()).unwrap_or(name);
                            self.known_imports
                                .insert(local.to_string(), name.to_string());
                        }
                    } else if self.is_py() && module != "__future__" {
                        for alias in &imp.names {
                            let name = alias.name.as_str();
                            if name == "*" {
                                continue;
                            }
                            let local = alias.asname.as_ref().map(|n| n.as_str()).unwrap_or(name);
                            if !local.starts_with('_') {
                                self.imported.push(local.to_string());
                            }
                        }
                    }
                }
                ast::Stmt::Import(imp) => {
                    for alias in &imp.names {
                        let name = alias.name.as_str();
                        if matches!(name, "typing" | "typing_extensions") {
                            let local = alias.asname.as_ref().map(|n| n.as_str()).unwrap_or(name);
                            self.typing_mods.insert(local.to_string());
                        }
                        if self.is_py() {
                            // `import a.b` binds `a`; `import a.b as c` binds `c`
                            let local = alias
                                .asname
                                .as_ref()
                                .map(|n| n.as_str())
                                .unwrap_or_else(|| name.split('.').next().unwrap_or(name));
                            if !local.starts_with('_') {
                                self.imported.push(local.to_string());
                            }
                        }
                    }
                }
                ast::Stmt::Assign(assign) => {
                    let [ast::Expr::Name(target)] = &assign.targets[..] else {
                        continue;
                    };
                    let name = target.id.to_string();
                    if let ast::Expr::Call(call) = assign.value.as_ref() {
                        if matches!(
                            deco_name(&call.func),
                            "TypeVar" | "ParamSpec" | "TypeVarTuple"
                        ) {
                            let bound = call
                                .keywords
                                .iter()
                                .find(|kw| kw.arg.as_ref().is_some_and(|a| a.as_str() == "bound"))
                                .map(|kw| kw.value.clone());
                            self.typevars.insert(name, bound);
                        }
                    } else if matches!(
                        assign.value.as_ref(),
                        ast::Expr::Name(_)
                            | ast::Expr::Subscript(_)
                            | ast::Expr::Attribute(_)
                            | ast::Expr::BinOp(_)
                    ) {
                        // implicit type alias (`Num = Union[int, float]`, `Path = PosixPath`)
                        self.aliases.insert(name, (*assign.value).clone());
                    }
                }
                ast::Stmt::AnnAssign(ann) => {
                    // explicit type alias: `X: TypeAlias = ...`
                    if let (ast::Expr::Name(target), Some(value)) =
                        (ann.target.as_ref(), ann.value.as_deref())
                        && self.head_canonical(&ann.annotation).as_deref() == Some("TypeAlias")
                    {
                        self.aliases.insert(target.id.to_string(), value.clone());
                    }
                }
                ast::Stmt::If(if_) => {
                    self.collect(&if_.body);
                    self.collect(&if_.orelse);
                }
                ast::Stmt::Try(s) => {
                    self.collect(&s.body);
                    for h in &s.handlers {
                        let ast::ExceptHandler::ExceptHandler(h) = h;
                        self.collect(&h.body);
                    }
                    self.collect(&s.orelse);
                    self.collect(&s.finalbody);
                }
                ast::Stmt::TryStar(s) => {
                    self.collect(&s.body);
                    for h in &s.handlers {
                        let ast::ExceptHandler::ExceptHandler(h) = h;
                        self.collect(&h.body);
                    }
                    self.collect(&s.orelse);
                    self.collect(&s.finalbody);
                }
                _ => {}
            }
        }
    }

    /// The canonical name of an annotation head: resolves import aliases
    /// and `typing.X` / `collections.abc.X` attribute accesses.
    fn head_canonical(&self, expr: &ast::Expr) -> Option<String> {
        match expr {
            ast::Expr::Name(n) => {
                let id = n.id.as_str();
                Some(
                    self.known_imports
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| id.to_string()),
                )
            }
            ast::Expr::Attribute(a) => {
                if let ast::Expr::Name(base) = a.value.as_ref() {
                    let base_id = base.id.as_str();
                    if self.typing_mods.contains(base_id)
                        || matches!(base_id, "typing" | "abc" | "builtins")
                    {
                        return Some(a.attr.to_string());
                    }
                }
                // collections.abc.X
                if let ast::Expr::Attribute(inner) = a.value.as_ref()
                    && let ast::Expr::Name(base) = inner.value.as_ref()
                    && base.id.as_str() == "collections"
                    && inner.attr.as_str() == "abc"
                {
                    return Some(a.attr.to_string());
                }
                None
            }
            _ => None,
        }
    }

    /// Map a Python annotation expression to an Erg type expression.
    /// Type variables encountered are recorded in `used` (for quantifiers).
    fn map_type(
        &self,
        expr: &ast::Expr,
        used: &mut Vec<String>,
        ctx: Option<&str>,
        depth: usize,
    ) -> String {
        if depth > 16 {
            return "Obj".into();
        }
        match expr {
            ast::Expr::Name(n) => self.map_name(n.id.as_str(), used, ctx, depth),
            ast::Expr::Attribute(_) => match self.head_canonical(expr) {
                Some(c) => self.map_bare(&c, ctx),
                None => "Obj".into(),
            },
            ast::Expr::Constant(c) => match &c.value {
                ast::Constant::None => "NoneType".into(),
                // forward reference, e.g. `-> "Foo"`
                ast::Constant::Str(s)
                    if !s.is_empty()
                        && s.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') =>
                {
                    self.map_name(s, used, ctx, depth + 1)
                }
                _ => "Obj".into(),
            },
            ast::Expr::BinOp(b) if matches!(b.op, ast::Operator::BitOr) => {
                let l = self.map_type(&b.left, used, ctx, depth + 1);
                let r = self.map_type(&b.right, used, ctx, depth + 1);
                format!("{l} or {r}")
            }
            ast::Expr::Subscript(sub) => self.map_subscript(sub, used, ctx, depth),
            _ => "Obj".into(),
        }
    }

    fn map_name(
        &self,
        id: &str,
        used: &mut Vec<String>,
        ctx: Option<&str>,
        depth: usize,
    ) -> String {
        if self.typevars.contains_key(id) {
            if !used.iter().any(|u| u == id) {
                used.push(id.to_string());
            }
            return id.to_string();
        }
        if self.classes.contains(id) {
            return id.to_string();
        }
        if let Some(alias) = self.aliases.get(id) {
            return self.map_type(alias, used, ctx, depth + 1);
        }
        let canonical = self.known_imports.get(id).map(|s| s.as_str()).unwrap_or(id);
        self.map_bare(canonical, ctx)
    }

    /// Map a canonical (already alias-resolved) bare name.
    fn map_bare(&self, canonical: &str, ctx: Option<&str>) -> String {
        match canonical {
            "int" => "Int",
            "float" => "Float",
            "bool" => "Bool",
            "str" | "Text" | "AnyStr" | "LiteralString" => "Str",
            "bytes" | "ByteString" => "Bytes",
            "complex" => "Complex",
            "object" | "Any" => "Obj",
            "None" | "NoneType" => "NoneType",
            "NoReturn" | "Never" => "Never",
            "type" | "Type" => "ClassType",
            "Callable" => "GenericCallable",
            "list" | "List" => "[Obj; _]",
            "dict" | "Dict" => "{Obj: Obj}",
            "set" | "Set" | "MutableSet" | "AbstractSet" => "Set(Obj, _)",
            "frozenset" | "FrozenSet" => "FrozenSet(Obj)",
            "Iterable" | "Collection" | "Container" | "Reversible" => "Iterable(Obj)",
            "Iterator" => "Iterator(Obj)",
            "Sequence" | "MutableSequence" => "Sequence(Obj)",
            "Mapping" | "MutableMapping" => "Mapping(Obj, Obj)",
            "Generator" => "Generator(Obj)",
            "Self" => return ctx.unwrap_or("Obj").to_string(),
            _ => "Obj",
        }
        .to_string()
    }

    fn map_subscript(
        &self,
        sub: &ast::ExprSubscript,
        used: &mut Vec<String>,
        ctx: Option<&str>,
        depth: usize,
    ) -> String {
        let Some(head) = self.head_canonical(&sub.value) else {
            return "Obj".into();
        };
        // a subscripted local class or alias: drop the type arguments
        // (generated class declarations are not generic)
        if self.classes.contains(&head) {
            return head;
        }
        if self.aliases.contains_key(&head) {
            return self.map_name(&head, used, ctx, depth + 1);
        }
        let args: Vec<&ast::Expr> = match sub.slice.as_ref() {
            ast::Expr::Tuple(t) => t.elts.iter().collect(),
            other => vec![other],
        };
        match head.as_str() {
            "Optional" => format!(
                "{} or NoneType",
                self.map_type(args[0], used, ctx, depth + 1)
            ),
            "Union" => args
                .iter()
                .map(|a| self.map_type(a, used, ctx, depth + 1))
                .collect::<Vec<_>>()
                .join(" or "),
            "list" | "List" => format!("[{}; _]", self.map_type(args[0], used, ctx, depth + 1)),
            "dict" | "Dict" | "OrderedDict" | "DefaultDict" | "defaultdict" if args.len() >= 2 => {
                let k = self.map_type(args[0], used, ctx, depth + 1);
                let v = self.map_type(args[1], used, ctx, depth + 1);
                format!("{{{k}: {v}}}")
            }
            "Mapping" | "MutableMapping" if args.len() >= 2 => {
                let k = self.map_type(args[0], used, ctx, depth + 1);
                let v = self.map_type(args[1], used, ctx, depth + 1);
                format!("Mapping({k}, {v})")
            }
            "set" | "Set" | "MutableSet" | "AbstractSet" => {
                format!("Set({}, _)", self.map_type(args[0], used, ctx, depth + 1))
            }
            "frozenset" | "FrozenSet" => format!(
                "FrozenSet({})",
                self.map_type(args[0], used, ctx, depth + 1)
            ),
            "tuple" | "Tuple" => {
                if args.len() == 2 && is_ellipsis(args[1]) {
                    format!(
                        "HomogenousTuple({})",
                        self.map_type(args[0], used, ctx, depth + 1)
                    )
                } else if args.len() == 1 {
                    format!("({},)", self.map_type(args[0], used, ctx, depth + 1))
                } else {
                    let elems = args
                        .iter()
                        .map(|a| self.map_type(a, used, ctx, depth + 1))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("({elems})")
                }
            }
            "Iterable" | "Collection" | "Container" | "Reversible" => {
                format!("Iterable({})", self.map_type(args[0], used, ctx, depth + 1))
            }
            "Iterator" => format!("Iterator({})", self.map_type(args[0], used, ctx, depth + 1)),
            "Sequence" | "MutableSequence" => {
                format!("Sequence({})", self.map_type(args[0], used, ctx, depth + 1))
            }
            "Generator" => format!(
                "Generator({})",
                self.map_type(args[0], used, ctx, depth + 1)
            ),
            "Callable" if args.len() == 2 => {
                let ret = self.map_type(args[1], used, ctx, depth + 1);
                match args[0] {
                    ast::Expr::List(params) => {
                        let ps = params
                            .elts
                            .iter()
                            .map(|p| self.map_type(p, used, ctx, depth + 1))
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("(({ps}) -> {ret})")
                    }
                    // Callable[..., R] / Callable[P, R] (ParamSpec)
                    _ => format!("((*args: Obj) -> {ret})"),
                }
            }
            "Literal" => self.map_literal(&args),
            "ClassVar" | "Final" | "Annotated" | "Required" | "NotRequired" | "ReadOnly" => {
                self.map_type(args[0], used, ctx, depth + 1)
            }
            "type" | "Type" => "ClassType".into(),
            _ => "Obj".into(),
        }
    }

    fn map_literal(&self, args: &[&ast::Expr]) -> String {
        let mut parts = vec![];
        let mut has_none = false;
        for arg in args {
            let ast::Expr::Constant(c) = arg else {
                return "Obj".into();
            };
            match &c.value {
                ast::Constant::Int(i) => parts.push(i.to_string()),
                ast::Constant::Bool(b) => parts.push(if *b { "True" } else { "False" }.into()),
                ast::Constant::Str(s) if is_simple_str_literal(s) => {
                    parts.push(format!("\"{s}\""));
                }
                ast::Constant::None => has_none = true,
                _ => return "Obj".into(),
            }
        }
        match (parts.is_empty(), has_none) {
            (true, _) => "NoneType".into(),
            (false, false) => format!("{{{}}}", parts.join(", ")),
            (false, true) => format!("{{{}}} or NoneType", parts.join(", ")),
        }
    }

    /// Render a parameter list. `skip_first` drops Python's `self`/`cls`;
    /// `self_param` re-emits an explicit `self: Class` parameter.
    fn render_params(
        &self,
        args: &ast::Arguments,
        skip_first: bool,
        self_param: Option<&str>,
        used: &mut Vec<String>,
        ctx: Option<&str>,
    ) -> String {
        let mut parts: Vec<String> = vec![];
        if let Some(class_name) = self_param {
            parts.push(format!("self: {class_name}"));
        }
        let mut pos = args.posonlyargs.iter().chain(args.args.iter());
        if skip_first {
            pos.next();
        }
        // once a parameter has a default, all subsequent ones are declared
        // optional too (Erg disallows required params after optional ones)
        let mut optional = false;
        for arg in pos {
            let name = arg.def.arg.as_str();
            let ty = arg
                .def
                .annotation
                .as_deref()
                .map(|t| self.map_type(t, used, ctx, 0))
                .unwrap_or_else(|| "Obj".into());
            if arg.default.is_some() {
                optional = true;
            }
            if optional {
                parts.push(format!("{name} := {ty}"));
            } else {
                parts.push(format!("{name}: {ty}"));
            }
        }
        if let Some(vararg) = &args.vararg {
            let ty = vararg
                .annotation
                .as_deref()
                .map(|t| self.map_type(t, used, ctx, 0))
                .unwrap_or_else(|| "Obj".into());
            parts.push(format!("*{}: {}", vararg.arg.as_str(), ty));
        }
        for arg in &args.kwonlyargs {
            let name = arg.def.arg.as_str();
            let ty = arg
                .def
                .annotation
                .as_deref()
                .map(|t| self.map_type(t, used, ctx, 0))
                .unwrap_or_else(|| "Obj".into());
            // keyword-only params are declared optional: Erg cannot express
            // required keyword-only arguments
            parts.push(format!("{name} := {ty}"));
        }
        if let Some(kwarg) = &args.kwarg {
            let ty = kwarg
                .annotation
                .as_deref()
                .map(|t| self.map_type(t, used, ctx, 0))
                .unwrap_or_else(|| "Obj".into());
            parts.push(format!("**{}: {}", kwarg.arg.as_str(), ty));
        }
        parts.join(", ")
    }

    /// Render the type-variable quantifier (e.g. `|T: Type, U <: Int|`).
    fn render_quant(&self, used: &[String]) -> String {
        if used.is_empty() {
            return String::new();
        }
        let mut scratch = vec![];
        let items = used
            .iter()
            .map(|tv| match self.typevars.get(tv).and_then(|b| b.as_ref()) {
                Some(bound) => {
                    format!("{tv} <: {}", self.map_type(bound, &mut scratch, None, 0))
                }
                None => format!("{tv}: Type"),
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("|{items}|")
    }

    /// Render a function/method declaration line (without indent/newline).
    fn render_func(&self, f: &FuncView, ctx: Option<&str>, kind: MethodKind) -> String {
        let mut used = vec![];
        if let MethodKind::Property = kind {
            let mut ret = f
                .returns
                .map(|r| self.map_type(r, &mut used, ctx, 0))
                .unwrap_or_else(|| "Obj".into());
            if !used.is_empty() {
                // an attribute declaration cannot be quantified
                ret = "Obj".into();
            }
            return format!("{}: {ret}", f.name);
        }
        let (skip_first, self_param) = match kind {
            MethodKind::Instance => (true, ctx),
            MethodKind::Class => (true, None),
            _ => (false, None),
        };
        let params = self.render_params(f.args, skip_first, self_param, &mut used, ctx);
        let ret = if f.is_async {
            // async functions return coroutine objects
            "Obj".into()
        } else if let Some(r) = f.returns {
            self.map_type(r, &mut used, ctx, 0)
        } else if self.is_py() && body_returns_value(f.body) {
            // unannotated function that returns/yields something
            "Obj".into()
        } else {
            // stubs: unannotated return conventionally means None;
            // sources: no value-returning statement in the body
            "NoneType".into()
        };
        let quant = self.render_quant(&used);
        format!("{}: {quant}({params}) -> {ret}", f.name)
    }

    /// Pass 2 (module level): emit declarations in source order.
    /// `versions` are those in which `stmts` are run. `seen` implements
    /// first-definition-wins deduplication (for each version).
    fn emit_stmts(
        &self,
        stmts: &[ast::Stmt],
        versions: Versions,
        chunks: &mut Vec<Chunk>,
        seen: &mut Declared,
    ) {
        if versions.is_empty() {
            return;
        }
        for stmt in stmts {
            if let Some(view) = FuncView::from_stmt(stmt) {
                let rest = seen.rest(view.name, or_rebound(&self.rebound, view.name, versions));
                if view.name.starts_with('_') || rest.is_empty() {
                    continue;
                }
                let info = analyze_decos(view.decorators);
                if info.skip {
                    continue;
                }
                let line = self.render_func(&view, None, MethodKind::Plain);
                seen.insert(view.name, rest);
                push_line(chunks, &line, rest);
                continue;
            }
            match stmt {
                ast::Stmt::ClassDef(cls) => {
                    let name = cls.name.as_str();
                    let rest = seen.rest(name, or_rebound(&self.rebound, name, versions));
                    if cls.name.starts_with('_') || rest.is_empty() {
                        continue;
                    }
                    seen.insert(cls.name.as_str(), rest);
                    for run in rest.runs() {
                        chunks.push(self.render_class(cls, run, run != rest));
                    }
                }
                ast::Stmt::AnnAssign(ann) => {
                    let ast::Expr::Name(target) = ann.target.as_ref() else {
                        continue;
                    };
                    let name = target.id.as_str();
                    let rest = seen.rest(name, versions);
                    if name.starts_with('_') || rest.is_empty() {
                        continue;
                    }
                    // type aliases are resolved inline, not re-declared
                    if self.head_canonical(&ann.annotation).as_deref() == Some("TypeAlias") {
                        continue;
                    }
                    let mut used = vec![];
                    let mut ty = self.map_type(&ann.annotation, &mut used, None, 0);
                    if !used.is_empty() {
                        // a variable annotated with a type variable cannot
                        // be quantified in Erg
                        if self.is_py() {
                            ty = "Obj".into();
                        } else {
                            continue;
                        }
                    }
                    seen.insert(name, rest);
                    push_line(chunks, &format!("{name}: {ty}"), rest);
                }
                ast::Stmt::Assign(assign) => {
                    if let [ast::Expr::Name(target)] = &assign.targets[..] {
                        let name = target.id.as_str();
                        let rest = seen.rest(name, versions);
                        if name.starts_with('_') || rest.is_empty() {
                            continue;
                        }
                        // TypeVars and aliases were collected in pass 1;
                        // in Py mode aliases still get an `Obj` declaration
                        // (the name exists as a module attribute at runtime)
                        if self.typevars.contains_key(name)
                            || (!self.is_py() && self.aliases.contains_key(name))
                        {
                            continue;
                        }
                        let ty = match literal_type(&assign.value) {
                            Some(ty) => ty,
                            None if self.is_py() => "Obj",
                            None => continue,
                        };
                        seen.insert(name, rest);
                        push_line(chunks, &format!("{name}: {ty}"), rest);
                    } else if self.is_py() {
                        // chained / unpacking assignments: element types unknown
                        let mut names = vec![];
                        for target in &assign.targets {
                            target_names(target, &mut names);
                        }
                        for name in names {
                            let rest = seen.rest(&name, versions);
                            if name.starts_with('_') || rest.is_empty() {
                                continue;
                            }
                            seen.insert(&name, rest);
                            push_line(chunks, &format!("{name}: Obj"), rest);
                        }
                    }
                }
                ast::Stmt::If(if_) => {
                    let cond = Condition::of(&if_.test);
                    self.emit_stmts(&if_.body, versions.and(cond.holds), chunks, seen);
                    self.emit_stmts(&if_.orelse, versions.and(cond.fails), chunks, seen);
                }
                ast::Stmt::Try(s) => {
                    self.emit_stmts(&s.body, versions, chunks, seen);
                    for h in &s.handlers {
                        let ast::ExceptHandler::ExceptHandler(h) = h;
                        self.emit_stmts(&h.body, versions, chunks, seen);
                    }
                    self.emit_stmts(&s.orelse, versions, chunks, seen);
                    self.emit_stmts(&s.finalbody, versions, chunks, seen);
                }
                ast::Stmt::TryStar(s) => {
                    self.emit_stmts(&s.body, versions, chunks, seen);
                    for h in &s.handlers {
                        let ast::ExceptHandler::ExceptHandler(h) = h;
                        self.emit_stmts(&h.body, versions, chunks, seen);
                    }
                    self.emit_stmts(&s.orelse, versions, chunks, seen);
                    self.emit_stmts(&s.finalbody, versions, chunks, seen);
                }
                _ => {}
            }
        }
    }

    /// Py mode: declare public import-bound names as `Obj` so that
    /// accessing them does not become a missing-attribute error.
    /// Emitted last so that real definitions win.
    fn emit_imported(&self, chunks: &mut Vec<Chunk>, seen: &mut Declared) {
        for name in &self.imported {
            let rest = seen.rest(name, Versions::ALL);
            seen.insert(name, rest);
            push_line(chunks, &format!("{name}: Obj"), rest);
        }
    }

    /// The declaration of `cls` for `versions` (one run). `is_part`: there is another for
    /// other versions.
    fn render_class(&self, cls: &ast::StmtClassDef, versions: Versions, is_part: bool) -> Chunk {
        let name = cls.name.as_str();
        let mut body = ClassBody::default();
        collect_rebound(&cls.body, versions, &mut body.rebound);
        self.walk_class_body(&cls.body, name, versions, &mut body);
        let default_ctor = (versions, format!("__call__: (*args: Obj) -> {name}"));
        let mut members = vec![];
        let mut declared = Declared::default();
        for (versions, ctor) in body.init.into_iter().chain(body.new).chain([default_ctor]) {
            let rest = declared.rest("__call__", versions);
            declared.insert("__call__", rest);
            members.push((rest, ctor));
        }
        members.extend(body.members);
        // The method blocks of a class are all of the one class that is selected: only
        // the members' own annotations tell those of the other definitions apart.
        let scope = if is_part || self.redefined_classes.contains(name) {
            Versions::ALL
        } else {
            versions
        };
        let header = format!(
            "{}{name}: ClassType\n",
            versions.annotation(Versions::ALL, "")
        );
        let mut text = format!("{header}{name}.\n");
        for (versions, member) in members {
            for run in versions.runs() {
                let annotation = run.annotation(scope, "    ");
                text.push_str(&format!("    {annotation}{member}\n"));
            }
        }
        Chunk {
            text,
            fallback: Some(header),
        }
    }

    fn walk_class_body(
        &self,
        body: &[ast::Stmt],
        class_name: &str,
        versions: Versions,
        out: &mut ClassBody,
    ) {
        if versions.is_empty() {
            return;
        }
        let ctx = Some(class_name);
        for stmt in body {
            if let Some(view) = FuncView::from_stmt(stmt) {
                let name = view.name;
                let info = analyze_decos(view.decorators);
                if info.skip {
                    continue;
                }
                if name == "__init__" || name == "__new__" {
                    if self.is_py() && name == "__init__" {
                        self.scan_init_attrs(view.body, versions, out, class_name);
                    }
                    let mut used = vec![];
                    let params = self.render_params(view.args, true, None, &mut used, ctx);
                    let quant = self.render_quant(&used);
                    let ctor = format!("__call__: {quant}({params}) -> {class_name}");
                    let ctors = if name == "__init__" {
                        &mut out.init
                    } else {
                        &mut out.new
                    };
                    ctors.push((versions, ctor));
                    continue;
                }
                if is_skipped_dunder(name)
                    || (name.starts_with('_') && !is_dunder(name))
                    || out.seen.rest(name, versions).is_empty()
                {
                    continue;
                }
                let kind = if info.property {
                    MethodKind::Property
                } else if info.staticm {
                    MethodKind::Plain
                } else if info.classm {
                    MethodKind::Class
                } else {
                    MethodKind::Instance
                };
                out.push(name, versions, self.render_func(&view, ctx, kind));
                continue;
            }
            match stmt {
                ast::Stmt::AnnAssign(ann) => {
                    let ast::Expr::Name(target) = ann.target.as_ref() else {
                        continue;
                    };
                    let name = target.id.as_str();
                    if name.starts_with('_') || out.seen.rest(name, versions).is_empty() {
                        continue;
                    }
                    let mut used = vec![];
                    let ty = self.map_type(&ann.annotation, &mut used, ctx, 0);
                    if !used.is_empty() {
                        continue;
                    }
                    out.push(name, versions, format!("{name}: {ty}"));
                }
                ast::Stmt::Assign(assign) => {
                    let [ast::Expr::Name(target)] = &assign.targets[..] else {
                        continue;
                    };
                    let name = target.id.as_str();
                    if name.starts_with('_') || out.seen.rest(name, versions).is_empty() {
                        continue;
                    }
                    let ty = match literal_type(&assign.value) {
                        Some(ty) => ty,
                        None if self.is_py() => "Obj",
                        None => continue,
                    };
                    out.push(name, versions, format!("{name}: {ty}"));
                }
                ast::Stmt::If(if_) => {
                    let cond = Condition::of(&if_.test);
                    self.walk_class_body(&if_.body, class_name, versions.and(cond.holds), out);
                    self.walk_class_body(&if_.orelse, class_name, versions.and(cond.fails), out);
                }
                _ => {}
            }
        }
    }

    /// Py mode: collect `self.attr = ...` / `self.attr: T = ...` bindings
    /// from an `__init__` body as attribute declarations.
    fn scan_init_attrs(
        &self,
        body: &[ast::Stmt],
        versions: Versions,
        out: &mut ClassBody,
        class_name: &str,
    ) {
        if versions.is_empty() {
            return;
        }
        let ctx = Some(class_name);
        for stmt in body {
            match stmt {
                ast::Stmt::AnnAssign(ann) => {
                    let Some(name) = self_attr_name(&ann.target) else {
                        continue;
                    };
                    if name.starts_with('_') || out.seen.rest(name, versions).is_empty() {
                        continue;
                    }
                    let mut used = vec![];
                    let mut ty = self.map_type(&ann.annotation, &mut used, ctx, 0);
                    if !used.is_empty() {
                        ty = "Obj".into();
                    }
                    out.push(name, versions, format!("{name}: {ty}"));
                }
                ast::Stmt::Assign(assign) => {
                    for target in &assign.targets {
                        let Some(name) = self_attr_name(target) else {
                            continue;
                        };
                        if name.starts_with('_') || out.seen.rest(name, versions).is_empty() {
                            continue;
                        }
                        let ty = literal_type(&assign.value).unwrap_or("Obj");
                        out.push(name, versions, format!("{name}: {ty}"));
                    }
                }
                ast::Stmt::If(s) => {
                    let cond = Condition::of(&s.test);
                    self.scan_init_attrs(&s.body, versions.and(cond.holds), out, class_name);
                    self.scan_init_attrs(&s.orelse, versions.and(cond.fails), out, class_name);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(src: &str) -> String {
        convert_pyi_to_decl(src).unwrap()
    }

    #[test]
    fn simple_function() {
        assert_eq!(
            conv("def add(a: int, b: int) -> int: ..."),
            "add: (a: Int, b: Int) -> Int\n"
        );
    }

    #[test]
    fn none_return_defaults() {
        assert_eq!(conv("def f(x: int): ..."), "f: (x: Int) -> NoneType\n");
        assert_eq!(
            conv("def f(x: int) -> None: ..."),
            "f: (x: Int) -> NoneType\n"
        );
    }

    #[test]
    fn optional_and_union() {
        let src = "\
from typing import Optional, Union
def f(x: Optional[int], y: Union[int, str]) -> int | None: ...
";
        assert_eq!(
            conv(src),
            "f: (x: Int or NoneType, y: Int or Str) -> Int or NoneType\n"
        );
    }

    #[test]
    fn containers() {
        let src = "def f(xs: list[int], d: dict[str, int], t: tuple[int, str], s: set[str]) -> list[str]: ...";
        assert_eq!(
            conv(src),
            "f: (xs: [Int; _], d: {Str: Int}, t: (Int, Str), s: Set(Str, _)) -> [Str; _]\n"
        );
    }

    #[test]
    fn homogenous_tuple() {
        assert_eq!(
            conv("def f(t: tuple[int, ...]) -> int: ..."),
            "f: (t: HomogenousTuple(Int)) -> Int\n"
        );
    }

    #[test]
    fn default_params() {
        assert_eq!(
            conv("def f(a: int, b: str = \"x\", c: float = 1.0) -> None: ..."),
            "f: (a: Int, b := Str, c := Float) -> NoneType\n"
        );
    }

    #[test]
    fn varargs_kwargs() {
        assert_eq!(
            conv("def f(*args: int, **kwargs: str) -> None: ..."),
            "f: (*args: Int, **kwargs: Str) -> NoneType\n"
        );
    }

    #[test]
    fn class_basic() {
        let src = "\
class Foo:
    x: int
    def __init__(self, x: int) -> None: ...
    def get(self) -> int: ...
    @property
    def size(self) -> int: ...
    @staticmethod
    def make() -> \"Foo\": ...
";
        let expected = "\
Foo: ClassType
Foo.
    __call__: (x: Int) -> Foo
    x: Int
    get: (self: Foo) -> Int
    size: Int
    make: () -> Foo
";
        assert_eq!(conv(src), expected);
    }

    #[test]
    fn class_without_init() {
        let src = "\
class Err(Exception):
    code: int
";
        let expected = "\
Err: ClassType
Err.
    __call__: (*args: Obj) -> Err
    code: Int
";
        assert_eq!(conv(src), expected);
    }

    #[test]
    fn typevar_generic() {
        let src = "\
from typing import TypeVar, Sequence
T = TypeVar(\"T\")
def first(xs: Sequence[T]) -> T: ...
";
        assert_eq!(conv(src), "first: |T: Type|(xs: Sequence(T)) -> T\n");
    }

    #[test]
    fn typevar_bound() {
        let src = "\
from typing import TypeVar
T = TypeVar(\"T\", bound=int)
def f(x: T) -> T: ...
";
        assert_eq!(conv(src), "f: |T <: Int|(x: T) -> T\n");
    }

    #[test]
    fn overload_first_wins() {
        let src = "\
from typing import overload
@overload
def f(x: int) -> int: ...
@overload
def f(x: str) -> str: ...
";
        assert_eq!(conv(src), "f: (x: Int) -> Int\n");
    }

    #[test]
    fn version_guard() {
        let src = "\
import sys
if sys.version_info >= (3, 12):
    def f(x: int) -> int: ...
else:
    def f(x: str) -> str: ...
";
        assert_eq!(
            conv(src),
            "\
@since(\"3.12\")
f: (x: Int) -> Int
@until(\"3.11\")
f: (x: Str) -> Str
"
        );
    }

    #[test]
    fn platform_guard_if_branch_wins() {
        let src = "\
import sys
if sys.platform == \"win32\":
    def f(x: int) -> int: ...
else:
    def f(x: str) -> str: ...
";
        assert_eq!(conv(src), "f: (x: Int) -> Int\n");
    }

    #[test]
    fn version_guard_chain() {
        let src = "\
import sys
if sys.version_info >= (3, 13):
    x: int
elif sys.version_info >= (3, 12):
    x: str
    y: int
else:
    x: bytes
z: int
if sys.version_info >= (3, 13):
    z: str
if sys.version_info < (3, 0):
    dead: int
";
        assert_eq!(
            conv(src),
            "\
@since(\"3.13\")
x: Int
@since(\"3.12\")
@until(\"3.12\")
x: Str
@since(\"3.12\")
@until(\"3.12\")
y: Int
@until(\"3.11\")
x: Bytes
z: Int
"
        );
    }

    #[test]
    fn version_guard_rest() {
        // the unconditional definition is left with the other versions
        let src = "\
import sys
if sys.version_info >= (3, 13):
    @overload
    def f(x: int) -> int: ...
@overload
def f(x: str) -> str: ...
";
        assert_eq!(
            conv(src),
            "\
@since(\"3.13\")
f: (x: Int) -> Int
@until(\"3.12\")
f: (x: Str) -> Str
"
        );
    }

    #[test]
    fn version_guard_in_class() {
        let src = "\
import sys
class C:
    if sys.version_info >= (3, 13):
        def __init__(self, x: int) -> None: ...
        def added(self) -> int: ...
    else:
        def __init__(self) -> None: ...
    def plain(self) -> int: ...
";
        assert_eq!(
            conv(src),
            "\
C: ClassType
C.
    @since(\"3.13\")
    __call__: (x: Int) -> C
    @until(\"3.12\")
    __call__: () -> C
    @since(\"3.13\")
    added: (self: C) -> Int
    plain: (self: C) -> Int
"
        );
    }

    #[test]
    fn version_guard_around_class() {
        let src = "\
import sys
if sys.version_info >= (3, 13):
    class New:
        def f(self) -> int: ...
";
        // using `New` is reported already: `f` need not be
        assert_eq!(
            conv(src),
            "\
@since(\"3.13\")
New: ClassType
New.
    __call__: (*args: Obj) -> New
    f: (self: New) -> Int
"
        );
    }

    #[test]
    fn version_guard_two_classes() {
        let src = "\
import sys
if sys.version_info >= (3, 13):
    class C:
        def f(self) -> int: ...
else:
    class C:
        def f(self) -> str: ...
";
        assert_eq!(
            conv(src),
            "\
@since(\"3.13\")
C: ClassType
C.
    @since(\"3.13\")
    __call__: (*args: Obj) -> C
    @since(\"3.13\")
    f: (self: C) -> Int
@until(\"3.12\")
C: ClassType
C.
    @until(\"3.12\")
    __call__: (*args: Obj) -> C
    @until(\"3.12\")
    f: (self: C) -> Str
"
        );
    }

    #[test]
    fn version_guard_import_or_alias() {
        let src = "\
import sys
if sys.version_info >= (3, 11):
    from enum import StrEnum
    Old = int
    from asyncio import timeout as wait
else:
    class StrEnum(str): ...
    class Old: ...
    def wait() -> int: ...
    def gone() -> int: ...
class C:
    def f(self) -> int: ...
    if sys.version_info >= (3, 13):
        g = f
    else:
        def g(self) -> int: ...
";
        assert_eq!(
            conv(src),
            "\
StrEnum: ClassType
StrEnum.
    __call__: (*args: Obj) -> StrEnum
Old: ClassType
Old.
    __call__: (*args: Obj) -> Old
wait: () -> Int
@until(\"3.10\")
gone: () -> Int
C: ClassType
C.
    __call__: (*args: Obj) -> C
    f: (self: C) -> Int
    g: (self: C) -> Int
"
        );
    }

    #[test]
    fn py_version_guard() {
        let src = "\
import sys
if sys.version_info >= (3, 13):
    from warnings import deprecated
else:
    def deprecated(msg): return msg
if sys.version_info >= (3, 13):
    new = object()
";
        // `deprecated` exists in every version
        assert_eq!(
            convert_py_to_decl(src).unwrap(),
            "\
deprecated: (msg: Obj) -> Obj
@since(\"3.13\")
new: Obj
sys: Obj
"
        );
    }

    #[test]
    fn literal_types() {
        let src = "\
from typing import Literal
def f(mode: Literal[\"r\", \"w\"]) -> Literal[0, 1]: ...
";
        assert_eq!(conv(src), "f: (mode: {\"r\", \"w\"}) -> {0, 1}\n");
    }

    #[test]
    fn callable() {
        let src = "\
from typing import Callable
def f(cb: Callable[[int, str], bool]) -> Callable[..., int]: ...
";
        assert_eq!(
            conv(src),
            "f: (cb: ((Int, Str) -> Bool)) -> ((*args: Obj) -> Int)\n"
        );
    }

    #[test]
    fn type_alias() {
        let src = "\
from typing import Union
Num = Union[int, float]
def f(x: Num) -> Num: ...
";
        assert_eq!(conv(src), "f: (x: Int or Float) -> Int or Float\n");
    }

    #[test]
    fn module_vars() {
        let src = "\
VERSION: str
DEBUG: bool = False
MAX = 100
";
        assert_eq!(conv(src), "VERSION: Str\nDEBUG: Bool\nMAX: Int\n");
    }

    #[test]
    fn private_names_skipped() {
        let src = "\
def _private() -> None: ...
class _Hidden: ...
_secret: int
x: int
";
        assert_eq!(conv(src), "x: Int\n");
    }

    #[test]
    fn imports_skipped() {
        let src = "\
import os
from collections.abc import Iterable
def f(xs: Iterable[int]) -> int: ...
";
        assert_eq!(conv(src), "f: (xs: Iterable(Int)) -> Int\n");
    }

    #[test]
    fn forward_reference() {
        let src = "\
def make() -> \"Widget\": ...
class Widget:
    def __init__(self) -> None: ...
";
        let expected = "\
make: () -> Widget
Widget: ClassType
Widget.
    __call__: () -> Widget
";
        assert_eq!(conv(src), expected);
    }

    #[test]
    fn unknown_types_become_obj() {
        let src = "\
from os import PathLike
def f(p: PathLike) -> SomeUnknown: ...
";
        assert_eq!(conv(src), "f: (p: Obj) -> Obj\n");
    }

    fn conv_py(src: &str) -> String {
        convert_py_to_decl(src).unwrap()
    }

    #[test]
    fn py_annotated_function_with_body() {
        let src = "\
def add(a: int, b: int) -> int:
    return a + b
";
        assert_eq!(conv_py(src), "add: (a: Int, b: Int) -> Int\n");
    }

    #[test]
    fn py_unannotated_return() {
        let src = "\
def log(msg):
    print(msg)

def add1(x):
    return x + 1
";
        assert_eq!(
            conv_py(src),
            "log: (msg: Obj) -> NoneType\nadd1: (x: Obj) -> Obj\n"
        );
    }

    #[test]
    fn py_generator_returns_obj() {
        let src = "\
def gen(n: int):
    for i in range(n):
        yield i
";
        assert_eq!(conv_py(src), "gen: (n: Int) -> Obj\n");
    }

    #[test]
    fn py_unannotated_module_vars() {
        let src = "\
MAX = 100
data = load()
a, b = 1, 2
";
        assert_eq!(conv_py(src), "MAX: Int\ndata: Obj\na: Obj\nb: Obj\n");
    }

    #[test]
    fn py_imports_declared_obj() {
        let src = "\
from __future__ import annotations
import os
import os.path
import numpy as np
from collections import OrderedDict
from typing import List

def f(xs: List[int]) -> int:
    return xs[0]
";
        // typing/__future__ imports are omitted; `import os.path` re-binds `os`
        assert_eq!(
            conv_py(src),
            "f: (xs: [Int; _]) -> Int\nos: Obj\nnp: Obj\nOrderedDict: Obj\n"
        );
    }

    #[test]
    fn py_try_import_fallback() {
        let src = "\
try:
    import ujson as json
except ImportError:
    import json

def dumps(obj: object) -> str:
    return json.dumps(obj)
";
        assert_eq!(conv_py(src), "dumps: (obj: Obj) -> Str\njson: Obj\n");
    }

    #[test]
    fn py_alias_still_declared() {
        let src = "\
from typing import Union
Num = Union[int, float]
def f(x: Num) -> Num:
    return x
";
        // the alias resolves inline in annotations, but the name itself
        // also exists as a module attribute at runtime
        assert_eq!(
            conv_py(src),
            "Num: Obj\nf: (x: Int or Float) -> Int or Float\n"
        );
    }

    #[test]
    fn py_init_self_attrs() {
        let src = "\
class Point:
    def __init__(self, x: int, y: int) -> None:
        self.x: int = x
        self.y = y
        self._priv = 0

    def norm(self) -> float:
        return (self.x ** 2 + self.y ** 2) ** 0.5
";
        let expected = "\
Point: ClassType
Point.
    __call__: (x: Int, y: Int) -> Point
    x: Int
    y: Obj
    norm: (self: Point) -> Float
";
        assert_eq!(conv_py(src), expected);
    }

    #[test]
    fn py_star_import_bails() {
        assert!(convert_py_to_decl("from os.path import *\nX = 1\n").is_err());
    }

    #[test]
    fn py_module_getattr_bails() {
        let src = "\
def __getattr__(name):
    return 0
";
        assert!(convert_py_to_decl(src).is_err());
    }

    #[test]
    fn py_output_is_valid_erg() {
        let src = "\
import re
from typing import Optional

PATTERN = re.compile(r\"x\")
LIMIT = 8

class Cache:
    version = 2

    def __init__(self, size: int = 64) -> None:
        self.size = size
        self.entries = {}

    def get(self, key: str) -> Optional[bytes]:
        return self.entries.get(key)

    def clear(self):
        self.entries = {}

def helper(x, y=1):
    return x + y
";
        let out = conv_py(src);
        assert!(parses_ok(&out), "generated decl does not parse:\n{out}");
        assert!(out.contains("PATTERN: Obj"));
        assert!(out.contains("LIMIT: Int"));
        assert!(out.contains("__call__: (size := Int) -> Cache"));
        assert!(out.contains("version: Int"));
        assert!(out.contains("size: Obj"));
        assert!(out.contains("entries: Obj"));
        assert!(out.contains("get: (self: Cache, key: Str) -> Bytes or NoneType"));
        assert!(out.contains("clear: (self: Cache) -> NoneType"));
        assert!(out.contains("helper: (x: Obj, y := Obj) -> Obj"));
        assert!(out.contains("re: Obj"));
    }

    #[test]
    fn output_is_valid_erg() {
        // every emitted chunk must parse; otherwise assemble() drops it
        let src = "\
from typing import TypeVar, Optional
T = TypeVar(\"T\")
class Conn:
    timeout: float
    def __init__(self, host: str, port: int = 80) -> None: ...
    def send(self, data: bytes) -> Optional[int]: ...
def connect(host: str, *, retries: int = 3) -> Conn: ...
";
        let out = conv(src);
        assert!(parses_ok(&out), "generated decl does not parse:\n{out}");
        assert!(out.contains("connect: (host: Str, retries := Int) -> Conn"));
        assert!(out.contains("__call__: (host: Str, port := Int) -> Conn"));
        assert!(out.contains("send: (self: Conn, data: Bytes) -> Int or NoneType"));
    }
}
