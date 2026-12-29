use std::cell::RefCell;
use std::mem::{replace, take};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use erg_common::Str;
use erg_common::config::ErgConfig;
use erg_common::dict::Dict as Dic;
use erg_common::env::{erg_pkgs_path, erg_std_path};
use erg_common::fresh::SharedFreshNameGenerator;
use erg_common::log;
use erg_common::pathutil::{remove_verbatim, squash};
use erg_common::traits::{Locational, Stream};

use erg_parser::ast::{DefId, OperationKind};
use erg_parser::token::{DOT, EQUAL, Token, TokenKind};

use crate::ty::value::ValueObj;

use crate::hir::*;
use crate::module::SharedModuleCache;
use crate::ty::{HasType, Type};

pub struct Mod {
    variable: Expr,
    definition: Expr,
}

impl Mod {
    const fn new(variable: Expr, definition: Expr) -> Self {
        Self {
            variable,
            definition,
        }
    }
}

/// The function a transpiled program imports its modules with.
pub(crate) const IMPORT_MODULE: &str = "#import_module";

/// The function that imports a Python module of the program from outside of the directory of
/// the main module (`lib/core/_erg_import.py`).
pub(crate) const IMPORT_LOCAL: &str = "import_local__";

/// The name of the module that holds the runtime (`Nat`, `Error`, ...) in the package
/// of a transpiled program.
pub(crate) const RUNTIME_MODULE: &str = "_runtime";

/// The name in the package under which the modules of a transpiled program import the main
/// one. There is no such file: the main module enters itself into `sys.modules`.
pub(crate) const MAIN_MODULE: &str = "_main";

/// Where Python finds a module.
#[derive(Debug)]
enum PyModulePath {
    /// On `sys.path`, by this path
    OnSysPath(PathBuf),
    /// In the directory `root`, given from that of the main module
    Local { root: String, name: String },
}

/// An Erg module that is written to a Python file of its own.
#[derive(Debug)]
pub struct SeparateModule {
    /// The name in the package of the program
    pub name: Str,
    pub hir: HIR,
    pub cfg: ErgConfig,
}

/// The modules of a program that are kept apart instead of being linked into it.
#[derive(Debug)]
struct SeparateModules {
    /// The package they are put in
    package: Str,
    /// Where the main module is
    root: PathBuf,
    names: Dic<PathBuf, Str>,
    modules: Vec<SeparateModule>,
}

impl SeparateModules {
    /// The files are all put in one directory (`foo/bar.er` is `foo_bar.py`): importing
    /// `foo.bar` in Python would run `foo` first, and `foo` can be a file and a
    /// directory at once.
    fn name(&mut self, path: &Path) -> Str {
        if let Some(name) = self.names.get(path) {
            return name.clone();
        }
        let full = canonicalize(path);
        let relative = [&self.root, erg_std_path(), erg_pkgs_path()]
            .into_iter()
            .find_map(|root| full.strip_prefix(canonicalize(root)).ok())
            .or(full.file_name().map(Path::new))
            .unwrap_or(&full)
            .to_string_lossy();
        let relative = relative.trim_end_matches(".er").trim_end_matches(".d");
        let base = py_module_name(
            relative
                .trim_end_matches("__init__")
                .trim_end_matches(['/', '\\']),
        );
        let is_taken = |name: &str| {
            // the file system may not tell the cases apart
            name.eq_ignore_ascii_case(RUNTIME_MODULE)
                || name.eq_ignore_ascii_case(MAIN_MODULE)
                || self.names.values().any(|n| n.eq_ignore_ascii_case(name))
        };
        let name = std::iter::once(base.clone())
            .chain((2..).map(|i| format!("{base}_{i}")))
            .find(|name| !is_taken(name))
            .unwrap();
        let name = Str::from(name);
        self.names.insert(path.to_path_buf(), name.clone());
        name
    }

    fn import(&self, name: &str, line: u32) -> Expr {
        let full_name = format!("\"{}.{name}\"", self.package);
        let token = Token::new_fake(TokenKind::StrLit, full_name, line, 0, 0);
        let import = Accessor::public_with_line(Str::ever(IMPORT_MODULE), line);
        Expr::Accessor(import).call1(Expr::from(Literal::try_from(token).unwrap()))
    }
}

fn canonicalize(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or(path.to_path_buf())
}

/// The path of `dir` from `base`, both canonical. It is `dir` if they are on different drives.
fn relative_path(dir: &Path, base: &Path) -> String {
    let common = dir
        .components()
        .zip(base.components())
        .take_while(|(l, r)| l == r)
        .count();
    if common == 0 {
        return remove_verbatim(dir).replace('\\', "/");
    }
    let ups = base.components().skip(common).map(|_| "..".into());
    let downs = dir.components().skip(common);
    ups.chain(downs.map(|comp| comp.as_os_str().to_string_lossy()))
        .collect::<Vec<_>>()
        .join("/")
}

/// `name` with what cannot be in the name of a Python module replaced.
fn py_module_name(name: &str) -> String {
    let mut res = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect::<String>();
    if !res.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        res.insert(0, '_');
    }
    res
}

/// Link code using the module cache.
/// Erg links all non-Python modules into a single pyc file.
pub struct HIRLinker<'a> {
    cfg: &'a ErgConfig,
    mod_cache: &'a SharedModuleCache,
    removed_mods: Rc<RefCell<Dic<PathBuf, Mod>>>,
    /// The variable of the module being linked. `None` in the main module, and in one that
    /// is kept apart: those are found by their `__name__`.
    current: Option<Expr>,
    /// `Some` if the modules are to be kept apart
    separate: Option<Rc<RefCell<SeparateModules>>>,
    /// The directory of the main module, which is on `sys.path`
    main_dir: PathBuf,
    /// `None` if the main module is not a file
    main_path: Option<PathBuf>,
    fresh_gen: SharedFreshNameGenerator,
}

impl<'a> HIRLinker<'a> {
    pub fn new(cfg: &'a ErgConfig, mod_cache: &'a SharedModuleCache) -> Self {
        Self {
            cfg,
            mod_cache,
            removed_mods: Rc::new(RefCell::new(Dic::new())),
            current: None,
            separate: None,
            main_dir: canonicalize(&cfg.input.dir()),
            main_path: cfg.input.path().canonicalize().ok(),
            fresh_gen: SharedFreshNameGenerator::new("hir_linker"),
        }
    }

    fn inherit(&self, cfg: &'a ErgConfig) -> Self {
        Self {
            cfg,
            mod_cache: self.mod_cache,
            removed_mods: self.removed_mods.clone(),
            current: None,
            separate: self.separate.clone(),
            main_dir: self.main_dir.clone(),
            main_path: self.main_path.clone(),
            fresh_gen: self.fresh_gen.clone(),
        }
    }

    pub fn link(&self, mut main: HIR) -> HIR {
        log!(info "the linking process has started.");
        for chunk in main.module.iter_mut() {
            self.replace_import(chunk);
        }
        // declare all modules first (due to cyclic modules)
        for (i, module) in self.removed_mods.borrow_mut().values_mut().enumerate() {
            main.module.insert(i, take(&mut module.definition));
        }
        for chunk in main.module.iter_mut() {
            Self::resolve_pymod_path(chunk);
        }
        log!(info "linked:\n{main}");
        main
    }

    /// Links `main` without putting the Erg modules it imports into it. Each of them is
    /// returned as a module of `package`, and an import is a call of [`IMPORT_MODULE`].
    pub fn link_separately(mut self, main: HIR) -> (HIR, Str, Vec<SeparateModule>) {
        let package = format!("{}_erg", py_module_name(&self.cfg.input.file_stem()));
        let package = Str::from(package);
        let separate = Rc::new(RefCell::new(SeparateModules {
            package: package.clone(),
            root: self.main_dir.clone(),
            names: Dic::new(),
            modules: vec![],
        }));
        self.separate = Some(separate.clone());
        let main = self.link_child(main);
        let modules = take(&mut separate.borrow_mut().modules);
        (main, package, modules)
    }

    fn link_child(&self, mut hir: HIR) -> HIR {
        for chunk in hir.module.iter_mut() {
            self.replace_import(chunk);
        }
        for chunk in hir.module.iter_mut() {
            Self::resolve_pymod_path(chunk);
        }
        hir
    }

    /// ```erg
    /// urllib = pyimport "urllib"
    /// urllib.request.urlopen! "https://example.com"
    /// ```
    /// ↓
    /// ```python
    /// urllib = __import__("urllib")
    /// import urllib.request
    /// urllib.request.urlopen("https://example.com")
    /// ```
    /// other example:
    /// ```erg
    /// mpl = pyimport "matplotlib"
    /// mpl.pyplot.plot! [1, 2, 3]
    /// ```
    /// ↓
    /// ```python
    /// mpl = __import__("matplotlib")
    /// import matplotlib.pyplot # mpl.pyplot.foo is now allowed
    /// mpl.pyplot.plot([1, 2, 3])
    /// ```
    fn resolve_pymod_path(expr: &mut Expr) {
        match expr {
            Expr::Literal(_) => {}
            Expr::Accessor(acc) => {
                if let Accessor::Attr(attr) = acc {
                    Self::resolve_pymod_path(&mut attr.obj);
                    if acc.ref_t().is_py_module() {
                        let import = Expr::Import(acc.clone());
                        *expr = Expr::Compound(Block::new(vec![import, take(expr)]));
                    }
                }
            }
            Expr::List(list) => match list {
                List::Normal(lis) => {
                    for elem in lis.elems.pos_args.iter_mut() {
                        Self::resolve_pymod_path(&mut elem.expr);
                    }
                }
                List::WithLength(lis) => {
                    Self::resolve_pymod_path(&mut lis.elem);
                    if let Some(len) = lis.len.as_deref_mut() {
                        Self::resolve_pymod_path(len);
                    }
                }
                _ => todo!(),
            },
            Expr::Tuple(tuple) => match tuple {
                Tuple::Normal(tup) => {
                    for elem in tup.elems.pos_args.iter_mut() {
                        Self::resolve_pymod_path(&mut elem.expr);
                    }
                }
            },
            Expr::Set(set) => match set {
                Set::Normal(st) => {
                    for elem in st.elems.pos_args.iter_mut() {
                        Self::resolve_pymod_path(&mut elem.expr);
                    }
                }
                Set::WithLength(st) => {
                    Self::resolve_pymod_path(&mut st.elem);
                    Self::resolve_pymod_path(&mut st.len);
                }
            },
            Expr::Dict(dict) => match dict {
                Dict::Normal(dic) => {
                    for elem in dic.kvs.iter_mut() {
                        Self::resolve_pymod_path(&mut elem.key);
                        Self::resolve_pymod_path(&mut elem.value);
                    }
                }
                other => todo!("{other}"),
            },
            Expr::Record(record) => {
                for attr in record.attrs.iter_mut() {
                    for chunk in attr.body.block.iter_mut() {
                        Self::resolve_pymod_path(chunk);
                    }
                }
            }
            Expr::BinOp(binop) => {
                Self::resolve_pymod_path(&mut binop.lhs);
                Self::resolve_pymod_path(&mut binop.rhs);
            }
            Expr::UnaryOp(unaryop) => {
                Self::resolve_pymod_path(&mut unaryop.expr);
            }
            Expr::Call(call) => {
                Self::resolve_pymod_path(&mut call.obj);
                for arg in call.args.pos_args.iter_mut() {
                    Self::resolve_pymod_path(&mut arg.expr);
                }
                for arg in call.args.kw_args.iter_mut() {
                    Self::resolve_pymod_path(&mut arg.expr);
                }
            }
            Expr::Def(def) => {
                for chunk in def.body.block.iter_mut() {
                    Self::resolve_pymod_path(chunk);
                }
            }
            Expr::Lambda(lambda) => {
                for chunk in lambda.body.iter_mut() {
                    Self::resolve_pymod_path(chunk);
                }
            }
            Expr::ClassDef(class_def) => {
                for def in class_def.all_methods_mut() {
                    Self::resolve_pymod_path(def);
                }
            }
            Expr::PatchDef(patch_def) => {
                for def in patch_def.methods.iter_mut() {
                    Self::resolve_pymod_path(def);
                }
            }
            Expr::ReDef(redef) => {
                // REVIEW:
                for chunk in redef.block.iter_mut() {
                    Self::resolve_pymod_path(chunk);
                }
            }
            Expr::TypeAsc(tasc) => Self::resolve_pymod_path(&mut tasc.expr),
            Expr::Code(chunks) | Expr::Compound(chunks) => {
                for chunk in chunks.iter_mut() {
                    Self::resolve_pymod_path(chunk);
                }
            }
            Expr::Import(_) => {}
            Expr::Dummy(_) => {}
        }
    }

    /// The value of a patch is the module it is defined in: its methods are functions of the
    /// module. `Rev = pat.Rev` is `Rev = pat`, and `Rev.twice("ab")` is found in `Rev`.
    fn replace_patch(&self, expr: &mut Expr) {
        match expr {
            Expr::Accessor(Accessor::Ident(_)) => *expr = self.self_module(),
            Expr::Accessor(Accessor::Attr(attr)) => {
                *expr = take(&mut *attr.obj);
                self.replace_import(expr);
            }
            _ => {}
        }
    }

    /// `expr` of `expr.attr`: a patch is only a part of the name there (`Rev.twice`)
    fn replace_import_in_obj(&self, expr: &mut Expr) {
        match expr {
            Expr::Accessor(Accessor::Attr(attr)) if attr.ref_t() == &Type::Patch => {
                self.replace_import(&mut attr.obj)
            }
            Expr::Accessor(acc) if acc.ref_t() == &Type::Patch => {}
            _ => self.replace_import(expr),
        }
    }

    fn replace_import(&self, expr: &mut Expr) {
        if expr.ref_t() == &Type::Patch {
            return self.replace_patch(expr);
        }
        match expr {
            Expr::Literal(_) => {}
            Expr::Accessor(acc) => {
                /*if acc.ref_t().is_py_module() {
                    let import = Expr::Import(acc.clone());
                    *expr = Expr::Compound(Block::new(vec![import, mem::take(expr)]));
                }*/
                match acc {
                    Accessor::Attr(attr) => {
                        self.replace_import_in_obj(&mut attr.obj);
                        if attr.ident.inspect() == "__file__"
                            && attr.ident.vi.def_loc.module.is_none()
                        {
                            *expr = self.__file__();
                        }
                    }
                    Accessor::Ident(ident) => match &ident.inspect()[..] {
                        "module" => {
                            *expr = self.self_module();
                        }
                        "global" => {
                            *expr = Expr::from(Identifier::static_public("__builtins__"));
                        }
                        "__file__" if ident.vi.def_loc.module.is_none() => {
                            *expr = self.__file__();
                        }
                        _ => {}
                    },
                }
            }
            Expr::List(list) => match list {
                List::Normal(lis) => {
                    for elem in lis.elems.pos_args.iter_mut() {
                        self.replace_import(&mut elem.expr);
                    }
                }
                List::WithLength(lis) => {
                    self.replace_import(&mut lis.elem);
                    if let Some(len) = lis.len.as_deref_mut() {
                        self.replace_import(len);
                    }
                }
                _ => todo!(),
            },
            Expr::Tuple(tuple) => match tuple {
                Tuple::Normal(tup) => {
                    for elem in tup.elems.pos_args.iter_mut() {
                        self.replace_import(&mut elem.expr);
                    }
                }
            },
            Expr::Set(set) => match set {
                Set::Normal(st) => {
                    for elem in st.elems.pos_args.iter_mut() {
                        self.replace_import(&mut elem.expr);
                    }
                }
                Set::WithLength(st) => {
                    self.replace_import(&mut st.elem);
                    self.replace_import(&mut st.len);
                }
            },
            Expr::Dict(dict) => match dict {
                Dict::Normal(dic) => {
                    for elem in dic.kvs.iter_mut() {
                        self.replace_import(&mut elem.key);
                        self.replace_import(&mut elem.value);
                    }
                }
                other => todo!("{other}"),
            },
            Expr::Record(record) => {
                for attr in record.attrs.iter_mut() {
                    for chunk in attr.body.block.iter_mut() {
                        self.replace_import(chunk);
                    }
                }
            }
            Expr::BinOp(binop) => {
                self.replace_import(&mut binop.lhs);
                self.replace_import(&mut binop.rhs);
            }
            Expr::UnaryOp(unaryop) => {
                self.replace_import(&mut unaryop.expr);
            }
            Expr::Call(call) => match call.additional_operation() {
                Some(OperationKind::Import) => {
                    self.replace_erg_import(expr);
                }
                Some(OperationKind::PyImport) => {
                    self.replace_py_import(expr);
                }
                _ => {
                    if call.attr_name.is_some() {
                        self.replace_import_in_obj(&mut call.obj);
                    } else {
                        self.replace_import(&mut call.obj);
                    }
                    for arg in call.args.pos_args.iter_mut() {
                        self.replace_import(&mut arg.expr);
                    }
                    if let Some(arg) = call.args.var_args.as_deref_mut() {
                        self.replace_py_import(&mut arg.expr);
                    }
                    for arg in call.args.kw_args.iter_mut() {
                        self.replace_import(&mut arg.expr);
                    }
                }
            },
            Expr::Def(def) => {
                for chunk in def.body.block.iter_mut() {
                    self.replace_import(chunk);
                }
            }
            Expr::Lambda(lambda) => {
                for chunk in lambda.body.iter_mut() {
                    self.replace_import(chunk);
                }
            }
            Expr::ClassDef(class_def) => {
                for def in class_def.all_methods_mut() {
                    self.replace_import(def);
                }
            }
            Expr::PatchDef(patch_def) => {
                for def in patch_def.methods.iter_mut() {
                    self.replace_import(def);
                }
            }
            Expr::ReDef(redef) => {
                // REVIEW:
                for chunk in redef.block.iter_mut() {
                    self.replace_import(chunk);
                }
            }
            Expr::TypeAsc(tasc) => self.replace_import(&mut tasc.expr),
            Expr::Code(chunks) | Expr::Compound(chunks) => {
                for chunk in chunks.iter_mut() {
                    self.replace_import(chunk);
                }
            }
            Expr::Import(_) => unreachable!(),
            Expr::Dummy(_) => {}
        }
    }

    /// `module`. The `__name__` of a module that is linked into the main one is `__main__`
    /// like that one's, so it cannot be used to find the module.
    fn self_module(&self) -> Expr {
        if let Some(module) = &self.current {
            return module.clone();
        }
        Self::module_of_name()
    }

    fn module_of_name() -> Expr {
        let __import__ = Identifier::static_public("__import__");
        let __name__ = Identifier::static_public("__name__");
        Expr::from(__import__).call1(Expr::from(__name__))
    }

    fn __file__(&self) -> Expr {
        let path = self.cfg.input.path().to_path_buf();
        let token = Token::new_fake(
            TokenKind::StrLit,
            format!(
                "\"{}\"",
                path.canonicalize().unwrap_or(path).to_string_lossy()
            ),
            0,
            0,
            0,
        );
        let lit = Literal::try_from(token).unwrap();
        Expr::from(lit)
    }

    /// ```erg
    /// x = import "mod"
    /// ```
    /// ↓
    /// ```python
    /// x =
    ///     _x = ModuleType("mod")
    ///     _x.__dict__.update(locals()) # `Nat`, etc. are in locals but treated as globals, so they cannot be put in the third argument of exec.
    ///     exec(code, _x.__dict__)  # `code` is the mod's content
    ///     _x
    /// ```
    fn replace_erg_import(&self, expr: &mut Expr) {
        let line = expr.ln_begin().unwrap_or(0);
        let Some(path) = expr.ref_t().module_path() else {
            unreachable!()
        };
        // # module.er
        // self = import "module"
        // ↓
        // # module.er
        // self = __import__(__name__)
        if matches!((path.canonicalize(), self.cfg.input.path().canonicalize()), (Ok(l), Ok(r)) if l == r)
        {
            *expr = self.self_module();
            return;
        }
        // The main module is running already, and what is linked into it has its `__name__`
        let is_main = self.main_path.is_some() && path.canonicalize().ok() == self.main_path;
        if is_main && self.separate.is_none() {
            *expr = Self::module_of_name();
            return;
        }
        // In the case of REPL, entries cannot be used up
        let hir_cfg = if self.cfg.input.is_repl() {
            self.mod_cache
                .get(path.as_path())
                .and_then(|entry| entry.hir.clone().map(|hir| (hir, entry.cfg().clone())))
        } else {
            self.mod_cache
                .remove(path.as_path())
                .and_then(|entry| entry.hir.map(|hir| (hir, entry.module.context.cfg.clone())))
        };
        if let Some(separate) = &self.separate {
            if is_main {
                *expr = separate.borrow().import(MAIN_MODULE, line);
                return;
            }
            let is_known = separate.borrow().names.get(&path).is_some();
            if hir_cfg.is_none() && !is_known {
                log!(err "{expr}");
                return;
            }
            let name = separate.borrow_mut().name(&path);
            if let Some((hir, cfg)) = hir_cfg {
                let hir = self.inherit(&cfg).link_child(hir);
                let module = SeparateModule {
                    name: name.clone(),
                    hir,
                    cfg,
                };
                separate.borrow_mut().modules.push(module);
            }
            *expr = separate.borrow().import(&name, line);
            return;
        }
        let Expr::Call(call) = expr else {
            log!(err "{expr}");
            return;
        };
        let Some(mod_name) = call.args.get_left_or_key("Path") else {
            log!(err "{call}");
            return;
        };
        // let sig = option_enum_unwrap!(&def.sig, Signature::Var)
        //    .unwrap_or_else(|| todo!("module subroutines are not allowed"));
        if let Some((hir, cfg)) = hir_cfg {
            *expr = self.modularize(mod_name.clone(), hir, cfg, line, path);
        } else if let Some(module) = self.removed_mods.borrow().get(&path) {
            *expr = module.variable.clone();
        }
    }

    fn modularize(
        &self,
        mod_name: Expr,
        hir: HIR,
        cfg: ErgConfig,
        line: u32,
        path: PathBuf,
    ) -> Expr {
        let tmp = Identifier::private_with_line(self.fresh_gen.fresh_varname(), line);
        let mod_var = Expr::Accessor(Accessor::Ident(tmp.clone()));
        let module_type =
            Expr::Accessor(Accessor::private_with_line(Str::ever("#ModuleType"), line));
        let args = Args::single(PosArg::new(mod_name));
        let block = Block::new(vec![module_type.call_expr(args)]);
        let mod_def = Expr::Def(Def::new(
            Signature::Var(VarSignature::global(tmp, None)),
            DefBody::new(EQUAL, block, DefId(0)),
        ));
        self.removed_mods
            .borrow_mut()
            .insert(path, Mod::new(mod_var.clone(), mod_def));
        let mut linker = self.inherit(&cfg);
        linker.current = Some(mod_var.clone());
        let hir = linker.link_child(hir);
        let code = Expr::Code(Block::new(Vec::from(hir.module)));
        let __dict__ = Identifier::static_public("__dict__");
        let m_dict = mod_var.clone().attr_expr(__dict__);
        let locals = Expr::Accessor(Accessor::public_with_line(Str::ever("locals"), line));
        let locals_call = locals.call_expr(Args::empty());
        let args = Args::single(PosArg::new(locals_call));
        let mod_update = Expr::Call(Call::new(
            m_dict.clone(),
            Some(Identifier::static_public("update")),
            args,
        ));
        let exec = Expr::Accessor(Accessor::public_with_line(Str::ever("exec"), line));
        let args = Args::pos_only(vec![PosArg::new(code), PosArg::new(m_dict)], None);
        let exec_code = exec.call_expr(args);
        let compound = Block::new(vec![mod_update, exec_code, mod_var]);
        Expr::Compound(compound)
    }

    /// The path by which Python finds the module `name` imported by the module being
    /// linked.
    ///
    /// A module that belongs to the program is named from the directory of the main module,
    /// where Python looks first when it runs a script (`CodeObj::exec` sees to it too).
    ///
    /// If it is not in there, it is named from its own directory, or from where the package
    /// it is in begins: what it imports itself is found from there.
    fn py_module_path(&self, name: &Path) -> PyModulePath {
        let target = squash(canonicalize(&self.cfg.input.dir()).join(name));
        let is_relative = matches!(
            name.components().next(),
            Some(Component::CurDir | Component::ParentDir)
        );
        let exists =
            || target.with_extension("py").is_file() || target.join("__init__.py").is_file();
        let is_local = || match self.cfg.input.resolve_decl_path(name, self.cfg) {
            Some(decl) => Self::is_decl_of(&canonicalize(&decl), &target),
            None => exists(),
        };
        if is_relative || is_local() {
            match target.strip_prefix(&self.main_dir) {
                Ok(path) if path != Path::new("") => {
                    return PyModulePath::OnSysPath(path.to_path_buf());
                }
                // `numpy.d.er` can be there without a `numpy.py`
                Err(_) if is_relative || exists() => {
                    if let Some(local) = self.local_py_module(&target) {
                        return local;
                    }
                }
                _ => {}
            }
        }
        PyModulePath::OnSysPath(squash(name.to_path_buf()))
    }

    fn local_py_module(&self, target: &Path) -> Option<PyModulePath> {
        let mut root = target.parent()?;
        while root.join("__init__.py").is_file() {
            root = root.parent()?;
        }
        let name = target.strip_prefix(root).ok()?;
        Some(PyModulePath::Local {
            root: relative_path(root, &self.main_dir),
            name: name.to_string_lossy().replace(['/', '\\'], "."),
        })
    }

    /// Whether `decl` is where the types of the module `target` are declared:
    /// `target.d.er`, `target/__init__.d.er`, `__pycache__/target.d.er`, ...
    fn is_decl_of(decl: &Path, target: &Path) -> bool {
        let Some(rest) = target.parent().and_then(|dir| decl.strip_prefix(dir).ok()) else {
            return false;
        };
        let Some(first) = rest.iter().next().map(|first| first.to_string_lossy()) else {
            return false;
        };
        first == "__pycache__"
            || first.split('.').next().map(Into::into)
                == target.file_name().map(|name| name.to_string_lossy())
    }

    /// ```erg
    /// x = pyimport "x" # called from dir "a"
    /// ```
    /// ↓
    /// ```python
    /// x = __import__("a.x").x
    /// ```
    /// or, if it is not in the directory of the main module,
    /// ```python
    /// x = import_local__("../a", "x")
    /// ```
    fn replace_py_import(&self, expr: &mut Expr) {
        let args = if let Expr::Call(call) = expr {
            &mut call.args
        } else {
            log!(err "{expr}");
            return;
        };
        let Some(Expr::Literal(mod_name_lit)) = args.remove_left_or_key("Path") else {
            log!(err "{args}");
            return;
        };
        let ValueObj::Str(mod_name_str) = mod_name_lit.value.clone() else {
            log!(err "{mod_name_lit}");
            return;
        };
        let str_lit = |value: String| {
            let token = Token::new_fake(
                TokenKind::StrLit,
                format!("\"{value}\""),
                mod_name_lit.ln_begin().unwrap(),
                mod_name_lit.col_begin().unwrap(),
                mod_name_lit.col_end().unwrap(),
            );
            PosArg::new(Expr::Literal(Literal::new(value.into(), token)))
        };
        let dir = match self.py_module_path(Path::new(&mod_name_str[..])) {
            PyModulePath::OnSysPath(dir) => dir,
            PyModulePath::Local { root, name } => {
                let args = Args::pos_only(vec![str_lit(root), str_lit(name)], None);
                let line = expr.ln_begin().unwrap_or(0);
                let import = Accessor::public_with_line(Str::ever(IMPORT_LOCAL), line);
                *expr = Expr::Accessor(import).call_expr(args);
                return;
            }
        };
        let mut comps = dir.components();
        let _first = comps.next();
        let path = dir.to_string_lossy().replace(['/', '\\'], ".");
        args.insert_pos(0, str_lit(path));
        let line = expr.ln_begin().unwrap_or(0);
        for attr in comps {
            *expr =
                replace(expr, Expr::Code(Block::empty())).attr_expr(Identifier::public_with_line(
                    DOT,
                    Str::rc(attr.as_os_str().to_str().unwrap()),
                    line,
                ));
        }
    }
}
