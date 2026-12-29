//! The variables of a module that is part of an import cycle.
//!
//! If `a` imports `b` and `b` imports `a`, `b` is checked (`lower_inline_module`) before what
//! `a` defines below the import. The types of functions and classes are known by then, from
//! `Context::register_defs`; that of a variable is the type of its value, which has yet to be
//! checked. It is determined ahead of time here, as far as it does not depend on more than
//! can be known.
use std::sync::Arc;

use erg_common::dict;
use erg_common::dict::Dict;
use erg_common::error::Location;
use erg_common::set::Set;
use erg_common::traits::{Locational, Stream, Traversable};
use erg_common::{Str, switch_lang};

use erg_parser::ast::{self, AST, DefId, VarName};
use erg_parser::build_ast::ASTBuildable;
use erg_parser::token::Token;

use crate::context::{Context, ControlKind, ModuleContext};
use crate::error::{LowerError, LowerErrors, binop_to_dname, unaryop_to_dname};
use crate::hir;
use crate::lower::GenericASTLowerer;
use crate::module::cache::{Function, FunctionArgs, FunctionBody, FunctionParam, Use};
use crate::ty::value::GenTypeObj;
use crate::ty::{HasType, Type};
use crate::varinfo::AbsLocation;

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
    is_cyclic: bool,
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
        let is_cyclic = ast.module.iter().any(|chunk| match chunk {
            ast::Expr::Def(def) => {
                matches!(def.body.block.first(), Some(ast::Expr::InlineModule(_)))
            }
            chunk => matches!(chunk, ast::Expr::InlineModule(_)),
        });
        let mut defs = Self {
            is_cyclic,
            ..Self::default()
        };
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

    fn is_in_cycle(&self) -> bool {
        let mut outer = self.module.context.get_outer();
        while let Some(ctx) = outer {
            if !ctx.undefined_defs.is_empty() {
                return true;
            }
            outer = ctx.get_outer();
        }
        self.forward_defs.is_cyclic
    }

    /// `a.x` in a function of `b` is fine, if that is called when `a` is loaded.
    /// Elsewhere it is evaluated while `b` is imported, before `a` has defined `x`, and so it
    /// is in a function that is called there.
    pub(crate) fn check_forward_refs(&mut self, chunk: &hir::Expr) {
        if !self.is_in_cycle() {
            return;
        }
        let mut evaluated = Evaluated::new(&self.module.context);
        evaluated.expr(chunk);
        self.record_functions(std::mem::take(&mut evaluated.defs));
        let context = &self.module.context;
        let own_undefined = self
            .forward_defs
            .undefined()
            .map(|loc| context.absolutize(loc))
            .collect::<Set<_>>();
        let mut errs = LowerErrors::empty();
        let mut is_reported = false;
        for (used, loc, is_receiver) in evaluated.uses {
            // no need to report `a.C` of `a.C.x` too
            if is_receiver && is_reported {
                continue;
            }
            let err = if self.is_undefined(&used.def_loc) {
                Some(LowerError::access_in_import_cycle_error(
                    context.cfg.input.clone(),
                    line!() as usize,
                    loc,
                    context.caused_by(),
                    &used.name,
                ))
            } else if let Some(args) = &used.call {
                self.find_undefined_use(&used, args, &own_undefined)
                    .map(|(name, is_own)| {
                        LowerError::call_in_import_cycle_error(
                            context.cfg.input.clone(),
                            line!() as usize,
                            loc,
                            context.caused_by(),
                            &used.name,
                            &name,
                            is_own,
                        )
                    })
            } else {
                None
            };
            is_reported = err.is_some();
            errs.extend(err);
        }
        self.errs.extend(errs);
    }

    /// Whether it is defined by another module in the cycle, below the import
    fn is_undefined(&self, def_loc: &AbsLocation) -> bool {
        def_loc
            .module
            .as_ref()
            .and_then(|path| self.module.context.get_module_from_stack(path))
            .is_some_and(|module| module.undefined_defs.contains(def_loc))
    }

    /// Notes what the functions use, and those defined in them
    fn record_functions<'d>(&'d self, mut defs: Vec<&'d hir::Def>) {
        let Some(shared) = self.module.context.shared.as_ref() else {
            return;
        };
        while let Some(def) = defs.pop() {
            let mut evaluated = Evaluated::new(&self.module.context);
            let function = match &def.sig {
                hir::Signature::Subr(sig) => {
                    Some(evaluated.function_body(&sig.params, &def.body.block))
                }
                // a lambda, or another name of a function
                _ => def.body.block.last().and_then(|e| evaluated.function(e)),
            };
            defs.append(&mut evaluated.defs);
            if let Some(function) = function {
                let def_loc = def.sig.ident().vi.def_loc.clone();
                shared.function_uses.insert(def_loc, function);
            }
        }
    }

    fn get_function(&self, def_loc: &AbsLocation) -> Option<Function> {
        let shared = self.module.context.shared.as_ref()?;
        if let Some(function) = shared.function_uses.get(def_loc) {
            return Some(function);
        }
        // it may be of a module that is not in the cycle, and call its argument
        let path = def_loc.module.as_ref()?;
        let hir = {
            let entry = shared.mod_cache.get(path)?;
            let hir = entry.hir.as_ref()?;
            if !shared.function_uses.insert_module(path.clone()) {
                return None;
            }
            hir.clone()
        };
        let mut evaluated = Evaluated::new(&self.module.context);
        evaluated.block(hir.module.iter());
        self.record_functions(evaluated.defs);
        shared.function_uses.get(def_loc)
    }

    /// Something that is not defined yet and that the call would use, and whether this module
    /// defines it (which matters if another one uses it).
    fn find_undefined_use(
        &self,
        called: &Use,
        args: &Arc<FunctionArgs>,
        own_undefined: &Set<AbsLocation>,
    ) -> Option<(Str, bool)> {
        let this = self.module.context.absolutize(Location::Unknown).module;
        // what the parameters are
        let mut params: Dict<AbsLocation, Vec<Function>> = Dict::new();
        let mut is_changed = true;
        while is_changed {
            is_changed = false;
            let mut visited = Set::default();
            let function = Function::Named(called.def_loc.clone(), called.name.clone());
            let mut calls = vec![(function, args.clone(), false)];
            while let Some((function, args, is_left)) = calls.pop() {
                let key = match &function {
                    Function::Named(def_loc, _) => (Some(def_loc.clone()), 0),
                    Function::Body(body) => (None, Arc::as_ptr(body) as usize),
                };
                if !visited.insert((key, Arc::as_ptr(&args) as usize, is_left)) {
                    continue;
                }
                let body = match function {
                    Function::Named(def_loc, name) => {
                        if self.is_undefined(&def_loc) {
                            return Some((name, false));
                        } else if is_left && own_undefined.contains(&def_loc) {
                            return Some((name, true));
                        }
                        let is_left = is_left || def_loc.module != this;
                        let functions = params
                            .get(&def_loc)
                            .cloned()
                            .unwrap_or_else(|| self.get_function(&def_loc).into_iter().collect());
                        calls.extend(functions.into_iter().map(|f| (f, args.clone(), is_left)));
                        continue;
                    }
                    Function::Body(body) => body,
                };
                for (i, param) in body.params.iter().enumerate() {
                    let kw = args
                        .kw
                        .iter()
                        .find(|(kw, _)| Some(kw) == param.name.as_ref());
                    let arg = args.pos.get(i).or(kw.map(|(_, arg)| arg));
                    let Some(arg) = arg.unwrap_or(&param.default) else {
                        continue;
                    };
                    let known = params.entry(param.def_loc.clone()).or_default();
                    if !known.iter().any(|function| function.is(arg)) {
                        known.push(arg.clone());
                        is_changed = true;
                    }
                }
                for used in body.uses.iter() {
                    if self.is_undefined(&used.def_loc) {
                        return Some((used.name.clone(), false));
                    } else if is_left && own_undefined.contains(&used.def_loc) {
                        return Some((used.name.clone(), true));
                    } else if let Some(args) = &used.call {
                        let function = Function::Named(used.def_loc.clone(), used.name.clone());
                        calls.push((function, args.clone(), is_left));
                    }
                }
            }
        }
        None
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

/// `x` of `a.x`
fn last_ident(acc: &hir::Accessor) -> &hir::Identifier {
    match acc {
        hir::Accessor::Ident(ident) => ident,
        hir::Accessor::Attr(attr) => &attr.ident,
    }
}

/// Collects what is evaluated along with an expression: not the bodies of functions, which
/// are when they are called
struct Evaluated<'e> {
    context: &'e Context,
    /// With where it is, and whether it is the receiver of the one before (`a` of `a.x`)
    uses: Vec<(Use, Location, bool)>,
    /// The definitions that are evaluated
    defs: Vec<&'e hir::Def>,
    /// Of the function that is evaluated next
    call: Option<Arc<FunctionArgs>>,
    is_receiver: bool,
    /// Whether the iterator that is evaluated next is iterated over
    is_consumed: bool,
}

/// Builtin functions that call their arguments
const CALLERS: [&str; 4] = ["reduce", "max", "min", "sorted"];
/// Those that do when the iterator they return is iterated over
const LAZY_CALLERS: [&str; 2] = ["map", "filter"];
/// Those that return an iterator over their argument
const ADAPTERS: [&str; 5] = ["iter", "enumerate", "zip", "chain", "reversed"];
/// Those that iterate over their argument
const CONSUMERS: [&str; 15] = [
    "list", "set", "dict", "tuple", "sum", "all", "any", "max", "min", "sorted", "reduce",
    "to_list", "nth", "for", "for!",
];

impl<'e> Evaluated<'e> {
    fn new(context: &'e Context) -> Self {
        Self {
            context,
            uses: vec![],
            defs: vec![],
            call: None,
            is_receiver: false,
            is_consumed: false,
        }
    }

    fn ident(&mut self, ident: &hir::Identifier) {
        let used = Use {
            def_loc: ident.vi.def_loc.clone(),
            name: ident.inspect().clone(),
            call: self.call.take(),
        };
        let is_receiver = std::mem::take(&mut self.is_receiver);
        self.uses.push((used, ident.loc(), is_receiver));
    }

    fn receiver(&mut self, obj: &'e hir::Expr) {
        self.is_receiver = true;
        self.expr(obj);
        self.is_receiver = false;
    }

    fn accessor(&mut self, acc: &'e hir::Accessor) {
        match acc {
            hir::Accessor::Ident(ident) => self.ident(ident),
            hir::Accessor::Attr(attr) => {
                self.ident(&attr.ident);
                self.receiver(&attr.obj);
            }
        }
    }

    fn function_body(&mut self, params: &'e hir::Params, block: &'e hir::Block) -> Function {
        let mut body = Self::new(self.context);
        body.block(block.iter());
        self.defs.append(&mut body.defs);
        let mut function_params = vec![];
        for param in params.non_defaults.iter() {
            function_params.push(FunctionParam {
                name: param.raw.inspect().cloned(),
                def_loc: param.vi.def_loc.clone(),
                default: None,
            });
        }
        for param in params.defaults.iter() {
            function_params.push(FunctionParam {
                name: param.sig.raw.inspect().cloned(),
                def_loc: param.sig.vi.def_loc.clone(),
                default: self.function(&param.default_val),
            });
        }
        Function::Body(Arc::new(FunctionBody {
            params: function_params,
            uses: body.uses.into_iter().map(|(used, ..)| used).collect(),
        }))
    }

    /// The expression as a function, if it may be one
    fn function(&mut self, expr: &'e hir::Expr) -> Option<Function> {
        match expr {
            hir::Expr::Lambda(lambda) => Some(self.function_body(&lambda.params, &lambda.body)),
            hir::Expr::Accessor(acc) => {
                let ident = last_ident(acc);
                let def_loc = ident.vi.def_loc.clone();
                Some(Function::Named(def_loc, ident.inspect().clone()))
            }
            hir::Expr::TypeAsc(tasc) => self.function(&tasc.expr),
            _ => None,
        }
    }

    fn function_args(&mut self, call: &'e hir::Call) -> Arc<FunctionArgs> {
        let mut args = FunctionArgs::default();
        // but not of `C.method(c, x)`
        let obj_t = call.obj.ref_t();
        if call.is_method_call() && !obj_t.is_type() && !obj_t.is_patch() {
            args.pos.push(None);
        }
        for arg in call.args.pos_args.iter() {
            args.pos.push(self.function(&arg.expr));
        }
        for arg in call.args.kw_args.iter() {
            let function = self.function(&arg.expr);
            args.kw.push((arg.keyword.content.clone(), function));
        }
        Arc::new(args)
    }

    /// It is called with something that is not known
    fn called(&mut self, function: &'e hir::Expr) {
        match function {
            hir::Expr::Lambda(lambda) => self.block(lambda.body.iter()),
            hir::Expr::Accessor(acc) => {
                self.call = Some(Arc::default());
                self.accessor(acc);
            }
            hir::Expr::TypeAsc(tasc) => self.called(&tasc.expr),
            _ => {}
        }
    }

    /// The method of the class of the operand is called
    fn operator(
        &mut self,
        op: &Token,
        method: Option<&str>,
        t: &Type,
        overload: Option<&Str>,
        rhs: Option<Function>,
    ) {
        let Some(method) = method else {
            return;
        };
        let classes = self.context.get_nominal_super_type_ctxs(t);
        let def_loc = classes.into_iter().flatten().find_map(|class| {
            class.methods_list.iter().find_map(|methods| {
                let vi = methods.locals.get(method)?;
                let is_called = overload.is_none() || vi.py_name.as_ref() == overload;
                is_called.then(|| vi.def_loc.clone())
            })
        });
        if let Some(def_loc) = def_loc {
            let used = Use {
                def_loc,
                name: op.content.clone(),
                call: Some(Arc::new(FunctionArgs {
                    pos: vec![None, rhs],
                    kw: vec![],
                })),
            };
            self.uses.push((used, op.loc(), false));
        }
    }

    fn block(&mut self, chunks: impl IntoIterator<Item = &'e hir::Expr>) {
        for chunk in chunks {
            self.expr(chunk);
        }
    }

    /// The body is evaluated later
    fn params(&mut self, params: &'e hir::Params) {
        for param in params.defaults.iter() {
            self.expr(&param.default_val);
        }
    }

    fn def(&mut self, def: &'e hir::Def) {
        // the members of a trait are types, which are not evaluated
        if def.def_kind().is_trait() {
            return;
        }
        self.defs.push(def);
        match &def.sig {
            hir::Signature::Subr(sig) => {
                self.block(sig.decorators.iter());
                self.params(&sig.params);
            }
            _ => self.block(def.body.block.iter()),
        }
    }

    fn args(&mut self, args: &'e hir::Args) {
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

    fn call(&mut self, call: &'e hir::Call) {
        let is_consumed = std::mem::take(&mut self.is_consumed);
        let callee = match (&call.attr_name, call.obj.as_ref()) {
            (Some(attr), _) => Some(attr),
            (None, hir::Expr::Accessor(acc)) => Some(last_ident(acc)),
            (None, _) => None,
        };
        let builtin = callee
            .filter(|ident| ident.vi.kind.is_builtin())
            .map_or("", |ident| &ident.inspect()[..]);
        let is_lazy = LAZY_CALLERS.contains(&builtin);
        let consumes = CONSUMERS.contains(&builtin)
            || (is_consumed && (is_lazy || ADAPTERS.contains(&builtin)));
        let consumes = |expr: &hir::Expr| consumes && matches!(expr, hir::Expr::Call(_));
        let function_args = self.function_args(call);
        match (&call.attr_name, call.obj.as_ref()) {
            (Some(attr), obj) => {
                self.call = Some(function_args);
                self.ident(attr);
                self.is_consumed = consumes(obj);
                self.receiver(obj);
            }
            (None, hir::Expr::Accessor(acc)) => {
                self.call = Some(function_args);
                self.accessor(acc);
            }
            (None, hir::Expr::Lambda(lambda)) => self.block(lambda.body.iter()),
            (None, obj) => self.expr(obj),
        }
        let is_control = call.attr_name.is_none()
            && call
                .obj
                .local_name()
                .is_some_and(|name| ControlKind::try_from(name).is_ok());
        // the blocks of `if`, `for!`, ... are evaluated where they are
        let calls_args = is_control || CALLERS.contains(&builtin) || (is_consumed && is_lazy);
        let args = call.args.pos_args.iter().map(|arg| &arg.expr);
        for arg in args.chain(call.args.kw_args.iter().map(|arg| &arg.expr)) {
            if calls_args {
                self.called(arg);
            }
            if !(calls_args && matches!(arg, hir::Expr::Accessor(_))) {
                self.is_consumed = consumes(arg);
                self.expr(arg);
            }
        }
        for arg in [&call.args.var_args, &call.args.kw_var]
            .into_iter()
            .flatten()
        {
            self.expr(&arg.expr);
        }
    }

    fn expr(&mut self, expr: &'e hir::Expr) {
        match expr {
            hir::Expr::Literal(_) | hir::Expr::Import(_) => {}
            hir::Expr::Accessor(acc) => self.accessor(acc),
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
                let method = binop_to_dname(bin.op.inspect());
                let rhs = self.function(&bin.rhs);
                self.operator(&bin.op, method, bin.lhs.ref_t(), bin.overload.as_ref(), rhs);
                self.expr(&bin.lhs);
                self.expr(&bin.rhs);
            }
            hir::Expr::UnaryOp(unary) => {
                let method = unaryop_to_dname(unary.op.inspect());
                self.operator(&unary.op, method, unary.expr.ref_t(), None, None);
                self.expr(&unary.expr);
            }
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
