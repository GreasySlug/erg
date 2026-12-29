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

use crate::context::{Context, ModuleContext};
use crate::error::LowerError;
use crate::hir;
use crate::lower::GenericASTLowerer;
use crate::ty::Type;
use crate::varinfo::VarInfo;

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
        for chunk in ast.module.iter() {
            match chunk {
                ast::Expr::Def(def) => defs.push(Owner::Module, def.clone()),
                ast::Expr::ClassDef(class) => {
                    let Some(ident) = class.def.sig.ident() else {
                        continue;
                    };
                    for methods in class.methods_list.iter() {
                        defs.push_attrs(Owner::Class(ident.name.clone(), methods.id), methods);
                    }
                }
                ast::Expr::PatchDef(patch) => {
                    let Some(ident) = patch.def.sig.ident() else {
                        continue;
                    };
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

    fn push(&mut self, owner: Owner, def: ast::Def) {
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
            module.undefined_vars.insert(vi.def_loc.clone());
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
    /// Elsewhere it is evaluated while `b` is imported, before `x` is defined.
    pub(crate) fn check_forward_ref(
        &self,
        ident: &ast::Identifier,
        vi: &VarInfo,
    ) -> Option<LowerError> {
        let module = vi.def_loc.module.as_ref()?;
        let context = &self.module.context;
        let module = context.get_module_from_stack(module)?;
        if !module.undefined_vars.contains(&vi.def_loc) {
            return None;
        }
        let mut scope = context;
        while !scope.kind.is_module() {
            // the blocks of `if`, `for!`, ... are evaluated where they are
            if scope.kind.is_subr() && scope.kind.control_kind().is_none() {
                return None;
            }
            scope = scope.get_outer()?;
        }
        Some(LowerError::access_in_import_cycle_error(
            self.cfg.input.clone(),
            line!() as usize,
            ident.loc(),
            context.caused_by(),
            ident.inspect(),
        ))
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
