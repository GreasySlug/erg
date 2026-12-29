//! The variables of a module that is part of an import cycle.
//!
//! If `a` imports `b` and `b` imports `a`, `b` is checked (`lower_inline_module`) before what
//! `a` defines below the import. The types of functions and classes are known by then, from
//! `Context::register_defs`; that of a variable is the type of its value, which has yet to be
//! checked. It is determined ahead of time here, as far as it does not depend on more than
//! can be known.
use erg_common::dict;
use erg_common::error::Location;
use erg_common::set::Set;
use erg_common::traits::{Locational, Stream, Traversable};
use erg_common::{Str, switch_lang};

use erg_parser::ast::{self, AST, DefId, VarName};
use erg_parser::build_ast::ASTBuildable;

use crate::context::{Context, ControlKind, ModuleContext};
use crate::error::{LowerError, LowerErrors};
use crate::hir;
use crate::lower::GenericASTLowerer;
use crate::ty::Type;
use crate::ty::value::GenTypeObj;

/// Where a variable is defined
#[derive(Debug, Clone)]
enum Owner {
    Module,
    /// `C. x = ...`
    Class(VarName, DefId),
    /// `P. x = ...`
    Patch(VarName, DefId),
}

/// What a module with a cyclic import defines
#[derive(Debug, Default)]
pub(crate) struct ForwardDefs {
    vars: Vec<(Owner, ast::Def)>,
    /// The names of the functions and methods. The type of one is not complete before its
    /// body is checked, and a call would add to it.
    subrs: Set<Str>,
    /// Where everything is defined, with the index of the chunk
    locs: Vec<(usize, Location)>,
    /// The chunk that is being checked
    pub(crate) current: usize,
}

impl ForwardDefs {
    pub(crate) fn new(ast: &AST) -> Self {
        let mut defs = Self::default();
        let is_cyclic = ast.module.iter().any(|chunk| match chunk {
            ast::Expr::Def(def) => {
                matches!(def.body.block.first(), Some(ast::Expr::InlineModule(_)))
            }
            chunk => matches!(chunk, ast::Expr::InlineModule(_)),
        });
        if !is_cyclic {
            return defs;
        }
        for (i, chunk) in ast.module.iter().enumerate() {
            defs.current = i;
            match chunk {
                ast::Expr::Def(def) => defs.push(Owner::Module, def.clone()),
                ast::Expr::ClassDef(class) => {
                    let Some(ident) = class.def.sig.ident() else {
                        continue;
                    };
                    defs.locs.push((i, ident.name.loc()));
                    for methods in class.methods_list.iter() {
                        defs.push_attrs(Owner::Class(ident.name.clone(), methods.id), methods);
                    }
                }
                ast::Expr::PatchDef(patch) => {
                    let Some(ident) = patch.def.sig.ident() else {
                        continue;
                    };
                    defs.locs.push((i, ident.name.loc()));
                    for methods in patch.methods_list.iter() {
                        defs.push_attrs(Owner::Patch(ident.name.clone(), methods.id), methods);
                    }
                }
                _ => {}
            }
        }
        defs
    }

    fn push_attrs(&mut self, owner: Owner, methods: &ast::Methods) {
        for attr in methods.attrs.iter() {
            if let ast::ClassAttr::Def(def) = attr {
                let mut def = def.clone();
                if matches!(owner, Owner::Patch(..)) {
                    methods.publish(&mut def);
                }
                self.push(owner.clone(), def);
            }
        }
    }

    /// What is not defined before the current chunk is evaluated
    fn undefined(&self) -> impl Iterator<Item = Location> + '_ {
        let is_undefined = |(i, _): &&(usize, Location)| *i >= self.current;
        self.locs.iter().filter(is_undefined).map(|(_, loc)| *loc)
    }

    fn push(&mut self, owner: Owner, def: ast::Def) {
        if let Some(ident) = def.sig.ident() {
            self.locs.push((self.current, ident.name.loc()));
        }
        match &def.sig {
            ast::Signature::Subr(sig) => {
                self.subrs.insert(sig.ident.inspect().clone());
            }
            // the value of a constant is known already
            ast::Signature::Var(sig) if !sig.is_const() => self.vars.push((owner, def)),
            ast::Signature::Var(_) => {}
        }
    }

    fn uses_subrs(&self, expr: &ast::Expr) -> bool {
        let is_subr = |ident: &ast::Identifier| self.subrs.contains(ident.inspect());
        let mut found = match expr {
            ast::Expr::Accessor(ast::Accessor::Ident(ident)) => is_subr(ident),
            ast::Expr::Accessor(ast::Accessor::Attr(attr)) => is_subr(&attr.ident),
            ast::Expr::Call(call) => call.attr_name.as_ref().is_some_and(is_subr),
            ast::Expr::InlineModule(_) => true,
            _ => false,
        };
        if !found {
            expr.traverse(&mut |expr| found = found || self.uses_subrs(expr));
        }
        found
    }
}

impl Owner {
    fn scope<'c>(&self, module: &'c mut Context) -> Option<&'c mut Context> {
        let (methods_list, id) = match self {
            Self::Module => return Some(module),
            Self::Class(name, id) => {
                let class = module.rec_get_mut_type(name.inspect())?;
                (&mut class.ctx.methods_list, id)
            }
            Self::Patch(name, id) => (&mut module.patches.get_mut(name)?.methods_list, id),
        };
        let methods = methods_list.iter_mut().find(|methods| methods.id == *id)?;
        Some(&mut methods.ctx)
    }
}

impl<A: ASTBuildable> GenericASTLowerer<A> {
    /// `module` (this one) as the modules in the cycle see it
    pub(crate) fn declare_forward_defs(&self, mut module: Context) -> Context {
        module.declare_patch_methods();
        for loc in self.forward_defs.undefined() {
            let loc = module.absolutize(loc);
            module.undefined_defs.insert(loc);
        }
        for (owner, def) in self.forward_defs.vars.iter() {
            let Some(ident) = def.sig.ident() else {
                continue;
            };
            let registered = owner.scope(&mut module).and_then(|scope| {
                let vi = scope.future_defined_locals.get(ident.inspect())?;
                (vi.def_loc.loc == ident.name.loc()).then(|| vi.clone())
            });
            // or else it is defined already
            let Some(mut vi) = registered else {
                continue;
            };
            if vi.t.has_unbound_var() {
                let Some(t) = self.infer_forward_def(&module, owner, def) else {
                    continue;
                };
                vi.t = t;
            }
            if let Some(scope) = owner.scope(&mut module) {
                scope.future_defined_locals.remove(ident.inspect());
                scope.locals.insert(ident.name.clone(), vi);
            }
        }
        module
    }

    /// Checks the definition in a copy of the module. Errors are reported when its turn comes.
    fn infer_forward_def(&self, module: &Context, owner: &Owner, def: &ast::Def) -> Option<Type> {
        if def
            .body
            .block
            .iter()
            .any(|chunk| self.forward_defs.uses_subrs(chunk))
        {
            return None;
        }
        let mut module = module.clone();
        let scope = match owner {
            Owner::Module => None,
            _ => Some(owner.scope(&mut module)?.clone()),
        };
        let mut lowerer = Self::new_with_ctx(ModuleContext::new(module, dict! {}));
        if let Some(scope) = scope {
            lowerer.module.context.replace(scope);
        }
        let def = lowerer.lower_def(def.clone(), None).ok()?;
        let t = def.sig.ident().vi.t.clone();
        (lowerer.errs.is_empty() && !t.has_unbound_var()).then_some(t)
    }

    /// `a.x` in a function of `b` is fine, as `a` is loaded by the time that is called.
    /// Elsewhere it is evaluated while `b` is imported, before `a` has defined `x`.
    pub(crate) fn check_forward_refs(&mut self, module: &hir::Module) {
        let context = &self.module.context;
        let mut outer = context.get_outer();
        while outer.is_some_and(|ctx| ctx.undefined_defs.is_empty()) {
            outer = outer.and_then(|ctx| ctx.get_outer());
        }
        if outer.is_none() {
            return;
        }
        let mut checker = ForwardRefChecker {
            context,
            errs: LowerErrors::empty(),
        };
        checker.block(module.iter());
        let errs = checker.errs;
        self.errs.extend(errs);
    }

    /// If `attr` is a variable of a module in the cycle whose type is not known
    pub(crate) fn forward_ref_hint(&self, obj: &hir::Expr, attr: &str) -> Option<String> {
        let context = &self.module.context;
        let is_forward = |ctx: &Context| {
            let var = ctx.future_defined_locals.get(attr);
            var.is_some_and(|vi| vi.def_loc.module != context.absolutize(Location::Unknown).module)
        };
        let ctxs = context.get_singular_ctxs_by_hir_expr(obj, context).ok()?;
        ctxs.into_iter()
            .any(|ctx| is_forward(ctx) || ctx.methods_list.iter().any(|m| is_forward(&m.ctx)))
            .then(|| {
                switch_lang!(
                    "japanese" => format!("モジュールが互いにインポートし合っているため、{attr}の型がまだ決まっていません。定義に型を明示してください（`{attr}: T = ...`）"),
                    "simplified_chinese" => format!("模块之间相互导入，{attr}的类型尚未确定。请在定义处标注类型（`{attr}: T = ...`）"),
                    "traditional_chinese" => format!("模組之間相互導入，{attr}的型別尚未確定。請在定義處標註型別（`{attr}: T = ...`）"),
                    "english" => format!("the modules import each other, and the type of {attr} is not known yet: state it in the definition (`{attr}: T = ...`)"),
                )
            })
    }
}

/// Finds what a module evaluates of the others in the cycle while it is imported
struct ForwardRefChecker<'c> {
    context: &'c Context,
    errs: LowerErrors,
}

impl ForwardRefChecker<'_> {
    fn is_undefined(&self, ident: &hir::Identifier) -> bool {
        let def_loc = &ident.vi.def_loc;
        def_loc
            .module
            .as_ref()
            .and_then(|path| self.context.get_module_from_stack(path))
            .is_some_and(|module| module.undefined_defs.contains(def_loc))
    }

    /// Returns whether it is reported: there is no need to for `a.C` of `a.C.x` then
    fn ident(&mut self, ident: &hir::Identifier) -> bool {
        let is_undefined = self.is_undefined(ident);
        if is_undefined {
            self.errs.push(LowerError::access_in_import_cycle_error(
                self.context.cfg.input.clone(),
                line!() as usize,
                ident.loc(),
                self.context.caused_by(),
                ident.inspect(),
            ));
        }
        is_undefined
    }

    fn block<'e>(&mut self, chunks: impl IntoIterator<Item = &'e hir::Expr>) {
        for chunk in chunks {
            self.expr(chunk);
        }
    }

    /// The body is evaluated later
    fn params(&mut self, params: &hir::Params) {
        for param in params.defaults.iter() {
            self.expr(&param.default_val);
        }
    }

    fn def(&mut self, def: &hir::Def) {
        // the members of a trait are types, which are not evaluated
        if def.def_kind().is_trait() {
            return;
        }
        match &def.sig {
            hir::Signature::Subr(sig) => {
                self.block(sig.decorators.iter());
                self.params(&sig.params);
            }
            _ => self.block(def.body.block.iter()),
        }
    }

    fn args(&mut self, args: &hir::Args) {
        for arg in args.pos_args.iter().chain(args.var_args.as_deref()) {
            self.expr(&arg.expr);
        }
        for arg in args.kw_args.iter() {
            self.expr(&arg.expr);
        }
        if let Some(arg) = args.kw_var.as_deref() {
            self.expr(&arg.expr);
        }
    }

    fn call(&mut self, call: &hir::Call) {
        if !call.attr_name.as_ref().is_some_and(|attr| self.ident(attr)) {
            self.expr(&call.obj);
        }
        let is_control = call.attr_name.is_none()
            && call
                .obj
                .local_name()
                .is_some_and(|name| ControlKind::try_from(name).is_ok());
        if is_control {
            // the blocks of `if`, `for!`, ... are evaluated where they are
            let args = call.args.pos_args.iter().map(|arg| &arg.expr);
            for arg in args.chain(call.args.kw_args.iter().map(|arg| &arg.expr)) {
                if let hir::Expr::Lambda(block) = arg {
                    self.block(block.body.iter());
                }
            }
        }
        self.args(&call.args);
    }

    fn expr(&mut self, expr: &hir::Expr) {
        match expr {
            hir::Expr::Literal(_) | hir::Expr::Import(_) => {}
            hir::Expr::Accessor(hir::Accessor::Ident(ident)) => {
                self.ident(ident);
            }
            hir::Expr::Accessor(hir::Accessor::Attr(attr)) => {
                if !self.ident(&attr.ident) {
                    self.expr(&attr.obj);
                }
            }
            hir::Expr::List(hir::List::Normal(list)) => self.args(&list.elems),
            hir::Expr::List(hir::List::WithLength(list)) => {
                self.expr(&list.elem);
                if let Some(len) = list.len.as_deref() {
                    self.expr(len);
                }
            }
            hir::Expr::List(hir::List::Comprehension(list)) => {
                self.expr(&list.elem);
                self.expr(&list.guard);
            }
            hir::Expr::Tuple(hir::Tuple::Normal(tuple)) => self.args(&tuple.elems),
            hir::Expr::Set(hir::Set::Normal(set)) => self.args(&set.elems),
            hir::Expr::Set(hir::Set::WithLength(set)) => {
                self.expr(&set.elem);
                self.expr(&set.len);
            }
            hir::Expr::Dict(hir::Dict::Normal(dict)) => {
                for kv in dict.kvs.iter() {
                    self.expr(&kv.key);
                    self.expr(&kv.value);
                }
            }
            hir::Expr::Dict(hir::Dict::Comprehension(dict)) => {
                self.expr(&dict.key);
                self.expr(&dict.value);
                self.expr(&dict.guard);
            }
            hir::Expr::Record(record) => {
                for attr in record.attrs.iter() {
                    self.def(attr);
                }
            }
            hir::Expr::BinOp(bin) => {
                self.expr(&bin.lhs);
                self.expr(&bin.rhs);
            }
            hir::Expr::UnaryOp(unary) => self.expr(&unary.expr),
            hir::Expr::Call(call) => self.call(call),
            hir::Expr::Lambda(lambda) => self.params(&lambda.params),
            hir::Expr::Def(def) => self.def(def),
            hir::Expr::ClassDef(class) => {
                // `Inherit a.C`, but not the types of `Class {x = a.C}`
                if matches!(class.obj.as_ref(), GenTypeObj::Subclass(_)) {
                    self.block(class.require_or_sup.as_deref());
                }
                for methods in class.methods_list.iter() {
                    self.block(methods.defs.iter());
                }
            }
            hir::Expr::PatchDef(patch) => {
                // a glue patch is registered for its base
                if patch.glue.is_some() && patch.base.is_acc() {
                    self.expr(&patch.base);
                }
                self.block(patch.methods.iter());
            }
            hir::Expr::ReDef(redef) => self.block(redef.block.iter()),
            hir::Expr::TypeAsc(tasc) => self.expr(&tasc.expr),
            hir::Expr::Code(block) | hir::Expr::Compound(block) => self.block(block.iter()),
            hir::Expr::Dummy(dummy) => self.block(dummy.iter()),
        }
    }
}
