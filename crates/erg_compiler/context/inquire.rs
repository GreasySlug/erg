// (type) getters & validators
use std::option::Option; // conflicting to Type::Option
use std::path::{Path, PathBuf};
use std::sync::Arc;

use erg_common::Str;
use erg_common::consts::{DEBUG_MODE, ERG_MODE, PYTHON_MODE};
use erg_common::error::{ErrorCore, Location, SubMessage, did_you_mean};
use erg_common::io::Input;
use erg_common::pathutil::NormalizedPathBuf;
use erg_common::set::Set;
use erg_common::traits::{Locational, NoTypeDisplay, Stream};
use erg_common::triple::Triple;
use erg_common::{
    dict, fmt_option, fmt_slice, get_hash, log, option_enum_unwrap, set, switch_lang,
};
use erg_common::{fmt_vec, levenshtein};

use erg_parser::ast::{self, Identifier, VarName};
use erg_parser::token::Token;

use crate::context::generalize::is_bounded_by_proj;
use crate::ty::constructors::{
    anon, bin_op, closed_range, fn_met, fn1_met, free_var, func, func0, kw, mono, no_var_fn_met,
    or, poly, pr1_met, proc, proc0, proj, ref_, refinement, subr_t,
};
use crate::ty::free::{Constraint, FreeTyParam, FreeTyVar};
use crate::ty::typaram::TyParam;
use crate::ty::value::{GenTypeObj, TypeObj, ValueObj};
use crate::ty::{
    Field, GuardType, HasType, ParamTy, Predicate, RefinementType, SubrKind, SubrType, Type,
    Visibility, VisibilityModifier,
};
use Type::*;
use erg_parser::token::TokenKind;

use crate::context::instantiate_spec::ConstTemplate;
use crate::context::{Context, ControlKind, RegistrationMode, TraitImpl, TyVarCache, Variance};
use crate::error::{
    FailableOption, SingleTyCheckResult, TyCheckError, TyCheckErrors, TyCheckResult,
    binop_to_dname, describe_found_type, ordinal_num, readable_name, signature, unaryop_to_dname,
};
use crate::varinfo::{AbsLocation, Mutability, PLAIN_METHOD, VarInfo, VarKind};
use crate::{AccessKind, unreachable_error};
use crate::{feature_error, hir};
use RegistrationMode::*;

use super::eval::{Substituter, UndoableLinkedList};
use super::instantiate_spec::ParamKind;
use super::{ContextKind, MethodContext, MethodPair, TypeContext};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SubstituteResult {
    Ok,
    __Call__(Type),
    Coerced(Type),
}

/// How a callee is named in an error: `f`, `C.new`, `xs.push!`. Not `{callee}`, which is
/// the HIR with the type of every node in it.
///
/// `callee` already ends in `attr_name` when the call is not a method call (`C.new`: the
/// receiver is the class, `new` takes no `self`), and is the receiver alone when it is.
pub(crate) fn callee_name(callee: &hir::Expr, attr_name: &Option<Identifier>) -> String {
    let base = callee
        .show_acc()
        .unwrap_or_else(|| callee.to_string_notype());
    match attr_name {
        Some(attr) if !matches!(callee, hir::Expr::Accessor(hir::Accessor::Attr(a)) if a.ident.inspect() == attr.inspect()) =>
        {
            format!("{base}.{}", readable_name(attr.inspect()))
        }
        _ => base,
    }
}

/// How a parameter is named in an error: `f::x`, or the callee alone if the parameter
/// has no name.
fn param_name(callee: String, param: Option<&str>) -> String {
    match param {
        Some(param) => format!("{callee}::{}", readable_name(param)),
        None => callee,
    }
}

impl Context {
    /// Returns `true` if the module is being inspected, or has been inspected
    pub(crate) fn mod_registered(&self, path: &NormalizedPathBuf) -> bool {
        (self.shared.is_some() && self.promises().is_registered(path)) || self.mod_cached(path)
    }

    /// Returns `true` if the module has been inspected
    pub(crate) fn mod_cached(&self, path: &Path) -> bool {
        self.mod_cache().get(path).is_some() || self.py_mod_cache().get(path).is_some()
    }

    /// The path the module that an `import` was resolved to goes by
    pub(crate) fn path_of_module(&self, resolved: PathBuf) -> PathBuf {
        match &self.shared {
            Some(shared) => shared.names.path_of(resolved),
            None => resolved,
        }
    }

    /// Get the context of the module. If it was in analysis, wait until analysis is complete and join the thread.
    /// If you only want to know if the module is registered, use `mod_registered`.
    pub(crate) fn get_mod_with_path(&self, path: &Path) -> Option<&Context> {
        if self.module_path() == path {
            return self.get_module();
        }
        let path = NormalizedPathBuf::from(path);
        if let Some(ctx) = self.get_module_from_stack(&path) {
            return Some(ctx);
        }
        if self.shared.is_some() && self.promises().is_registered(&path) && !self.mod_cached(&path)
        {
            self.promises().join(&path, &self.cfg);
        }
        self.opt_mod_cache()?
            .raw_ref_ctx(&path)
            .or_else(|| self.opt_py_mod_cache()?.raw_ref_ctx(&path))
            .map(|mod_ctx| &mod_ctx.context)
    }

    /// if `name` is the name of the type, get the `__call__` method
    pub(crate) fn get_current_scope_callable(&self, name: &VarName) -> Option<&VarInfo> {
        #[cfg(feature = "py_compat")]
        let search_name = self
            .erg_to_py_names
            .get(name.inspect())
            .unwrap_or(name.inspect());
        #[cfg(not(feature = "py_compat"))]
        let search_name = name.inspect();
        if let Some(ctx) = self.get_type_ctx(search_name) {
            let __call__ = VarName::from_static("__call__");
            if let Some(vi) = ctx.get_current_scope_non_param(&__call__) {
                return Some(vi);
            }
            for methods in ctx.methods_list.iter() {
                if let Some(vi) = methods.get_current_scope_non_param(&__call__) {
                    return Some(vi);
                }
            }
        }
        self.get_current_scope_non_param(name)
    }

    pub(crate) fn get_current_scope_non_param(&self, name: &VarName) -> Option<&VarInfo> {
        #[cfg(feature = "py_compat")]
        let search_name = self
            .erg_to_py_names
            .get(name.inspect())
            .unwrap_or(name.inspect());
        #[cfg(not(feature = "py_compat"))]
        let search_name = name.inspect();
        self.locals
            .get(search_name)
            .or_else(|| self.decls.get(search_name))
            .or_else(|| {
                for methods in self.methods_list.iter() {
                    if let Some(vi) = methods.get_current_scope_non_param(name) {
                        return Some(vi);
                    }
                }
                None
            })
            .or_else(|| {
                self.tv_cache
                    .as_ref()
                    .and_then(|tv_cache| tv_cache.var_infos.get(search_name))
            })
    }

    pub(crate) fn get_current_scope_var(&self, name: &VarName) -> Option<&VarInfo> {
        #[cfg(feature = "py_compat")]
        let search_name = self
            .erg_to_py_names
            .get(name.inspect())
            .unwrap_or(name.inspect());
        #[cfg(not(feature = "py_compat"))]
        let search_name = name.inspect();
        self.locals
            .get(search_name)
            .or_else(|| self.decls.get(search_name))
            .or_else(|| {
                self.params
                    .iter()
                    .find(|(opt_name, _)| {
                        opt_name
                            .as_ref()
                            .map(|n| n.inspect() == search_name)
                            .unwrap_or(false)
                    })
                    .map(|(_, vi)| vi)
            })
            .or_else(|| {
                for methods in self.methods_list.iter() {
                    if let Some(vi) = methods.get_current_scope_var(name) {
                        return Some(vi);
                    }
                }
                None
            })
            .or_else(|| {
                self.tv_cache
                    .as_ref()
                    .and_then(|tv_cache| tv_cache.var_infos.get(search_name))
            })
    }

    pub(crate) fn get_current_scope_attr(&self, name: &VarName) -> Option<&VarInfo> {
        #[cfg(feature = "py_compat")]
        let search_name = self
            .erg_to_py_names
            .get(name.inspect())
            .unwrap_or(name.inspect());
        #[cfg(not(feature = "py_compat"))]
        let search_name = name.inspect();
        self.locals
            .get(search_name)
            .or_else(|| self.decls.get(search_name))
            .or_else(|| {
                for methods in self.methods_list.iter() {
                    if let Some(vi) = methods.get_current_scope_attr(name) {
                        return Some(vi);
                    }
                }
                None
            })
    }

    pub(crate) fn get_method_context_of(&self, trait_: &Type) -> Option<&MethodContext> {
        #[allow(clippy::manual_find)]
        for methods in self.methods_list.iter() {
            if methods.impl_of().is_some_and(|t| &t == trait_) {
                return Some(methods);
            }
        }
        None
    }

    pub(crate) fn get_mut_current_scope_var(&mut self, name: &VarName) -> Option<&mut VarInfo> {
        #[cfg(feature = "py_compat")]
        let search_name = self
            .erg_to_py_names
            .get(name.inspect())
            .unwrap_or(name.inspect());
        #[cfg(not(feature = "py_compat"))]
        let search_name = name.inspect();
        self.locals
            .get_mut(search_name)
            .or_else(|| self.decls.get_mut(search_name))
            .or_else(|| {
                self.params
                    .iter_mut()
                    .find(|(opt_name, _)| {
                        opt_name
                            .as_ref()
                            .map(|n| n.inspect() == search_name)
                            .unwrap_or(false)
                    })
                    .map(|(_, vi)| vi)
            })
            .or_else(|| {
                for methods in self.methods_list.iter_mut() {
                    if let Some(vi) = methods.get_mut_current_scope_var(name) {
                        return Some(vi);
                    }
                }
                None
            })
    }

    pub(crate) fn get_var_kv(&self, name: &str) -> Option<(&VarName, &VarInfo)> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        self.locals
            .get_key_value(name)
            .or_else(|| self.get_param_kv(name))
            .or_else(|| self.decls.get_key_value(name))
            .or_else(|| self.future_defined_locals.get_key_value(name))
            .or_else(|| self.get_outer_scope().and_then(|ctx| ctx.get_var_kv(name)))
    }

    fn get_param_kv(&self, name: &str) -> Option<(&VarName, &VarInfo)> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        self.params
            .iter()
            .find(|(opt_name, _)| {
                opt_name
                    .as_ref()
                    .map(|n| &n.inspect()[..] == name)
                    .unwrap_or(false)
            })
            .map(|(opt_name, vi)| (opt_name.as_ref().unwrap(), vi))
    }

    pub fn get_method_kv(&self, name: &str) -> Option<(&VarName, &VarInfo)> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        self.get_var_kv(name)
            .or_else(|| {
                for methods in self.methods_list.iter() {
                    if let Some(vi) = methods.get_method_kv(name) {
                        return Some(vi);
                    }
                }
                None
            })
            .or_else(|| {
                self.get_outer_scope()
                    .and_then(|ctx| ctx.get_method_kv(name))
            })
    }

    /// ```erg
    /// get_singular_ctxs_by_hir_expr(1) == Err
    /// get_singular_ctxs_by_hir_expr(Int) == [<type Int>, <type Type>, ...]
    /// get_singular_ctxs_by_hir_expr(math) == [<module math>]
    /// ```
    pub fn get_singular_ctxs_by_hir_expr(
        &self,
        obj: &hir::Expr,
        namespace: &Context,
    ) -> SingleTyCheckResult<Vec<&Context>> {
        if let Some(patch) = obj.ref_t().aliased_patch().and_then(|t| self.get_patch(t)) {
            return Ok(vec![patch]);
        }
        match obj {
            hir::Expr::Accessor(hir::Accessor::Ident(ident)) => {
                // e.g. ident.t: {Int}
                if let Ok(refine) = <&RefinementType>::try_from(ident.ref_t())
                    && let Predicate::Equal { rhs, .. } = refine.pred.as_ref()
                    && let Ok(t) = <&Type>::try_from(rhs)
                    && let Some(ctxs) = self.get_nominal_super_type_ctxs(t)
                {
                    return Ok(ctxs.into_iter().map(|ctx| &ctx.ctx).collect());
                }
                self.get_singular_ctxs_by_ident(&ident.raw, namespace)
            }
            hir::Expr::Accessor(hir::Accessor::Attr(attr)) => {
                // REVIEW: 両方singularとは限らない?
                let mut ctxs = vec![];
                for ctx in self.get_singular_ctxs_by_hir_expr(&attr.obj, namespace)? {
                    ctxs.extend(ctx.get_singular_ctxs_by_ident(&attr.ident.raw, namespace)?);
                }
                Ok(ctxs)
            }
            hir::Expr::TypeAsc(tasc) => self.get_singular_ctxs_by_hir_expr(&tasc.expr, namespace),
            // TODO: change error
            _ => Err(TyCheckError::no_var_error(
                self.cfg.input.clone(),
                line!() as usize,
                obj.loc(),
                self.caused_by(),
                &obj.to_string(),
                None,
            )),
        }
    }

    pub(crate) fn get_singular_ctxs_by_ident(
        &self,
        ident: &ast::Identifier,
        namespace: &Context,
    ) -> SingleTyCheckResult<Vec<&Context>> {
        self.get_mod(ident.inspect())
            .map(|ctx| vec![ctx])
            .or_else(|| {
                let ctx = self.get_type_ctx(ident.inspect())?;
                self.get_nominal_super_type_ctxs(&ctx.typ)
                    .map(|ctxs| ctxs.into_iter().map(|ctx| &ctx.ctx).collect())
            })
            .or_else(|| self.rec_get_patch(ident.inspect()).map(|ctx| vec![ctx]))
            .ok_or_else(|| {
                let (similar_info, similar_name) =
                    self.get_similar_name_and_info(ident.inspect()).unzip();
                TyCheckError::detailed_no_var_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    ident.loc(),
                    namespace.name.to_string(),
                    ident.inspect(),
                    similar_name,
                    similar_info,
                )
            })
    }

    #[allow(unused)]
    pub(crate) fn get_mut_singular_ctxs_by_ident(
        &mut self,
        ident: &ast::Identifier,
        namespace: &Str,
    ) -> SingleTyCheckResult<&mut Context> {
        self.get_mut_singular_ctxs_and_t_by_ident(ident, namespace)
            .map(|ctx| &mut ctx.ctx)
    }

    pub(crate) fn get_mut_singular_ctxs_and_t_by_ident(
        &mut self,
        ident: &ast::Identifier,
        namespace: &Str,
    ) -> SingleTyCheckResult<&mut TypeContext> {
        let err = TyCheckError::no_var_error(
            self.cfg.input.clone(),
            line!() as usize,
            ident.loc(),
            namespace.into(),
            ident.inspect(),
            self.get_similar_name(ident.inspect()),
        );
        self.rec_get_mut_type(ident.inspect()).ok_or(err)
    }

    pub(crate) fn get_singular_ctxs(
        &self,
        obj: &ast::Expr,
        namespace: &Context,
    ) -> SingleTyCheckResult<Vec<&Context>> {
        match obj {
            ast::Expr::Accessor(ast::Accessor::Ident(ident)) => {
                self.get_singular_ctxs_by_ident(ident, namespace)
            }
            ast::Expr::Accessor(ast::Accessor::Attr(attr)) => {
                let local_attr = ast::Expr::Accessor(ast::Accessor::Ident(attr.ident.clone()));
                let mut ctxs = vec![];
                // REVIEW: 両方singularとは限らない?
                for ctx in self.get_singular_ctxs(&attr.obj, namespace)? {
                    ctxs.extend(ctx.get_singular_ctxs(&local_attr, namespace)?);
                }
                Ok(ctxs)
            }
            ast::Expr::Accessor(ast::Accessor::TypeApp(tapp)) => {
                self.get_singular_ctxs(&tapp.obj, namespace)
            }
            ast::Expr::Call(call) => self.get_singular_ctxs(&call.obj, namespace),
            ast::Expr::TypeAscription(tasc) => self.get_singular_ctxs(&tasc.expr, namespace),
            _ => Err(TyCheckError::no_var_error(
                self.cfg.input.clone(),
                line!() as usize,
                obj.loc(),
                self.caused_by(),
                &obj.to_string(),
                None,
            )),
        }
    }

    pub(crate) fn get_mut_singular_ctx_and_t(
        &mut self,
        obj: &ast::Expr,
        namespace: &Str,
    ) -> SingleTyCheckResult<&mut TypeContext> {
        match obj {
            ast::Expr::Accessor(ast::Accessor::Ident(ident)) => {
                self.get_mut_singular_ctxs_and_t_by_ident(ident, namespace)
            }
            ast::Expr::Accessor(ast::Accessor::Attr(attr)) => {
                // REVIEW: 両方singularとは限らない?
                let ctx = self.get_mut_singular_ctx(&attr.obj, namespace)?;
                let attr = ast::Expr::Accessor(ast::Accessor::Ident(attr.ident.clone()));
                ctx.get_mut_singular_ctx_and_t(&attr, namespace)
            }
            ast::Expr::Accessor(ast::Accessor::TypeApp(tapp)) => {
                self.get_mut_singular_ctx_and_t(&tapp.obj, namespace)
            }
            ast::Expr::Call(call) => self.get_mut_singular_ctx_and_t(&call.obj, namespace),
            ast::Expr::TypeAscription(tasc) => {
                self.get_mut_singular_ctx_and_t(&tasc.expr, namespace)
            }
            _ => Err(TyCheckError::no_var_error(
                self.cfg.input.clone(),
                line!() as usize,
                obj.loc(),
                self.caused_by(),
                &obj.to_string(),
                None,
            )),
        }
    }

    pub(crate) fn get_mut_singular_ctx(
        &mut self,
        obj: &ast::Expr,
        namespace: &Str,
    ) -> SingleTyCheckResult<&mut Context> {
        self.get_mut_singular_ctx_and_t(obj, namespace)
            .map(|ctx| &mut ctx.ctx)
    }

    fn get_match_call_t(
        &self,
        kind: SubrKind,
        pos_args: &[hir::PosArg],
        kw_args: &[hir::KwArg],
    ) -> FailableOption<VarInfo> {
        let mut errs = TyCheckErrors::empty();
        if !kw_args.is_empty() {
            // TODO: this error desc is not good
            return Err((
                None,
                TyCheckErrors::from(TyCheckError::default_param_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    kw_args[0].loc(),
                    self.caused_by(),
                    "match",
                )),
            ));
        }
        for pos_arg in pos_args.iter().skip(1) {
            let t = pos_arg.expr.ref_t();
            // Allow only anonymous functions to be passed as match arguments (for aesthetic reasons)
            if !matches!(&pos_arg.expr, hir::Expr::Lambda(_)) {
                return Err((
                    None,
                    TyCheckErrors::from(TyCheckError::type_mismatch_error(
                        self.cfg.input.clone(),
                        line!() as usize,
                        pos_arg.loc(),
                        self.caused_by(),
                        "match",
                        None,
                        &mono("LambdaFunc"),
                        t,
                        self.get_candidates(t),
                        self.get_simple_type_mismatch_hint(&mono("LambdaFunc"), t),
                    )),
                ));
            }
        }
        let match_target_expr_t = pos_args[0].expr.ref_t();
        // Never or T => T
        let mut union_pat_t = Type::Never;
        let mut arm_ts = vec![];
        for (i, pos_arg) in pos_args.iter().skip(1).enumerate() {
            let lambda = erg_common::enum_unwrap!(&pos_arg.expr, hir::Expr::Lambda); // already checked
            if !lambda.params.defaults.is_empty() {
                return Err((
                    None,
                    TyCheckErrors::from(TyCheckError::default_param_error(
                        self.cfg.input.clone(),
                        line!() as usize,
                        pos_args[i + 1].loc(),
                        self.caused_by(),
                        "match",
                    )),
                ));
            }
            if lambda.params.len() != 1 {
                return Err((
                    None,
                    TyCheckErrors::from(TyCheckError::param_error(
                        self.cfg.input.clone(),
                        line!() as usize,
                        pos_args[i + 1].loc(),
                        self.caused_by(),
                        1,
                        lambda.params.len(),
                    )),
                ));
            }
            let mut dummy_tv_cache = TyVarCache::new(self.level, self);
            let rhs = match self.instantiate_param_sig_t(
                &lambda.params.non_defaults[0].raw,
                None,
                &mut dummy_tv_cache,
                Normal,
                ParamKind::NonDefault,
                false,
            ) {
                Ok(ty) => ty,
                Err((ty, es)) => {
                    errs.extend(es);
                    ty
                }
            };
            if lambda.params.non_defaults[0].raw.t_spec.is_none() && rhs.is_free_var() {
                rhs.link(&Obj, None);
            }
            union_pat_t = self.union(&union_pat_t, &rhs);
            arm_ts.push(rhs);
        }
        // NG: expr_t: Nat, union_pat_t: {1, 2}
        // OK: expr_t: Int, union_pat_t: {1} or 'T
        if let Err(err) = self.sub_unify(match_target_expr_t, &union_pat_t, &pos_args[0], None) {
            if DEBUG_MODE {
                eprintln!("match error: {err}");
            }
            errs.push(TyCheckError::match_error(
                self.cfg.input.clone(),
                line!() as usize,
                pos_args[0].loc(),
                self.caused_by(),
                match_target_expr_t,
                &union_pat_t,
                arm_ts,
            ));
            return Err((None, errs));
        }
        let branch_ts = pos_args
            .iter()
            .skip(1)
            .map(|a| ParamTy::Pos(a.expr.ref_t().clone()))
            .collect::<Vec<_>>();
        let Some(mut return_t) = branch_ts
            .first()
            .and_then(|branch| branch.typ().return_t().cloned())
        else {
            errs.push(TyCheckError::args_missing_error(
                self.cfg.input.clone(),
                line!() as usize,
                pos_args[0].loc(),
                "match",
                self.caused_by(),
                vec![Str::ever("obj")],
            ));
            return Err((None, errs));
        };
        for arg_t in branch_ts.iter().skip(1) {
            let branch_t = arg_t.typ().return_t().unwrap_or(&Type::Never);
            // A type that is not determined yet can be anything, also a supertype of the
            // other arms, and `union` would leave it alone: `0 -> 0` was lost next to
            // `m -> m - 1`, whose type is `?L.Output`
            let undetermined = return_t.has_unbound_var() || branch_t.has_unbound_var();
            return_t = if undetermined && &return_t != branch_t {
                or(return_t, branch_t.clone())
            } else {
                self.union(&return_t, branch_t)
            };
        }
        let param_ty = ParamTy::Pos(match_target_expr_t.clone().into_ref());
        let param_ts = [vec![param_ty], branch_ts.to_vec()].concat();
        let t = if kind.is_func() {
            func(param_ts, None, vec![], None, return_t)
        } else {
            proc(param_ts, None, vec![], None, return_t)
        };
        let vi = VarInfo {
            t,
            ..VarInfo::default()
        };
        if errs.is_empty() {
            Ok(vi)
        } else {
            Err((Some(vi), errs))
        }
    }

    pub(crate) fn rec_get_var_info(
        &self,
        ident: &Identifier,
        acc_kind: AccessKind,
        input: &Input,
        namespace: &Context,
    ) -> Triple<VarInfo, TyCheckError> {
        if ident.inspect() == "Self"
            && let Some(self_t) = self.rec_get_self_t()
        {
            return self.rec_get_var_info(
                &Identifier::auto(self_t.local_name()),
                acc_kind,
                input,
                namespace,
            );
        }
        if let Some(vi) = self.get_current_scope_var(&ident.name) {
            match self.validate_visibility(ident, vi, input, namespace) {
                Ok(()) if acc_kind.matches(vi) => {
                    return Triple::Ok(vi.clone());
                }
                Err(err) if !acc_kind.is_local() => {
                    return Triple::Err(err);
                }
                _ => {}
            }
        } else if let Some((name, vi)) = self
            .future_defined_locals
            .get_key_value(&ident.inspect()[..])
        {
            // the line says nothing if it is of another module
            let is_in_this_module = vi
                .def_loc
                .module
                .as_ref()
                .is_none_or(|module| *module == NormalizedPathBuf::from(input.path()));
            if is_in_this_module && name.loc().is_real() && ident.loc() < name.loc() {
                return Triple::Err(TyCheckError::access_before_def_error(
                    input.clone(),
                    line!() as usize,
                    ident.loc(),
                    namespace.name.to_string(),
                    ident.inspect(),
                    name.ln_begin().unwrap_or(0),
                    self.get_similar_name(ident.inspect()),
                ));
            } else if ident.loc() == name.loc() {
                return Triple::Ok(vi.clone());
            }
        } else if let Some((name, _vi)) = self.deleted_locals.get_key_value(&ident.inspect()[..]) {
            return Triple::Err(TyCheckError::access_deleted_var_error(
                input.clone(),
                line!() as usize,
                ident.loc(),
                namespace.name.to_string(),
                ident.inspect(),
                name.ln_begin().unwrap_or(0),
                self.get_similar_name(ident.inspect()),
            ));
        }
        // quantified type variables of a polymorphic type definition
        // (e.g. `T` of `Wrapper|T| = Class {value = T}`)
        if acc_kind.is_local()
            && let Some(vi) = self
                .tv_cache
                .as_ref()
                .and_then(|tv_cache| tv_cache.var_infos.get(&ident.inspect()[..]))
        {
            return Triple::Ok(vi.clone());
        }
        for method_ctx in self.methods_list.iter() {
            match method_ctx.rec_get_var_info(ident, acc_kind, input, namespace) {
                Triple::Ok(vi) => {
                    return Triple::Ok(vi);
                }
                Triple::Err(e) => {
                    return Triple::Err(e);
                }
                Triple::None => {}
            }
        }
        if acc_kind.is_local()
            && let Some(parent) = self
                .get_outer_scope()
                .or_else(|| self.get_builtins_not_self())
        {
            return parent.rec_get_var_info(ident, acc_kind, input, namespace);
        }
        Triple::None
    }

    pub(crate) fn rec_get_mut_var_info(
        &mut self,
        ident: &Identifier,
        acc_kind: AccessKind,
    ) -> Option<&mut VarInfo> {
        if let Some(vi) = self.get_current_scope_var(&ident.name) {
            match self.validate_visibility(ident, vi, &self.cfg.input, self) {
                Ok(()) if acc_kind.matches(vi) => {
                    let vi = self.get_mut_current_scope_var(&ident.name).unwrap();
                    return Some(vi);
                }
                Err(_err) if !acc_kind.is_local() => {
                    return None;
                }
                _ => {}
            }
        }
        if acc_kind.is_local() {
            if let Some(parent) = self.get_mut_outer() {
                return parent.rec_get_mut_var_info(ident, acc_kind);
            }
        } else {
            for method_ctx in self.methods_list.iter_mut() {
                if let Some(vi) = method_ctx.rec_get_mut_var_info(ident, acc_kind) {
                    return Some(vi);
                }
            }
        }
        None
    }

    /// The declaration (or not-yet-lowered definition) of `ident` in this scope
    /// alone: outer scopes are not consulted. A definition implements a
    /// declaration of the scope it is defined in; one of the same name in an
    /// enclosing scope is a different variable, which the definition shadows.
    pub(crate) fn get_decl_info(
        &self,
        ident: &Identifier,
        acc_kind: AccessKind,
        input: &Input,
        namespace: &Context,
    ) -> Triple<VarInfo, TyCheckError> {
        if let Some(vi) = self
            .decls
            .get(&ident.inspect()[..])
            .or_else(|| self.future_defined_locals.get(&ident.inspect()[..]))
        {
            match self.validate_visibility(ident, vi, input, namespace) {
                Ok(()) if acc_kind.matches(vi) => {
                    return Triple::Ok(vi.clone());
                }
                Err(err) if !acc_kind.is_local() => {
                    return Triple::Err(err);
                }
                _ => {}
            }
        }
        for method_ctx in self.methods_list.iter() {
            match method_ctx.get_decl_info(ident, acc_kind, input, namespace) {
                Triple::Ok(vi) => {
                    return Triple::Ok(vi);
                }
                Triple::Err(e) => {
                    return Triple::Err(e);
                }
                Triple::None => {}
            }
        }
        Triple::None
    }

    pub(crate) fn rec_get_decl_info(
        &self,
        ident: &Identifier,
        acc_kind: AccessKind,
        input: &Input,
        namespace: &Context,
    ) -> Triple<VarInfo, TyCheckError> {
        match self.get_decl_info(ident, acc_kind, input, namespace) {
            Triple::None => {}
            found => return found,
        }
        if acc_kind.is_local()
            && let Some(parent) = self
                .get_outer_scope()
                .or_else(|| self.get_builtins_not_self())
        {
            return parent.rec_get_decl_info(ident, acc_kind, input, namespace);
        }
        Triple::None
    }

    pub(crate) fn get_current_param_or_decl(&self, name: &str) -> Option<VarInfo> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        if let Some(vi) = self
            .params
            .iter()
            .find(|(var_name, _)| var_name.as_ref().is_some_and(|n| n.inspect() == name))
            .map(|(_, vi)| vi)
            .or_else(|| self.decls.get(name))
        {
            return Some(vi.clone());
        }
        for method_ctx in self.methods_list.iter() {
            if let Some(vi) = method_ctx.get_current_param_or_decl(name) {
                return Some(vi);
            }
        }
        None
    }

    /// The alternative a value of type `t` will turn out to be at runtime, as far as
    /// that is known now. A type variable stands for its lower bound, if it has one.
    pub(crate) fn known_alternative(t: &Type) -> Type {
        match t {
            Type::FreeVar(fv) if fv.is_linked() => Self::known_alternative(&fv.crack()),
            Type::FreeVar(fv) => match fv.get_sub() {
                Some(sub) if sub != Type::Never => sub,
                _ => t.clone(),
            },
            _ => t.clone(),
        }
    }

    /// Is `t` an error alternative of a `Result`-like union?
    ///
    /// `NoneType` (the `Option` case), `Error` and any subtype of `BaseException`
    /// (the `Result` case) qualify. All of them are distinguishable from every
    /// other alternative at runtime by `is_err` (see `_erg_result.py`).
    pub(crate) fn is_err_alternative(&self, t: &Type) -> bool {
        let t = Self::known_alternative(t);
        t.is_nonetype()
            || self.subtype_of(&t, &Type::Error)
            || self.subtype_of(&t, &mono("BaseException"))
    }

    /// Split a `T or E` union into its success type `T` and its error alternatives `E`.
    pub(crate) fn split_err_alternatives(&self, t: &Type) -> (Type, Vec<Type>) {
        let (err_ts, ok_ts): (Vec<Type>, Vec<Type>) = t
            .ors()
            .into_iter()
            .partition(|t| self.is_err_alternative(t));
        let ok_t = ok_ts
            .into_iter()
            .fold(Type::Never, |acc, t| self.union(&acc, &t));
        (ok_t, err_ts)
    }

    /// A method that takes the success value out of a `T or E`: `.unwrap`,
    /// `.unwrap_or`, `.unwrap_or_exec` and `.unwrap_or_exec!`.
    ///
    /// These are not registered as a patch, because a patch base such as
    /// `T or NoneType` cannot keep `T` from swallowing the error alternative while
    /// unifying: `Int or NoneType <: ?T or NoneType` leaves `?T == Int or NoneType`,
    /// so `.unwrap()` would return the very union it is supposed to open.
    /// Building the signature from the receiver type keeps `T` exact for any error
    /// type instead, a user-supplied one (`Result(Int, ValueError)`) included.
    fn get_unwrap_info(&self, obj_t: &Type, ident: &Identifier) -> Option<VarInfo> {
        let name = &ident.inspect()[..];
        if !matches!(
            name,
            "unwrap" | "unwrap_or" | "unwrap_or_exec" | "unwrap_or_exec!"
        ) {
            return None;
        }
        let self_t = self.squash_tyvar(obj_t.clone());
        let (ok_t, err_ts) = self.split_err_alternatives(&self_t);
        // neither a value that cannot fail nor one that can only fail is unwrappable
        if err_ts.is_empty() || ok_t == Type::Never {
            return None;
        }
        let (t, py_name) = match name {
            "unwrap" => (
                no_var_fn_met(
                    self_t.clone(),
                    vec![],
                    vec![kw("msg", Type::Str)],
                    or(ok_t, mono("Panic")),
                ),
                "Function::result_unwrap",
            ),
            "unwrap_or" => (
                fn1_met(self_t.clone(), ok_t.clone(), ok_t),
                "Function::result_unwrap_or",
            ),
            "unwrap_or_exec" => (
                fn1_met(self_t.clone(), func0(ok_t.clone()), ok_t),
                "Function::result_unwrap_or_exec",
            ),
            // `unwrap_or_exec!`: the same call, but the fallback is a procedure
            _ => (
                pr1_met(self_t.clone(), proc0(ok_t.clone()), ok_t),
                "Function::result_unwrap_or_exec",
            ),
        };
        Some(VarInfo::new(
            t,
            Mutability::Immutable,
            Visibility::BUILTIN_PUBLIC,
            VarKind::Builtin,
            None,
            ContextKind::Patch(self_t),
            Some(Str::ever(py_name)),
            AbsLocation::unknown(),
        ))
    }

    pub(crate) fn get_attr_info(
        &self,
        obj: &hir::Expr,
        ident: &Identifier,
        input: &Input,
        namespace: &Context,
        expect: Option<&Type>,
    ) -> Triple<VarInfo, TyCheckError> {
        // get_attr_info(?T, aaa) == None
        // => ?T(<: Structural({ .aaa = ?U }))
        if PYTHON_MODE
            && obj
                .var_info()
                .is_some_and(|vi| vi.is_ambiguously_typed_parameter())
        {
            let constraint = expect.map_or(Constraint::new_type_of(Type), |t| {
                Constraint::new_subtype_of(t.clone())
            });
            let t = free_var(self.level, constraint);
            if let Some(fv) = obj.ref_t().as_free()
                && let Some((_sub, sup)) = fv.get_subsup()
            {
                let vis = self
                    .instantiate_vis_modifier(&ident.vis)
                    .unwrap_or(VisibilityModifier::Public);
                let structural =
                    Type::Record(dict! { Field::new(vis, ident.inspect().clone()) => t.clone() })
                        .structuralize();
                let intersection = self.intersection(&sup, &structural);
                if intersection != Never {
                    obj.ref_t().update_super(intersection, None, true);
                }
            }
            let muty = Mutability::from(&ident.inspect()[..]);
            let vi = VarInfo::new(
                t,
                muty,
                Visibility::DUMMY_PUBLIC,
                VarKind::Builtin,
                None,
                ContextKind::Dummy,
                None,
                AbsLocation::unknown(),
            );
            return Triple::Ok(vi);
        }
        let self_t = obj.t();
        match self.get_attr_info_from_attributive(&self_t, ident, namespace) {
            Triple::Ok(vi) => {
                return Triple::Ok(vi);
            }
            Triple::Err(e) => {
                return Triple::Err(e);
            }
            _ => {}
        }
        // attr declared by a structural trait requirement (`Self` is substituted by `self_t`)
        match self.get_attr_info_from_structural(&self_t, ident, namespace) {
            Triple::Ok(vi) => {
                return Triple::Ok(vi);
            }
            Triple::Err(e) => {
                return Triple::Err(e);
            }
            _ => {}
        }
        // class/module attr
        if let Ok(singular_ctxs) = self.get_singular_ctxs_by_hir_expr(obj, namespace) {
            for ctx in &singular_ctxs {
                match ctx.rec_get_var_info(ident, AccessKind::UnboundAttr, input, namespace) {
                    Triple::Ok(vi) => {
                        return Triple::Ok(vi);
                    }
                    Triple::Err(e) => {
                        return Triple::Err(e);
                    }
                    Triple::None => {}
                }
            }
            // Untyped PyModule fallback: if the module context is empty, return Obj
            if self_t.is_py_module() && singular_ctxs.iter().all(|ctx| ctx.is_empty()) {
                let muty = Mutability::from(&ident.inspect()[..]);
                return Triple::Ok(VarInfo::new(
                    Type::Obj,
                    muty,
                    Visibility::DUMMY_PUBLIC,
                    VarKind::Builtin,
                    None,
                    ContextKind::Dummy,
                    None,
                    AbsLocation::unknown(),
                ));
            }
        }
        // bound method/instance attr
        match self.get_bound_attr_from_nominal_t(obj, ident, input, namespace) {
            Triple::Ok(vi) => {
                // `P.foo` of a patch is the method itself, `self` still to be
                // passed (`P.foo(1)`), as `Int.abs` is of the class
                let is_namespace = obj.ref_t().is_patch()
                    || !obj.ref_t().is_singleton_refinement_type()
                        && obj.ref_t().is_namespace_of(ident.inspect());
                if let Err(err) = self.check_method_has_self(obj, ident, &vi) {
                    return Triple::Err(err);
                }
                if let Some(self_t) = vi.t.self_t().filter(|_| !is_namespace) {
                    let list = UndoableLinkedList::new();
                    if let Err(errs) = self
                        .undoable_sub_unify(obj.ref_t(), self_t, obj, &list, Some(&"self".into()))
                        .map_err(|mut e| e.remove(0))
                    {
                        return Triple::Err(errs);
                    }
                    drop(list);
                    let res =
                        self.self_unify(obj.ref_t(), self_t, &vi.t, obj, Some(&"self".into()));
                    if DEBUG_MODE {
                        res.unwrap();
                    }
                }
                return Triple::Ok(vi);
            }
            Triple::Err(e) => {
                return Triple::Err(e);
            }
            _ => {}
        }
        for patch in self.find_patches_of(obj.ref_t()) {
            if let Some(vi) = patch.get_current_scope_non_param(&ident.name) {
                return match self.validate_visibility(ident, vi, input, namespace) {
                    Ok(_) => Triple::Ok(vi.clone()),
                    Err(e) => Triple::Err(e),
                };
            }
            for methods_ctx in patch.methods_list.iter() {
                if let Some(vi) = methods_ctx.get_current_scope_non_param(&ident.name) {
                    return match self.validate_visibility(ident, vi, input, namespace) {
                        Ok(_) => Triple::Ok(vi.clone()),
                        Err(e) => Triple::Err(e),
                    };
                }
            }
        }
        let mut imported = self.find_imported_glue_attrs(obj.ref_t(), ident, false);
        if imported.len() == 1 {
            return Triple::Ok(imported.remove(0).1);
        }
        // `.unwrap`/`.unwrap_or`/... of a `T or E` value
        if let Some(vi) = self.get_unwrap_info(obj.ref_t(), ident) {
            return Triple::Ok(vi);
        }
        // REVIEW: get by name > coercion?
        match self.get_attr_type_by_name(obj, ident, namespace) {
            Triple::Ok(method) => {
                let list = UndoableLinkedList::new();
                if self
                    .undoable_sub_unify(obj.ref_t(), &method.definition_type, obj, &list, None)
                    .is_ok()
                {
                    drop(list);
                    let res = self.sub_unify(obj.ref_t(), &method.definition_type, obj, None);
                    if DEBUG_MODE {
                        res.unwrap();
                    }
                    return Triple::Ok(method.method_info.clone());
                }
            }
            Triple::Err(err) if ERG_MODE => {
                return Triple::Err(err);
            }
            _ => {}
        }
        // Untyped Python value fallback: if the obj type is Obj and all normal resolution failed,
        // allow arbitrary attribute access (returns Obj). This enables chained access on values
        // from untyped Python modules (e.g., wave.Error.__name__).
        // This is placed AFTER all normal resolution to avoid interfering with Erg type inference.
        if *obj.ref_t() == Type::Obj {
            let muty = Mutability::from(&ident.inspect()[..]);
            return Triple::Ok(VarInfo::new(
                Type::Obj,
                muty,
                Visibility::DUMMY_PUBLIC,
                VarKind::Builtin,
                None,
                ContextKind::Dummy,
                None,
                AbsLocation::unknown(),
            ));
        }
        self.fallback_get_attr_info(obj, ident, input, namespace, expect)
    }

    fn fallback_get_attr_info(
        &self,
        obj: &hir::Expr,
        ident: &Identifier,
        input: &Input,
        namespace: &Context,
        expect: Option<&Type>,
    ) -> Triple<VarInfo, TyCheckError> {
        if let Ok(coerced) = self.coerce(obj.t(), &obj)
            && &coerced != obj.ref_t()
        {
            let hash = get_hash(obj.ref_t());
            let list = UndoableLinkedList::new();
            obj.ref_t().undoable_coerce(&list);
            if hash == get_hash(obj.ref_t()) {
                return Triple::None;
            }
            if let Triple::Ok(vi) = self.get_attr_info(obj, ident, input, namespace, expect) {
                drop(list);
                obj.ref_t().destructive_link(&coerced);
                return Triple::Ok(vi);
            }
        }
        Triple::None
    }

    /// `f x = x` in a method block of a class is a function of the class. On an instance it
    /// would be passed the instance as its first argument, which its type does not say.
    fn check_method_has_self(
        &self,
        obj: &hir::Expr,
        ident: &Identifier,
        vi: &VarInfo,
    ) -> SingleTyCheckResult<()> {
        let is_plain = vi
            .comptime_decos
            .as_ref()
            .is_some_and(|decos| decos.contains(PLAIN_METHOD));
        let takes_no_self = match &vi.t {
            Type::Quantified(quant) => quant.is_subr() && quant.self_t().is_none(),
            t => t.is_subr() && t.self_t().is_none(),
        };
        if !is_plain || !takes_no_self || obj.ref_t().is_namespace_of(ident.inspect()) {
            return Ok(());
        }
        let class = self.readable_type(obj.t()).derefine();
        let name = ident.inspect();
        let hint = switch_lang!(
            "japanese" => format!("`{name}`は`self`を引数に取らないので、クラスから呼んでください: `{}.{name}`", class.local_name()),
            "simplified_chinese" => format!("`{name}`没有`self`参数，请通过类调用: `{}.{name}`", class.local_name()),
            "traditional_chinese" => format!("`{name}`沒有`self`參數，請透過類呼叫: `{}.{name}`", class.local_name()),
            "english" => format!("`{name}` does not take `self`, so call it on the class: `{}.{name}`", class.local_name()),
        );
        Err(TyCheckError::no_attr_error(
            self.cfg.input.clone(),
            line!() as usize,
            ident.loc(),
            self.caused_by(),
            &class,
            name,
            Some(hint),
        ))
    }

    fn get_bound_attr_from_nominal_t(
        &self,
        obj: &hir::Expr,
        ident: &Identifier,
        input: &Input,
        namespace: &Context,
    ) -> Triple<VarInfo, TyCheckError> {
        let self_t = obj.t().derefine().destructuralize();
        // NOTE: get_nominal_super_type_ctxs({Nat}) == [<Nat>, ...], so we need to derefine
        if let Some(sups) = self.get_nominal_super_type_ctxs(&self_t) {
            for type_ctx in sups {
                let ctx = &type_ctx.ctx;
                match ctx.rec_get_var_info(ident, AccessKind::BoundAttr, input, namespace) {
                    Triple::Ok(vi) => {
                        let vi = self.substitute_attr_typarams(vi, &type_ctx.typ, &self_t);
                        return Triple::Ok(vi);
                    }
                    Triple::Err(e) => {
                        return Triple::Err(e);
                    }
                    _ => {}
                }
                // if self is a methods context
                if let Some(ctx) = self.get_same_name_context(&ctx.name) {
                    match ctx.rec_get_var_info(ident, AccessKind::BoundAttr, input, namespace) {
                        Triple::Ok(vi) => {
                            let vi = self.substitute_attr_typarams(vi, &type_ctx.typ, &self_t);
                            return Triple::Ok(vi);
                        }
                        Triple::Err(e) => {
                            return Triple::Err(e);
                        }
                        _ => {}
                    }
                }
            }
        }
        let coerced = match self.coerce(obj.t(), &()).map_err(|mut es| es.remove(0)) {
            Ok(t) => t,
            Err(e) => {
                return Triple::Err(e);
            }
        };
        if obj.ref_t() != &coerced {
            let ctxs = match self.get_nominal_super_type_ctxs(&coerced).ok_or_else(|| {
                TyCheckError::type_not_found(
                    self.cfg.input.clone(),
                    line!() as usize,
                    obj.loc(),
                    self.caused_by(),
                    &coerced,
                )
            }) {
                Ok(ctxs) => ctxs,
                Err(e) => {
                    return Triple::Err(e);
                }
            };
            for ctx in ctxs {
                match ctx.rec_get_var_info(ident, AccessKind::BoundAttr, input, namespace) {
                    Triple::Ok(vi) => {
                        obj.ref_t().destructive_coerce();
                        return Triple::Ok(vi);
                    }
                    Triple::Err(e) => {
                        return Triple::Err(e);
                    }
                    _ => {}
                }
                if let Some(ctx) = self.get_same_name_context(&ctx.name) {
                    match ctx.rec_get_var_info(ident, AccessKind::BoundAttr, input, namespace) {
                        Triple::Ok(vi) => {
                            return Triple::Ok(vi);
                        }
                        Triple::Err(e) => {
                            return Triple::Err(e);
                        }
                        _ => {}
                    }
                }
            }
        }
        Triple::None
    }

    /// The instance attribute types of a user-defined polymorphic class refer to
    /// the class's (generalized) type parameters
    /// (e.g. `value: T` of `Wrapper|T| = Class {value = T}`).
    /// This method substitutes them with the receiver's own type parameters:
    /// `(Wrapper(Int))::value: T => Int`.
    /// Quantified subroutines (methods) are excluded; their type parameters are
    /// instantiated at the call site (bound via the `self` parameter).
    fn substitute_attr_typarams(&self, mut vi: VarInfo, class_t: &Type, self_t: &Type) -> VarInfo {
        if !class_t.has_qvar() || !vi.t.has_qvar() || matches!(vi.t, Type::Quantified(_)) {
            return vi;
        }
        let self_t = if self_t.qual_name() == class_t.qual_name() {
            self_t.clone()
        } else if let Type::FreeVar(fv) = self_t {
            // e.g. the `self` parameter of a method: `?self(<: Wrapper(?T))`
            match fv.get_super() {
                Some(sup) if sup.qual_name() == class_t.qual_name() => sup,
                _ => return vi,
            }
        } else {
            return vi;
        };
        let _subs = Substituter::substitute_typarams(self, class_t, &self_t)
            .ok()
            .flatten();
        // resolves the undoable links of `_subs` into a detached type
        if let Ok(t) = self.instantiate_def_type(&vi.t) {
            vi.t = t;
        }
        vi
    }

    /// Get an attribute declared by a structural *trait* requirement.
    ///
    /// Unlike `Structural { .x = Int }` (a record, handled by
    /// [`Self::get_attr_info_from_attributive`]), the requirement of
    /// `T = Structural Trait {...}` is the nominal type `T` itself, so the attribute must be
    /// looked up in `T`'s declarations, with `Self` replaced by a fresh type variable
    /// that unification then binds to the receiver.
    ///
    /// Substituting the receiver type directly is not an option: the receiver of
    /// `|A <: T| ...` is a type variable whose own bound mentions `T`, so the result
    /// would be self-referential.
    /// ```erg
    /// SAdd = Structural Trait { .__add__ = (self: Self, other: Self) -> Self }
    /// add|A <: SAdd| x, y: A = x.__add__ y # x.__add__: (self: ?S, other: ?S) -> ?S, ?S :> A
    /// ```
    fn get_attr_info_from_structural(
        &self,
        t: &Type,
        ident: &Identifier,
        namespace: &Context,
    ) -> Triple<VarInfo, TyCheckError> {
        let req = match t {
            Type::FreeVar(fv) if fv.is_linked() => {
                return self.get_attr_info_from_structural(&fv.unwrap_linked(), ident, namespace);
            }
            Type::FreeVar(fv) => match fv.get_super() {
                Some(Type::Structural(req)) => *req,
                _ => return Triple::None,
            },
            Type::Structural(req) => *req.clone(),
            _ => return Triple::None,
        };
        // records are already handled by `get_attr_info_from_attributive`
        if !matches!(req, Type::Mono(_) | Type::Poly { .. }) {
            return Triple::None;
        }
        let self_ph = free_var(self.level, Constraint::new_type_of(Type));
        let Some((field, attr_t)) = self
            .structural_fields(&req, &self_ph)
            .into_iter()
            .find(|(field, _)| &field.symbol == ident.inspect())
        else {
            return Triple::None;
        };
        let muty = Mutability::from(&ident.inspect()[..]);
        let vi = VarInfo::new(
            attr_t,
            muty,
            Visibility::new(field.vis, req.qual_name()),
            VarKind::Declared,
            None,
            ContextKind::Trait,
            None,
            AbsLocation::unknown(),
        );
        if let Err(err) = self.validate_visibility(ident, &vi, &self.cfg.input, namespace) {
            return Triple::Err(err);
        }
        Triple::Ok(vi)
    }

    /// get type from given attributive type (Record).
    /// not ModuleType or ClassType etc.
    /// if `t == Failure`, returns `VarInfo::ILLEGAL`
    fn get_attr_info_from_attributive(
        &self,
        t: &Type,
        ident: &Identifier,
        namespace: &Context,
    ) -> Triple<VarInfo, TyCheckError> {
        match t {
            // (obj: Failure).foo: Failure
            Type::Failure => Triple::Ok(VarInfo::ILLEGAL),
            // Note: Type::Obj is NOT handled here to avoid affecting normal Erg type inference.
            // Untyped Python value propagation is handled via get_attr_info fallback instead.
            Type::FreeVar(fv) if fv.is_linked() => {
                self.get_attr_info_from_attributive(&fv.unwrap_linked(), ident, namespace)
            }
            Type::FreeVar(fv) if fv.get_super().is_some() => {
                let sup = fv.get_super().unwrap();
                self.get_attr_info_from_attributive(&sup, ident, namespace)
            }
            Type::Ref(t) => self.get_attr_info_from_attributive(t, ident, namespace),
            Type::RefMut { before, .. } => {
                self.get_attr_info_from_attributive(before, ident, namespace)
            }
            Type::Refinement(refine) => {
                self.get_attr_info_from_attributive(&refine.t, ident, namespace)
            }
            Type::Record(record) => {
                if let Some((field, attr_t)) = record.get_key_value(ident.inspect()) {
                    let muty = Mutability::from(&ident.inspect()[..]);
                    let vi = VarInfo::new(
                        attr_t.clone(),
                        muty,
                        Visibility::new(field.vis.clone(), Str::ever("<dummy>")),
                        VarKind::Builtin,
                        None,
                        ContextKind::Record,
                        None,
                        AbsLocation::unknown(),
                    );
                    if let Err(err) =
                        self.validate_visibility(ident, &vi, &self.cfg.input, namespace)
                    {
                        return Triple::Err(err);
                    }
                    Triple::Ok(vi)
                } else {
                    Triple::None
                }
            }
            Type::NamedTuple(tuple) => {
                if let Some((field, attr_t)) =
                    tuple.iter().find(|(f, _)| &f.symbol == ident.inspect())
                {
                    let muty = Mutability::from(&ident.inspect()[..]);
                    let vi = VarInfo::new(
                        attr_t.clone(),
                        muty,
                        Visibility::new(field.vis.clone(), Str::ever("<dummy>")),
                        VarKind::Builtin,
                        None,
                        ContextKind::Record,
                        None,
                        AbsLocation::unknown(),
                    );
                    if let Err(err) =
                        self.validate_visibility(ident, &vi, &self.cfg.input, namespace)
                    {
                        return Triple::Err(err);
                    }
                    Triple::Ok(vi)
                } else {
                    Triple::None
                }
            }
            Type::Structural(t) => self.get_attr_info_from_attributive(t, ident, namespace),
            // TODO: And
            Type::Or(tys) => {
                let mut info = Triple::<VarInfo, _>::None;
                // `Panic` is uninhabited, so it cannot withhold an attribute
                for ty in tys.iter().filter(|t| !t.is_panic()) {
                    match (
                        self.get_attr_info_from_attributive(ty, ident, namespace),
                        &info,
                    ) {
                        (Triple::Ok(vi), Triple::Ok(vi_)) => {
                            let res = self.union(&vi.t, &vi_.t);
                            let vis = if vi.vis.is_public() && vi_.vis.is_public() {
                                Visibility::DUMMY_PUBLIC
                            } else {
                                Visibility::DUMMY_PRIVATE
                            };
                            let vi = VarInfo { t: res, vis, ..vi };
                            info = Triple::Ok(vi);
                        }
                        (Triple::Ok(vi), Triple::None) => {
                            info = Triple::Ok(vi);
                        }
                        (Triple::Err(err), _) => {
                            info = Triple::Err(err);
                            break;
                        }
                        (Triple::None, _) => {}
                        (_, Triple::Err(_)) => unreachable!(),
                    }
                }
                info
            }
            _other => Triple::None,
        }
    }

    // returns callee's type, not the return type
    #[allow(clippy::too_many_arguments)]
    fn search_callee_info(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        pos_args: &mut [hir::PosArg],
        kw_args: &[hir::KwArg],
        (var_args, kw_var_args): (Option<&hir::PosArg>, Option<&hir::PosArg>),
        input: &Input,
        namespace: &Context,
    ) -> SingleTyCheckResult<VarInfo> {
        if obj.ref_t() == Type::FAILURE {
            // (...Obj) -> Failure
            return Ok(VarInfo {
                t: Type::Subr(SubrType::new(
                    SubrKind::Func,
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    Failure,
                )),
                ..VarInfo::default()
            });
        }
        // Obj(args) -> Obj: untyped Python value used as callable.
        // This is what a method of it gets too (`o.upper()`), and that is public: with the
        // private default it was compiled to `::upper`, a name no object has.
        if *obj.ref_t() == Type::Obj {
            return Ok(VarInfo {
                t: Type::Subr(SubrType::new(
                    SubrKind::Func,
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    Obj,
                )),
                // and it has the name Python knows: `l.append! 1` calls `append`
                py_name: attr_name
                    .as_ref()
                    .map(|attr| Str::rc(attr.inspect().trim_end_matches('!'))),
                ..VarInfo::const_default_public()
            });
        }
        if let Some(attr_name) = attr_name.as_ref() {
            let mut vi =
                self.search_method_info(obj, attr_name, pos_args, kw_args, input, namespace)?;
            self.check_method_has_self(obj, attr_name, &vi)?;
            vi.t = self.resolve_overload(
                obj,
                vi.t,
                pos_args,
                kw_args,
                (var_args, kw_var_args),
                &Some(attr_name.clone()),
                attr_name,
            )?;
            Ok(vi)
        } else {
            let t = self.resolve_overload(
                obj,
                obj.t(),
                pos_args,
                kw_args,
                (var_args, kw_var_args),
                &None,
                obj,
            )?;
            Ok(VarInfo {
                t,
                ..VarInfo::default()
            })
        }
    }

    fn search_callee_info_without_args(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        input: &Input,
        namespace: &Context,
    ) -> SingleTyCheckResult<VarInfo> {
        if obj.ref_t() == Type::FAILURE {
            // (...Obj) -> Failure
            return Ok(VarInfo {
                t: Type::Subr(SubrType::new(
                    SubrKind::Func,
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    Failure,
                )),
                ..VarInfo::default()
            });
        }
        // Obj(args) -> Obj: untyped Python value used as callable.
        // This is what a method of it gets too (`o.upper()`), and that is public: with the
        // private default it was compiled to `::upper`, a name no object has.
        if *obj.ref_t() == Type::Obj {
            return Ok(VarInfo {
                t: Type::Subr(SubrType::new(
                    SubrKind::Func,
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    Obj,
                )),
                // and it has the name Python knows: `l.append! 1` calls `append`
                py_name: attr_name
                    .as_ref()
                    .map(|attr| Str::rc(attr.inspect().trim_end_matches('!'))),
                ..VarInfo::const_default_public()
            });
        }
        if let Some(attr_name) = attr_name.as_ref() {
            let vi = self.search_method_info_without_args(obj, attr_name, input, namespace)?;
            self.check_method_has_self(obj, attr_name, &vi)?;
            Ok(vi)
        } else {
            Ok(VarInfo {
                t: obj.t(),
                ..VarInfo::default()
            })
        }
    }

    /// ```erg
    /// resolve_overload(obj, (|T|T -> T and (Int, Str) -> Str), [1], ...) => OK(|T| T -> T)
    /// ```
    #[allow(clippy::too_many_arguments)]
    fn resolve_overload(
        &self,
        obj: &hir::Expr,
        instance: Type,
        pos_args: &[hir::PosArg],
        kw_args: &[hir::KwArg],
        (var_args, kw_var_args): (Option<&hir::PosArg>, Option<&hir::PosArg>),
        attr_name: &Option<Identifier>,
        loc: &impl Locational,
    ) -> SingleTyCheckResult<Type> {
        let intersecs = instance.intersection_types();
        if intersecs.len() == 1 {
            Ok(instance)
        } else {
            let mut input_t = subr_t(
                SubrKind::Proc,
                pos_args
                    .iter()
                    .map(|pos| ParamTy::Pos(pos.expr.t()))
                    .collect(),
                None,
                kw_args
                    .iter()
                    .map(|kw| ParamTy::kw(kw.keyword.content.clone(), kw.expr.t()))
                    .collect(),
                None,
                Obj,
            );
            for ty in intersecs.iter() {
                match (ty.is_method(), input_t.is_method()) {
                    (true, false) => {
                        let Type::Subr(sub) = &mut input_t else {
                            unreachable!()
                        };
                        sub.non_default_params
                            .insert(0, ParamTy::kw(Str::ever("self"), obj.t()));
                    }
                    (false, true) => {
                        let Type::Subr(sub) = &mut input_t else {
                            unreachable!()
                        };
                        sub.non_default_params.remove(0);
                    }
                    _ => {}
                }
                // A keyword argument may be for a parameter without a default value
                // (`round(x, ndigits := 1)`), which the type above does not say.
                let takes_kw = || {
                    let Type::Subr(input) = &input_t else {
                        return false;
                    };
                    if input.default_params.is_empty() {
                        return false;
                    }
                    let mut input = input.clone();
                    let kws = std::mem::take(&mut input.default_params);
                    input.non_default_params.extend(kws);
                    self.subtype_of(ty, &Type::Subr(input))
                };
                if (self.subtype_of(ty, &input_t) || takes_kw())
                    && let Ok(instance) = self.instantiate(ty.clone(), obj)
                {
                    let subst = self
                        .substitute_call(
                            obj,
                            &None,
                            &instance,
                            pos_args,
                            kw_args,
                            (var_args, kw_var_args),
                            self,
                        )
                        .is_ok();
                    let eval = self.eval_t_params(instance, self.level, obj).is_ok();
                    if subst && eval {
                        debug_assert!(!ty.is_intersection_type());
                        return Ok(ty.clone());
                    }
                }
            }
            if let Some(default) = instance.default_intersection_type() {
                debug_assert!(!default.is_intersection_type());
                return Ok(default.clone());
            }
            Err(self.overload_error(
                obj,
                attr_name,
                &intersecs,
                pos_args,
                kw_args,
                (var_args, kw_var_args),
                loc.loc(),
            ))
        }
    }

    /// Says of each candidate why it does not take the arguments: they are tried again one by one.
    #[allow(clippy::too_many_arguments)]
    fn overload_error(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        candidates: &[Type],
        pos_args: &[hir::PosArg],
        kw_args: &[hir::KwArg],
        (var_args, kw_var_args): (Option<&hir::PosArg>, Option<&hir::PosArg>),
        callee_loc: Location,
    ) -> TyCheckError {
        // Trying a candidate binds the type variables of the arguments. Without variables there
        // is nothing to bind, so the candidates (and what is checked afterwards) are independent.
        let fix = |expr: &hir::Expr| {
            let mut expr = expr.clone();
            let t = self.readable_type(expr.t());
            if let Some(expr_t) = expr.ref_mut_t() {
                *expr_t = t;
            }
            expr
        };
        let fixed_obj = if attr_name.is_some() {
            fix(obj)
        } else {
            obj.clone()
        };
        let pos_args = pos_args
            .iter()
            .map(|arg| hir::PosArg::new(fix(&arg.expr)))
            .collect::<Vec<_>>();
        let kw_args = kw_args
            .iter()
            .map(|arg| hir::KwArg::new(arg.keyword.clone(), fix(&arg.expr)))
            .collect::<Vec<_>>();
        let arg_locs = pos_args
            .iter()
            .map(|arg| arg.loc())
            .chain(kw_args.iter().map(|arg| arg.loc()))
            .collect::<Vec<_>>();
        // the signature is shown already (see `with_signature`)
        let note = format!("{}: ", callee_name(obj, attr_name));
        let mut wrong_args: Vec<Location> = vec![];
        let mut hints: Vec<String> = vec![];
        let mut reasons = vec![];
        for candidate in candidates {
            let errs = self
                .instantiate(candidate.clone(), obj)
                .and_then(|instance| {
                    self.substitute_call(
                        &fixed_obj,
                        attr_name,
                        &instance,
                        &pos_args,
                        &kw_args,
                        (var_args, kw_var_args),
                        self,
                    )
                })
                .err();
            let mut lines: Vec<String> = vec![];
            for err in errs.into_iter().flatten() {
                let loc = err.core.loc;
                if arg_locs.iter().any(|arg| arg.contains(loc)) && !wrong_args.contains(&loc) {
                    wrong_args.push(loc);
                }
                if let Some(hint) = err.core.get_hint()
                    && !hints.iter().any(|h| h == hint)
                {
                    hints.push(hint.to_string());
                }
                let line = err.core.summary(&note);
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
            let signature = signature(&self.readable_type(candidate.clone()).into_readable());
            reasons.push((signature, lines));
        }
        // the argument, if the candidates agree on which one is wrong
        let loc = match &wrong_args[..] {
            [loc] => *loc,
            _ => callee_loc,
        };
        let passed = pos_args
            .iter()
            .map(|arg| arg.expr.t())
            .chain(kw_args.iter().map(|arg| arg.expr.t()))
            .map(|t| describe_found_type(&t.into_readable()))
            .collect::<Vec<_>>();
        TyCheckError::overload_error(
            self.cfg.input.clone(),
            line!() as usize,
            loc,
            self.caused_by(),
            &callee_name(obj, attr_name),
            reasons,
            &passed,
            // several would contradict each other
            hints.pop().filter(|_| hints.is_empty()),
        )
    }

    pub(crate) fn get_same_name_context(&self, name: &str) -> Option<&Context> {
        if &self.name[..] == name {
            Some(self)
        } else {
            self.get_outer_scope()
                .and_then(|p| p.get_same_name_context(name))
        }
    }

    /// `xs.len()`: what is a method in Python and elsewhere is a function here.
    /// `length` and `size` are what `len` is called in other languages.
    fn get_function_not_method_hint(&self, attr: &str) -> Option<String> {
        if self.cfg.fast_error_report {
            return None;
        }
        let name = match attr {
            "length" | "size" => "len",
            other => other,
        };
        let (_, vi) = self.get_builtins()?.get_var_kv(name)?;
        if !vi.t.is_callable() {
            return None;
        }
        Some(switch_lang!(
            "japanese" => format!("`{name}`はメソッドではなく関数です。`{name}(...)`と書きます"),
            "simplified_chinese" => format!("`{name}`是函数而不是方法，请写作`{name}(...)`"),
            "traditional_chinese" => format!("`{name}`是函式而不是方法，請寫作`{name}(...)`"),
            "english" => format!("`{name}` is a function, not a method: write `{name}(...)`"),
        ))
    }

    pub(crate) fn get_no_attr_hint(&self, self_t: &Type, attr: &str) -> Option<String> {
        self.get_similar_attr(self_t, attr).map(did_you_mean).or_else(|| {
            self.get_function_not_method_hint(attr)
        }).or_else(|| {
            // `f x = x.foo`: nothing is known about `x`, so nothing can be looked up in it
            self_t.is_unbound_var().then(|| switch_lang!(
                "japanese" => "この式の型はまだ決まっていないため、属性を調べられません。型を明示してください（引数なら`x: T`）",
                "simplified_chinese" => "这个表达式的类型尚未确定，无法查找属性。请标注类型（参数写作`x: T`）",
                "traditional_chinese" => "這個表達式的型別尚未確定，無法查找屬性。請標註型別（參數寫作`x: T`）",
                "english" => "the type of this expression is not known yet, so it has no attributes to look up: state its type (`x: T` for a parameter)",
            ).to_string())
        }).or_else(|| {
            let unions = self_t.union_types()?;
            let mismatches = unions.iter().filter(|t| {
                !self.exists_attr(t, attr)
            }).collect::<Vec<_>>();
            if !mismatches.is_empty() && unions.len() != mismatches.len() {
                return Some(switch_lang!(
                    "japanese" => format!("{}型でないことを確かめる必要があります", fmt_vec(&mismatches)),
                    "simplified_chinese" => format!("需要确认不是{}类型", fmt_vec(&mismatches)),
                    "traditional_chinese" => format!("需要確認不是{}類型", fmt_vec(&mismatches)),
                    "english" => format!("You need to confirm that the receiver is not type of {}", fmt_vec(&mismatches)),
                ));
            }
            None
        })
    }

    // Note that the method may be static.
    /// Search an attribute of patches applicable to `t`
    /// (e.g. `IntDouble = Patch Int` provides `.double` for `Int`).
    ///
    /// A patch of a subtype (`Patch Nat`) is more specific than one of its
    /// supertype (`Patch Int`) and wins. Two patches on the same footing that
    /// both define the attribute make it ambiguous: the emitted program calls
    /// one of them, and which is not for the checker to guess, so the call
    /// has to name the patch (`P1.foo(1)`).
    fn get_patch_attr_info(
        &self,
        t: &Type,
        attr_name: &Identifier,
        callable_only: bool,
        input: &Input,
        namespace: &Context,
    ) -> SingleTyCheckResult<Option<VarInfo>> {
        let mut found: Vec<(&Context, VarInfo)> = vec![];
        for patch in self.find_patches_of(t) {
            if let Some(vi) = Self::patch_attr(patch, &attr_name.name, callable_only)
                && !found.iter().any(|(other, _)| other.name == patch.name)
            {
                found.push((patch, vi.clone()));
            }
        }
        if found.is_empty() {
            found = self.find_imported_glue_attrs(t, attr_name, callable_only);
        }
        let base_of = |patch: &Context| match &patch.kind {
            ContextKind::Patch(base) => base.clone(),
            ContextKind::GluePatch(tr_impl) => tr_impl.sub_type.clone(),
            _ => Type::Never,
        };
        let is_shadowed = |patch: &Context| {
            found.iter().any(|(other, _)| {
                other.name != patch.name
                    && self.subtype_of(&base_of(other), &base_of(patch))
                    && !self.subtype_of(&base_of(patch), &base_of(other))
            })
        };
        let candidates = found
            .iter()
            .filter(|(patch, _)| !is_shadowed(patch))
            .collect::<Vec<_>>();
        match candidates.as_slice() {
            // `.unwrap`/`.unwrap_or`/... of a `T or E` value
            [] => Ok(self.get_unwrap_info(t, attr_name)),
            [(_, vi)] => {
                self.validate_visibility(attr_name, vi, input, namespace)?;
                Ok(Some(vi.clone()))
            }
            _ => {
                let patches = candidates
                    .iter()
                    .map(|(patch, _)| patch.name.rsplit([':', '.']).next().unwrap_or(""))
                    .collect::<Vec<_>>();
                // the class, not the singleton type of the receiver (`{1}`)
                let class = match t {
                    Type::Refinement(refine) => refine.t.as_ref(),
                    other => other,
                };
                Err(TyCheckError::ambiguous_patch_attr_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    attr_name.loc(),
                    self.caused_by(),
                    attr_name.inspect(),
                    class,
                    &patches,
                ))
            }
        }
    }

    /// The attribute `name` the patch, or one of its methods blocks, defines
    fn patch_attr<'a>(
        patch: &'a Context,
        name: &VarName,
        callable_only: bool,
    ) -> Option<&'a VarInfo> {
        let lookup = |ctx: &'a Context| {
            if callable_only {
                ctx.get_current_scope_callable(name)
            } else {
                ctx.get_current_scope_non_param(name)
            }
        };
        lookup(patch).or_else(|| {
            patch
                .methods_list
                .iter()
                .find_map(|methods| lookup(&methods.ctx))
        })
    }

    fn search_method_info(
        &self,
        obj: &hir::Expr,
        attr_name: &Identifier,
        pos_args: &[hir::PosArg],
        kw_args: &[hir::KwArg],
        input: &Input,
        namespace: &Context,
    ) -> SingleTyCheckResult<VarInfo> {
        // search_method_info(?T, aaa, pos_args: [1, 2]) == None
        // => ?T(<: Structural({ .aaa = (self: ?T, ?U, ?V) -> ?W }))
        // search_method_info(?T, aaa, kw_args: [b:=1, c:=2]) == None
        // => ?T(<: Structural({ .aaa = (self: ?T, b: ?U, c: ?V) -> ?W }))
        if PYTHON_MODE
            && obj
                .var_info()
                .is_some_and(|vi| vi.is_ambiguously_typed_parameter())
        {
            let nd_params = pos_args
                .iter()
                .map(|_| ParamTy::Pos(free_var(self.level, Constraint::new_type_of(Type))))
                .collect::<Vec<_>>();
            let d_params = kw_args
                .iter()
                .map(|arg| {
                    ParamTy::kw(
                        arg.keyword.inspect().clone(),
                        free_var(self.level, Constraint::new_type_of(Type)),
                    )
                })
                .collect::<Vec<_>>();
            let return_t = free_var(self.level, Constraint::new_type_of(Type));
            let mut subr_t = fn_met(obj.t(), nd_params, None, d_params, None, return_t);
            if let Some(fv) = obj.ref_t().as_free()
                && let Some((_sub, sup)) = fv.get_subsup()
            {
                // avoid recursion
                *subr_t.mut_self_t().unwrap() = Failure;
                let vis = self
                    .instantiate_vis_modifier(&attr_name.vis)
                    .unwrap_or(VisibilityModifier::Public);
                let structural = Type::Record(
                    dict! { Field::new(vis, attr_name.inspect().clone()) => subr_t.clone() },
                )
                .structuralize();
                let intersection = self.intersection(&sup, &structural);
                if intersection != Never {
                    obj.ref_t().update_super(intersection, None, true);
                }
            }
            let muty = Mutability::from(&attr_name.inspect()[..]);
            let vi = VarInfo::new(
                subr_t,
                muty,
                Visibility::DUMMY_PUBLIC,
                VarKind::Builtin,
                None,
                ContextKind::Dummy,
                None,
                AbsLocation::unknown(),
            );
            return Ok(vi);
        }
        match self.get_attr_info_from_attributive(obj.ref_t(), attr_name, namespace) {
            // Untyped value (Obj): make callable for method call context
            Triple::Ok(vi) if vi.t == Type::Obj => {
                let subr_t = Type::Subr(SubrType::new(
                    SubrKind::Func,
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    Obj,
                ));
                return Ok(VarInfo { t: subr_t, ..vi });
            }
            Triple::Ok(vi) => {
                return Ok(vi);
            }
            Triple::Err(e) => {
                return Err(e);
            }
            _ => {}
        }
        // method declared by a structural trait requirement (`Self` is substituted by the receiver)
        match self.get_attr_info_from_structural(obj.ref_t(), attr_name, namespace) {
            Triple::Ok(vi) => {
                return Ok(vi);
            }
            Triple::Err(e) => {
                return Err(e);
            }
            _ => {}
        }
        if let Ok(singular_ctxs) = self.get_singular_ctxs_by_hir_expr(obj, namespace) {
            for ctx in &singular_ctxs {
                if let Some(vi) = ctx.get_current_scope_non_param(&attr_name.name) {
                    self.validate_visibility(attr_name, vi, input, namespace)?;
                    return Ok(vi.clone());
                }
                for method_ctx in ctx.methods_list.iter() {
                    if let Some(vi) = method_ctx.get_current_scope_non_param(&attr_name.name) {
                        self.validate_visibility(attr_name, vi, input, namespace)?;
                        return Ok(vi.clone());
                    }
                }
            }
            // Untyped PyModule: any method call returns Obj
            if obj.ref_t().is_py_module() && singular_ctxs.iter().all(|ctx| ctx.is_empty()) {
                let subr_t = Type::Subr(SubrType::new(
                    SubrKind::Func,
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    vec![],
                    Some(ParamTy::Pos(ref_(Obj))),
                    Obj,
                ));
                let muty = Mutability::from(&attr_name.inspect()[..]);
                return Ok(VarInfo::new(
                    subr_t,
                    muty,
                    Visibility::DUMMY_PUBLIC,
                    VarKind::Builtin,
                    None,
                    ContextKind::Dummy,
                    None,
                    AbsLocation::unknown(),
                ));
            }
        }
        let mut checked = vec![];
        // FIXME: tests/should_ok/collection.er
        let obj_t = if obj.ref_t().lower_bounded().is_dict() {
            obj.t()
        } else {
            obj.ref_t().lower_bounded()
        };
        for ctx in self.get_nominal_super_type_ctxs(&obj_t).ok_or_else(|| {
            TyCheckError::type_not_found(
                self.cfg.input.clone(),
                line!() as usize,
                obj.loc(),
                self.caused_by(),
                obj.ref_t(),
            )
        })? {
            checked.push(&ctx.typ);
            if let Some(vi) = ctx.get_current_scope_non_param(&attr_name.name) {
                self.validate_visibility(attr_name, vi, input, namespace)?;
                return Ok(vi.clone());
            }
            for methods_ctx in ctx.methods_list.iter() {
                if let Some(vi) = methods_ctx.get_current_scope_non_param(&attr_name.name) {
                    self.validate_visibility(attr_name, vi, input, namespace)?;
                    return Ok(vi.clone());
                }
            }
            if let Some(ctx) = self.get_same_name_context(&ctx.name) {
                match ctx.rec_get_var_info(attr_name, AccessKind::BoundAttr, input, namespace) {
                    Triple::Ok(t) => {
                        return Ok(t);
                    }
                    Triple::Err(e) => {
                        return Err(e);
                    }
                    Triple::None => {}
                }
            }
        }
        if obj.ref_t() != &obj.ref_t().lower_bounded() {
            for ctx in self
                .get_nominal_super_type_ctxs(obj.ref_t())
                .ok_or_else(|| {
                    TyCheckError::type_not_found(
                        self.cfg.input.clone(),
                        line!() as usize,
                        obj.loc(),
                        self.caused_by(),
                        obj.ref_t(),
                    )
                })?
            {
                if checked.contains(&&ctx.typ) {
                    continue;
                }
                if let Some(vi) = ctx.get_current_scope_non_param(&attr_name.name) {
                    self.validate_visibility(attr_name, vi, input, namespace)?;
                    return Ok(vi.clone());
                }
                for methods_ctx in ctx.methods_list.iter() {
                    if let Some(vi) = methods_ctx.get_current_scope_non_param(&attr_name.name) {
                        self.validate_visibility(attr_name, vi, input, namespace)?;
                        return Ok(vi.clone());
                    }
                }
                if let Some(ctx) = self.get_same_name_context(&ctx.name) {
                    match ctx.rec_get_var_info(attr_name, AccessKind::BoundAttr, input, namespace) {
                        Triple::Ok(t) => {
                            return Ok(t);
                        }
                        Triple::Err(e) => {
                            return Err(e);
                        }
                        Triple::None => {}
                    }
                }
            }
        }
        // Patch methods rank below nominal methods (searched above), but for a concrete
        // receiver an applicable patch takes precedence over the name-based guess below
        // (`get_attr_type_by_name`), so that e.g. a same-named trait method declaration
        // does not shadow a patch method (and so that the compiled code calls the patch
        // function, which actually exists at runtime)
        if ERG_MODE
            && !obj.ref_t().has_unbound_var()
            && let Some(vi) =
                self.get_patch_attr_info(obj.ref_t(), attr_name, false, input, namespace)?
        {
            return Ok(vi);
        }
        let mut method_type_err = None;
        match self.get_attr_type_by_name(obj, attr_name, namespace) {
            Triple::Ok(method) => {
                let res = self
                    .instantiate_def_type(&method.definition_type)
                    .and_then(|def_t| {
                        let list = UndoableLinkedList::new();
                        self.undoable_sub_unify(obj.ref_t(), &def_t, obj, &list, None)?;
                        drop(list);
                        let res = self.sub_unify(obj.ref_t(), &def_t, obj, None);
                        if DEBUG_MODE {
                            res.unwrap();
                        }
                        Ok(())
                    });
                match res {
                    Ok(()) => {
                        return Ok(method.method_info.clone());
                    }
                    // the found method (e.g. a trait method declaration) is not applicable
                    // to `obj`; fall back to the patch method search below
                    // HACK: change this func's return type to TyCheckResult<Type>
                    Err(mut errs) => {
                        method_type_err = Some(errs.remove(0));
                    }
                }
            }
            Triple::Err(err) if ERG_MODE => {
                return Err(err);
            }
            _ => {}
        }
        if PYTHON_MODE {
            if let Some(subr_t) = self.get_union_attr_type_by_name(attr_name) {
                let muty = Mutability::from(&attr_name.inspect()[..]);
                let vi = VarInfo::new(
                    subr_t,
                    muty,
                    Visibility::DUMMY_PUBLIC,
                    VarKind::Builtin,
                    None,
                    ContextKind::Dummy,
                    None,
                    AbsLocation::unknown(),
                );
                return Ok(vi);
            }
        } else if let Some(vi) =
            self.get_patch_attr_info(obj.ref_t(), attr_name, false, input, namespace)?
        {
            return Ok(vi);
        }
        let coerced = self
            .coerce(obj.t(), &())
            .map_err(|mut errs| errs.remove(0))?;
        if coerced != Never && &coerced != obj.ref_t() && obj.ref_t().as_free().is_some() {
            let hash = get_hash(obj.ref_t());
            obj.ref_t().destructive_link(&coerced); // obj.ref_t().coerce(None);
            if get_hash(obj.ref_t()) != hash {
                return self
                    .search_method_info(obj, attr_name, pos_args, kw_args, input, namespace);
            }
        }
        if let Some(err) = method_type_err {
            return Err(err);
        }
        Err(TyCheckError::no_attr_error(
            self.cfg.input.clone(),
            line!() as usize,
            attr_name.loc(),
            namespace.name.to_string(),
            obj.ref_t(),
            attr_name.inspect(),
            self.get_no_attr_hint(obj.ref_t(), attr_name.inspect()),
        ))
    }

    fn search_method_info_without_args(
        &self,
        obj: &hir::Expr,
        attr_name: &Identifier,
        input: &Input,
        namespace: &Context,
    ) -> SingleTyCheckResult<VarInfo> {
        match self.get_attr_info_from_attributive(obj.ref_t(), attr_name, namespace) {
            Triple::Ok(vi) => {
                return Ok(vi);
            }
            Triple::Err(e) => {
                return Err(e);
            }
            _ => {}
        }
        if let Ok(singular_ctxs) = self.get_singular_ctxs_by_hir_expr(obj, namespace) {
            for ctx in singular_ctxs {
                if let Some(vi) = ctx.get_current_scope_callable(&attr_name.name) {
                    self.validate_visibility(attr_name, vi, input, namespace)?;
                    return Ok(vi.clone());
                }
                for method_ctx in ctx.methods_list.iter() {
                    if let Some(vi) = method_ctx.get_current_scope_callable(&attr_name.name) {
                        self.validate_visibility(attr_name, vi, input, namespace)?;
                        return Ok(vi.clone());
                    }
                }
            }
        }
        for ctx in self
            .get_nominal_super_type_ctxs(obj.ref_t())
            .ok_or_else(|| {
                TyCheckError::type_not_found(
                    self.cfg.input.clone(),
                    line!() as usize,
                    obj.loc(),
                    self.caused_by(),
                    obj.ref_t(),
                )
            })?
        {
            if let Some(vi) = ctx.get_current_scope_callable(&attr_name.name) {
                self.validate_visibility(attr_name, vi, input, namespace)?;
                return Ok(vi.clone());
            }
            for methods_ctx in ctx.methods_list.iter() {
                if let Some(vi) = methods_ctx.get_current_scope_callable(&attr_name.name) {
                    self.validate_visibility(attr_name, vi, input, namespace)?;
                    return Ok(vi.clone());
                }
            }
            if let Some(ctx) = self.get_same_name_context(&ctx.name) {
                match ctx.rec_get_var_info(attr_name, AccessKind::BoundAttr, input, namespace) {
                    Triple::Ok(vi) => {
                        return Ok(vi);
                    }
                    Triple::Err(e) => {
                        return Err(e);
                    }
                    Triple::None => {}
                }
            }
        }
        // see the comment in `search_method_info`
        if ERG_MODE
            && !obj.ref_t().has_unbound_var()
            && let Some(vi) =
                self.get_patch_attr_info(obj.ref_t(), attr_name, true, input, namespace)?
        {
            return Ok(vi);
        }
        let mut method_type_err = None;
        match self.get_attr_type_by_name(obj, attr_name, namespace) {
            Triple::Ok(method) => {
                let res = self
                    .instantiate_def_type(&method.definition_type)
                    .and_then(|def_t| {
                        let list = UndoableLinkedList::new();
                        self.undoable_sub_unify(obj.ref_t(), &def_t, obj, &list, None)?;
                        drop(list);
                        let res = self.sub_unify(obj.ref_t(), &def_t, obj, None);
                        if DEBUG_MODE {
                            res.unwrap();
                        }
                        Ok(())
                    });
                match res {
                    Ok(()) => {
                        return Ok(method.method_info.clone());
                    }
                    // the found method (e.g. a trait method declaration) is not applicable
                    // to `obj`; fall back to the patch method search below
                    // HACK: change this func's return type to TyCheckResult<Type>
                    Err(mut errs) => {
                        method_type_err = Some(errs.remove(0));
                    }
                }
            }
            Triple::Err(err) if ERG_MODE => {
                return Err(err);
            }
            _ => {}
        }
        if PYTHON_MODE {
            if let Some(subr_t) = self.get_union_attr_type_by_name(attr_name) {
                let muty = Mutability::from(&attr_name.inspect()[..]);
                let vi = VarInfo::new(
                    subr_t,
                    muty,
                    Visibility::DUMMY_PUBLIC,
                    VarKind::Builtin,
                    None,
                    ContextKind::Dummy,
                    None,
                    AbsLocation::unknown(),
                );
                return Ok(vi);
            }
        } else if let Some(vi) =
            self.get_patch_attr_info(obj.ref_t(), attr_name, true, input, namespace)?
        {
            return Ok(vi);
        }
        let coerced = self
            .coerce(obj.t(), &())
            .map_err(|mut errs| errs.remove(0))?;
        // REVIEW: if obj.ref_t() is not a free-var but contains free-vars
        if coerced != Never && &coerced != obj.ref_t() && obj.ref_t().as_free().is_some() {
            let hash = get_hash(obj.ref_t());
            obj.ref_t().destructive_link(&coerced); // obj.ref_t().coerce(None);
            if get_hash(obj.ref_t()) != hash {
                return self.search_method_info_without_args(obj, attr_name, input, namespace);
            }
        }
        if let Some(err) = method_type_err {
            return Err(err);
        }
        Err(TyCheckError::no_attr_error(
            self.cfg.input.clone(),
            line!() as usize,
            attr_name.loc(),
            namespace.name.to_string(),
            obj.ref_t(),
            attr_name.inspect(),
            self.get_no_attr_hint(obj.ref_t(), attr_name.inspect()),
        ))
    }

    pub(crate) fn validate_visibility(
        &self,
        ident: &Identifier,
        vi: &VarInfo,
        input: &Input,
        namespace: &Context,
    ) -> SingleTyCheckResult<()> {
        if vi.vis.compatible(&ident.acc_kind(), namespace) {
            Ok(())
        } else {
            Err(TyCheckError::visibility_error(
                input.clone(),
                line!() as usize,
                ident.loc(),
                self.caused_by(),
                ident.inspect(),
                vi.vis.clone(),
            ))
        }
    }

    // HACK: dname.loc()はダミーLocationしか返さないので、エラーならop.loc()で上書きする
    fn append_loc_info(&self, e: TyCheckError, loc: Location) -> TyCheckError {
        if e.core.loc == Location::Unknown {
            let mut sub_msgs = Vec::new();
            for sub_msg in e.core.sub_messages {
                sub_msgs.push(SubMessage::ambiguous_new(loc, sub_msg.msg, sub_msg.hint));
            }
            let core = ErrorCore::new(
                sub_msgs,
                e.core.main_message,
                e.core.errno,
                e.core.kind,
                e.core.loc,
            );
            TyCheckError::new(core, self.cfg.input.clone(), e.caused_by)
        } else {
            e
        }
    }

    /// Extract integer interval bounds `[lo, hi]` (`None` = unbounded) from a refinement /
    /// interval type over `Int`/`Nat`. Returns `None` if the type is not an integer type
    /// with usable bounds (so the caller leaves the result type unchanged).
    pub(crate) fn int_interval_bounds(&self, t: &Type) -> Option<(Option<i64>, Option<i64>)> {
        fn const_int(tp: &TyParam) -> Option<i64> {
            match tp {
                TyParam::Value(ValueObj::Int(n)) => Some(*n),
                TyParam::Value(ValueObj::Nat(n)) => i64::try_from(*n).ok(),
                TyParam::FreeVar(fv) if fv.is_linked() => const_int(&fv.crack()),
                _ => None,
            }
        }
        fn apply(var: &str, pred: &Predicate, lo: &mut Option<i64>, hi: &mut Option<i64>) {
            match pred {
                Predicate::Equal { lhs, rhs } if &lhs[..] == var => {
                    if let Some(n) = const_int(rhs) {
                        *lo = Some(lo.map_or(n, |l| l.max(n)));
                        *hi = Some(hi.map_or(n, |h| h.min(n)));
                    }
                }
                Predicate::GreaterEqual { lhs, rhs } if &lhs[..] == var => {
                    if let Some(n) = const_int(rhs) {
                        *lo = Some(lo.map_or(n, |l| l.max(n)));
                    }
                }
                Predicate::LessEqual { lhs, rhs } if &lhs[..] == var => {
                    if let Some(n) = const_int(rhs) {
                        *hi = Some(hi.map_or(n, |h| h.min(n)));
                    }
                }
                Predicate::And(p1, p2) => {
                    apply(var, p1, lo, hi);
                    apply(var, p2, lo, hi);
                }
                _ => {}
            }
        }
        match t {
            Type::FreeVar(fv) if fv.is_linked() => self.int_interval_bounds(&fv.crack()),
            // Type variables / generic params may unify to anything; never treat them as
            // integers (otherwise a generic `(x, y) -> x + y` would be refined to Nat).
            Type::FreeVar(_) => None,
            Type::Refinement(r) => {
                let (mut lo, mut hi) = self.int_interval_bounds(&r.t)?;
                apply(&r.var, &r.pred, &mut lo, &mut hi);
                Some((lo, hi))
            }
            // only concrete nominal integer types
            Nat => Some((Some(0), None)),
            Int => Some((None, None)),
            _ => None,
        }
    }

    fn build_num_refinement(&self, base: Type, lo: Option<i64>, hi: Option<i64>) -> Option<Type> {
        let in_i32 = |n: i64| i32::try_from(n).ok();
        let var = Str::ever("_v");
        match (lo, hi) {
            (None, None) => None,
            // a single-value interval `[a, a]` is the singleton `{a}`
            // (`{_v: T | _v == a}`), which displays as `{a}` instead of the verbose
            // `{_v: T | _v >= a and _v <= a}`.
            (Some(a), Some(b)) if a == b => Some(refinement(
                var.clone(),
                base,
                Predicate::eq(var, TyParam::value(in_i32(a)?)),
            )),
            (Some(a), Some(b)) if a < b => Some(closed_range(base, in_i32(a)?, in_i32(b)?)),
            (Some(a), None) => Some(refinement(
                var.clone(),
                base,
                Predicate::ge(var, TyParam::value(in_i32(a)?)),
            )),
            (None, Some(b)) => Some(refinement(
                var.clone(),
                base,
                Predicate::le(var, TyParam::value(in_i32(b)?)),
            )),
            _ => None,
        }
    }

    /// Compute a refined result type for an arithmetic binop (`+`/`-`/`*`/`/`) from the
    /// concrete operand types. Returns `None` when no refinement applies. This is a *leaf*
    /// computation (it builds the result type directly and never re-enters projection
    /// evaluation), so it cannot cause unbounded recursion.
    pub(crate) fn refine_num_binop(&self, op: TokenKind, l_t: &Type, r_t: &Type) -> Option<Type> {
        let (llo, lhi) = self.int_interval_bounds(l_t)?;
        let (rlo, rhi) = self.int_interval_bounds(r_t)?;
        let add = |a: Option<i64>, b: Option<i64>| a.zip(b).and_then(|(a, b)| a.checked_add(b));
        let sub = |a: Option<i64>, b: Option<i64>| a.zip(b).and_then(|(a, b)| a.checked_sub(b));
        let mul = |a: Option<i64>, b: Option<i64>| a.zip(b).and_then(|(a, b)| a.checked_mul(b));
        // `ratio_base` selects `Ratio` for true division; otherwise the base is `Nat`/`Int`
        // chosen below from the sign of the result's lower bound.
        let (ratio_base, lo, hi) = match op {
            TokenKind::Plus => (false, add(llo, rlo), add(lhi, rhi)),
            TokenKind::Minus => (false, sub(llo, rhi), sub(lhi, rlo)),
            // multiplication of non-negative operands stays in `[lo*lo, hi*hi]`
            TokenKind::Star if llo.is_some_and(|l| l >= 0) && rlo.is_some_and(|r| r >= 0) => {
                (false, mul(llo, rlo), mul(lhi, rhi))
            }
            // true division: only the non-negative / strictly-positive case is sound here
            // (it rules out division by zero and avoids sign analysis). `a / b` then lies in
            // `[floor(a_lo / b_hi), ceil(a_hi / b_lo)]` and is a non-negative `Ratio`.
            TokenKind::Slash if llo.is_some_and(|l| l >= 0) && rlo.is_some_and(|r| r >= 1) => {
                let a_lo = llo.unwrap();
                let b_lo = rlo.unwrap();
                let lo = match rhi {
                    Some(b_hi) => Some(a_lo.div_euclid(b_hi)),
                    None => Some(0),
                };
                let hi = lhi.and_then(|a_hi| {
                    a_hi.checked_add(b_lo)
                        .and_then(|x| x.checked_sub(1))
                        .map(|x| x.div_euclid(b_lo))
                });
                (true, lo, hi)
            }
            _ => return None,
        };
        let base = if ratio_base {
            Ratio
        } else if lo.is_some_and(|a| a >= 0) {
            Nat
        } else {
            Int
        };
        self.build_num_refinement(base, lo, hi)
    }

    pub(crate) fn get_binop_t(
        &self,
        op: &Token,
        args: &mut [hir::PosArg],
        input: &Input,
        namespace: &Context,
    ) -> TyCheckResult<VarInfo> {
        erg_common::debug_power_assert!(args.len() == 2);
        let Some(cont) = binop_to_dname(op.inspect()) else {
            return Err(TyCheckError::no_var_error(
                self.cfg.input.clone(),
                line!() as usize,
                op.loc(),
                namespace.caused_by(),
                op.inspect(),
                None,
            )
            .into());
        };
        // not a `Token::from_str(op.kind, cont)` because ops are defined as symbols
        let symbol = Token::symbol_with_loc(Str::rc(cont), Location::concat(&args[0], &args[1]));
        let ident = Identifier::private_from_token(symbol.clone());
        let t = self
            .rec_get_var_info(&ident, AccessKind::Name, input, namespace)
            .none_or_result(|| {
                let (similar_info, similar_name) =
                    namespace.get_similar_name_and_info(ident.inspect()).unzip();
                TyCheckError::detailed_no_var_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    ident.loc(),
                    namespace.caused_by(),
                    ident.inspect(),
                    similar_name,
                    similar_info,
                )
            })?;
        if matches!(cont, "__lt__" | "__le__" | "__gt__" | "__ge__") {
            let (lhs, rhs) = (args[0].expr.t(), args[1].expr.t());
            if let Some(res) = self.unify_ordered_tuples(&lhs, &rhs, &symbol) {
                return res.map(|()| VarInfo {
                    t: bin_op(lhs, rhs, Bool),
                    ..t
                });
            }
        }
        let op = hir::Expr::Accessor(hir::Accessor::private(symbol, t));
        self.get_call_t(&op, &None, args, &[], (None, None), input, namespace)
            .map_err(|(_, errs)| {
                let hir::Expr::Accessor(hir::Accessor::Ident(op_ident)) = op else {
                    return errs;
                };
                let vi = op_ident.vi.clone();
                let lhs = args[0].expr.clone();
                let rhs = args[1].expr.clone();
                let bin = hir::BinOp::new(op_ident.raw.name.into_token(), lhs, rhs, vi);
                let errs = errs
                    .into_iter()
                    .map(|e| self.append_loc_info(e, bin.loc()))
                    .collect();
                TyCheckErrors::new(errs)
            })
    }

    /// Checks `lhs < rhs` of two tuples element by element, as `|O <: PartialOrd|(O, O) -> Bool`
    /// is applied to each pair. (Merging the tuples as a whole into one `O` would lose the
    /// types of the elements if one is a `NamedTuple`.) The elements only the longer one has
    /// are never compared.
    ///
    /// This has to unify, not just judge: in `f x, y = (x, 1) < (y, 1)`, `x` and `y` get
    /// their constraint here.
    ///
    /// `None` if one of them is not a tuple.
    fn unify_ordered_tuples(
        &self,
        lhs: &Type,
        rhs: &Type,
        loc: &impl Locational,
    ) -> Option<TyCheckResult<()>> {
        // `Failure` stands for a tuple of any length, of which every element is a
        // `Failure` again: there is no end to comparing two of them
        if lhs.is_failure() || rhs.is_failure() {
            return Some(Ok(()));
        }
        let ls = self.convert_type_to_tuple_type(lhs.clone()).ok()?;
        let rs = self.convert_type_to_tuple_type(rhs.clone()).ok()?;
        for (i, (l, r)) in ls.iter().zip(rs.iter()).enumerate() {
            let is_ok = match self.unify_ordered_tuples(l, r, loc) {
                Some(res) => res.is_ok(),
                None => self.unify_ordered(l, r, loc),
            };
            if !is_ok {
                return Some(Err(TyCheckError::incomparable_elements_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    loc.loc(),
                    self.caused_by(),
                    i + 1,
                    &l.derefine(),
                    &r.derefine(),
                )
                .into()));
            }
        }
        Some(Ok(()))
    }

    fn unify_ordered(&self, lhs: &Type, rhs: &Type, loc: &impl Locational) -> bool {
        let partial_ord = mono("PartialOrd");
        let operand = free_var(self.level, Constraint::new_subtype_of(partial_ord.clone()));
        self.sub_unify(lhs, &operand, loc, None).is_ok()
            && self.sub_unify(rhs, &operand, loc, None).is_ok()
            && self.is_ordered(&operand.get_sub().unwrap_or(operand), &partial_ord)
    }

    pub(crate) fn get_unaryop_t(
        &self,
        op: &Token,
        args: &mut [hir::PosArg],
        input: &Input,
        namespace: &Context,
    ) -> TyCheckResult<VarInfo> {
        erg_common::debug_power_assert!(args.len() == 1);
        let Some(cont) = unaryop_to_dname(op.inspect()) else {
            return Err(TyCheckError::no_var_error(
                self.cfg.input.clone(),
                line!() as usize,
                op.loc(),
                namespace.caused_by(),
                op.inspect(),
                None,
            )
            .into());
        };
        let symbol = Token::symbol(cont);
        let ident = Identifier::private_from_token(symbol.clone());
        let vi = self
            .rec_get_var_info(&ident, AccessKind::Name, input, namespace)
            .none_or_result(|| {
                let (similar_info, similar_name) =
                    namespace.get_similar_name_and_info(ident.inspect()).unzip();
                TyCheckError::detailed_no_var_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    ident.loc(),
                    namespace.caused_by(),
                    ident.inspect(),
                    similar_name,
                    similar_info,
                )
            })?;
        let op = hir::Expr::Accessor(hir::Accessor::private(symbol, vi));
        self.get_call_t(&op, &None, args, &[], (None, None), input, namespace)
            .map_err(|(_, errs)| {
                let hir::Expr::Accessor(hir::Accessor::Ident(op_ident)) = op else {
                    return errs;
                };
                let vi = op_ident.vi.clone();
                let expr = args[0].expr.clone();
                let unary = hir::UnaryOp::new(op_ident.raw.name.into_token(), expr, vi);
                let errs = errs
                    .into_iter()
                    .map(|e| self.append_loc_info(e, unary.loc()))
                    .collect();
                TyCheckErrors::new(errs)
            })
    }

    /// Propagate mutable dependent types changes
    /// 可変依存型の変更を伝搬させる
    /// ```erg
    /// v = ![] # Γ: { v: [Int; 0]! }
    /// v.push! 1 # v: [Int; 0]! ~> [Int; 1]!; Γ: { v: [Int; 1]! }
    /// v # : [Int; 1]!
    /// ```
    pub(crate) fn propagate(
        &mut self,
        subr_t: &mut Type,
        receiver: &hir::Expr,
    ) -> TyCheckResult<()> {
        if let Type::Subr(subr) = subr_t {
            if let Some(self_t) = subr.mut_self_t() {
                log!(info "Propagating:\n {self_t}");
                if let RefMut {
                    after: Some(after), ..
                } = self_t
                {
                    log!(info "~> {after}\n");
                    *self_t = *after.clone();
                    if let Some(ident) = receiver.as_ident()
                        && let Some(vi) = self.rec_get_mut_var_info(&ident.raw, AccessKind::Name)
                    {
                        vi.t = self_t.clone();
                    }
                }
            }
            Ok(())
        } else {
            Ok(())
        }
    }

    fn not_callable_error(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        other: &Type,
        hint: Option<String>,
    ) -> TyCheckErrors {
        let loc = if let Some(attr_name) = attr_name {
            Location::concat(obj, attr_name)
        } else {
            obj.loc()
        };
        let name = callee_name(obj, attr_name);
        let other = self.readable_type(other.clone());
        TyCheckErrors::from(TyCheckError::type_mismatch_error(
            self.cfg.input.clone(),
            line!() as usize,
            loc,
            self.caused_by(),
            &name,
            None,
            &mono("Callable"),
            &other,
            self.get_candidates(&other),
            hint,
        ))
    }

    /// if `obj` has `__call__` method, then the return value is `Some(call_instance)`
    ///
    /// e.g.
    /// ```python
    /// substitute_call(instance: ((?T, ?U) -> ?T), [Int, Str], []) => instance: (Int, Str) -> Int
    /// substitute_call(instance: ((?T, Int) -> ?T), [Int, Nat], []) => instance: (Int, Int) -> Str
    /// substitute_call(instance: ((?M(: Nat)..?N(: Nat)) -> ?M+?N), [1..2], []) => instance: (1..2) -> {3}
    /// substitute_call(instance: ((?L(: Add(?R, ?O)), ?R) -> ?O), [1, 2], []) => instance: (Nat, Nat) -> Nat
    /// substitute_call(instance: ((Failure, ?T) -> ?T), [Int, Int]) => instance: (Failure, Int) -> Int
    /// substitute_call(instance: (|T|T -> T, [1]) => Err(...) # instance must be instantiated
    /// substitute_call(instance: (|T|T -> T and (Int, Int) -> Int, [1]) => instance(Coerced): Int -> Int
    /// ↓ don't substitute `Int` to `self`
    /// substitute_call(obj: Int, instance: ((self: Int, other: Int) -> Int), [1, 2]) => instance: (Int, Int) -> Int
    /// ```
    #[allow(clippy::too_many_arguments)]
    fn substitute_call(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        instance: &Type,
        pos_args: &[hir::PosArg],
        kw_args: &[hir::KwArg],
        (var_args, kw_var_args): (Option<&hir::PosArg>, Option<&hir::PosArg>),
        namespace: &Context,
    ) -> TyCheckResult<SubstituteResult> {
        match instance {
            Type::FreeVar(fv) if fv.is_linked() => self.substitute_call(
                obj,
                attr_name,
                &fv.unwrap_linked(),
                pos_args,
                kw_args,
                (var_args, kw_var_args),
                namespace,
            ),
            Type::FreeVar(fv) => {
                if let Some(sub) = fv.get_sub() {
                    fv.dummy_link();
                    let subtype_of = self.subtype_of(&sub, &mono("GenericCallable"));
                    fv.undo();
                    if !subtype_of {
                        return Err(self.not_callable_error(obj, attr_name, instance, None));
                    }
                    if sub != Never {
                        let hash = get_hash(instance);
                        instance.destructive_coerce();
                        if instance.is_quantified_subr() {
                            let instance = self.instantiate(instance.clone(), obj)?;
                            self.substitute_call(
                                obj,
                                attr_name,
                                &instance,
                                pos_args,
                                kw_args,
                                (var_args, kw_var_args),
                                namespace,
                            )?;
                            return Ok(SubstituteResult::Coerced(instance));
                        } else if get_hash(instance) != hash {
                            return self.substitute_call(
                                obj,
                                attr_name,
                                instance,
                                pos_args,
                                kw_args,
                                (var_args, kw_var_args),
                                namespace,
                            );
                        }
                    }
                }
                if let Some(attr_name) = attr_name {
                    feature_error!(
                        TyCheckErrors,
                        TyCheckError,
                        self,
                        attr_name.loc(),
                        "substitute_call for methods/type-var"
                    )
                } else {
                    let is_procedural = obj
                        .show_acc()
                        .map(|acc| acc.ends_with('!'))
                        .unwrap_or(false);
                    let kind = if is_procedural {
                        SubrKind::Proc
                    } else {
                        SubrKind::Func
                    };
                    let ret_t = free_var(self.level, Constraint::new_type_of(Type));
                    let non_default_params = pos_args.iter().map(|a| anon(a.expr.t())).collect();
                    let subr_t = subr_t(kind, non_default_params, None, vec![], None, ret_t);
                    self.occur(&subr_t, instance, obj)?;
                    instance.destructive_link(&subr_t);
                    Ok(SubstituteResult::Ok)
                }
            }
            Type::Refinement(refine) => self.substitute_call(
                obj,
                attr_name,
                &refine.t,
                pos_args,
                kw_args,
                (var_args, kw_var_args),
                namespace,
            ),
            // instance must be instantiated
            Type::Quantified(_) => unreachable_error!(TyCheckErrors, TyCheckError, self),
            Type::Subr(subr) => {
                let res = self.substitute_subr_call(
                    obj,
                    attr_name,
                    subr,
                    pos_args,
                    kw_args,
                    (var_args, kw_var_args),
                );
                // TODO: change polymorphic type syntax
                if res.is_err() && subr.return_t.is_class_type() {
                    self.substitute_dunder_call(
                        obj,
                        attr_name,
                        instance,
                        pos_args,
                        kw_args,
                        (var_args, kw_var_args),
                        namespace,
                    )
                    .or(res)
                } else {
                    res
                }
            }
            Type::And(_, _) => {
                let resolved = self.resolve_overload(
                    obj,
                    instance.clone(),
                    pos_args,
                    kw_args,
                    (var_args, kw_var_args),
                    attr_name,
                    &obj,
                )?;
                let instance = self.instantiate(resolved, obj)?;
                self.substitute_call(
                    obj,
                    attr_name,
                    &instance,
                    pos_args,
                    kw_args,
                    (var_args, kw_var_args),
                    namespace,
                )
                .map(|res| {
                    if let SubstituteResult::Ok = res {
                        SubstituteResult::Coerced(instance)
                    } else {
                        res
                    }
                })
            }
            Type::Failure | Type::Never | Type::Obj => Ok(SubstituteResult::Ok),
            _ => self.substitute_dunder_call(
                obj,
                attr_name,
                instance,
                pos_args,
                kw_args,
                (var_args, kw_var_args),
                namespace,
            ),
        }
    }

    fn substitute_subr_call(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        subr: &SubrType,
        pos_args: &[hir::PosArg],
        kw_args: &[hir::KwArg],
        (var_args, kw_var_args): (Option<&hir::PosArg>, Option<&hir::PosArg>),
    ) -> TyCheckResult<SubstituteResult> {
        let mut errs = TyCheckErrors::empty();
        // method: obj: 1, subr: (self: Int, other: Int) -> Int
        // non-method: obj: Int, subr: (self: Int, other: Int) -> Int
        // FIXME: staticmethod
        // `P.foo(1)`: a patch, like a class (`Int.abs(-1)`), is the namespace
        // the method is taken from, not the receiver
        // `f(1)` after `f = P.foo`: `obj` is the function, not a receiver. It is one if it is
        // called by its `__call__`.
        let is_method_call = subr.self_t().is_some()
            && match attr_name {
                Some(attr) => !obj.ref_t().is_namespace_of(attr.inspect()),
                None => !obj.ref_t().is_subr(),
            };
        let callee = if let Some(ident) = attr_name {
            if is_method_call {
                obj.clone()
            } else {
                let attr = hir::Attribute::new(obj.clone(), hir::Identifier::bare(ident.clone()));
                hir::Expr::Accessor(hir::Accessor::Attr(attr))
            }
        } else {
            obj.clone()
        };
        let params_len = if is_method_call {
            subr.non_default_params.len().saturating_sub(1) + subr.default_params.len()
        } else {
            subr.non_default_params.len() + subr.default_params.len()
        };
        let there_var = var_args.is_some() || kw_var_args.is_some();
        if (params_len < pos_args.len()
            || params_len < pos_args.len() + kw_args.len()
            // if there are extra *args or **kwargs
            || (params_len == pos_args.len() + kw_args.len() && there_var))
            && subr.is_no_var()
        {
            return Err(self.gen_too_many_args_error(
                &callee,
                attr_name,
                subr,
                is_method_call,
                pos_args,
                kw_args,
            ));
        }
        let mut passed_params = set! {};
        let non_default_params = if is_method_call {
            let mut non_default_params = subr.non_default_params.iter();
            let self_pt = non_default_params.next().unwrap();
            if let Err(mut es) = self.self_unify(
                obj.ref_t(),
                self_pt.typ(),
                &Type::Subr(subr.clone()),
                obj,
                self_pt.name(),
            ) {
                errs.append(&mut es);
            }
            passed_params.insert("self".into());
            non_default_params
        } else {
            subr.non_default_params.iter()
        };
        let non_default_params_len = non_default_params.len();
        if pos_args.len() >= non_default_params_len {
            let (non_default_args, var_args) = pos_args.split_at(non_default_params_len);
            let mut args = non_default_args
                .iter()
                .zip(non_default_params)
                .enumerate()
                .collect::<Vec<_>>();
            // TODO: remove `obj.local_name() != Some("__contains__")`
            if obj.local_name() != Some("__contains__") && !subr.essential_qnames().is_empty() {
                args.sort_by(|(_, (l, _)), (_, (r, _))| {
                    l.expr.complexity().cmp(&r.expr.complexity())
                });
            }
            for (i, (nd_arg, nd_param)) in args {
                if let Err(mut es) = self.substitute_pos_arg(
                    &callee,
                    attr_name,
                    &nd_arg.expr,
                    i + 1,
                    nd_param,
                    &mut passed_params,
                ) {
                    errs.append(&mut es);
                }
            }
            let mut nth = 1 + non_default_params_len;
            let keyword_only = subr
                .var_params
                .as_ref()
                .is_some_and(|pt| pt.name().is_none() && pt.typ() == &Never);
            // `*`: it takes no argument, so `expected: Never` would be beside the point
            let extra_arg = var_args
                .iter()
                .find(|arg| keyword_only && !self.subtype_of(arg.expr.ref_t(), &Never));
            if let Some(extra_arg) = extra_arg {
                errs.push(TyCheckError::too_many_pos_args_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    extra_arg.loc(),
                    &callee_name(&callee, attr_name),
                    self.caused_by(),
                    non_default_params_len,
                    pos_args.len(),
                ));
            } else if let Some(var_param) = subr.var_params.as_ref() {
                for var_arg in var_args.iter() {
                    if let Err(mut es) =
                        self.substitute_var_arg(&callee, attr_name, &var_arg.expr, nth, var_param)
                    {
                        errs.append(&mut es);
                    }
                    nth += 1;
                }
            } else {
                for (arg, pt) in var_args.iter().zip(subr.default_params.iter()) {
                    if let Err(mut es) = self.substitute_pos_arg(
                        &callee,
                        attr_name,
                        &arg.expr,
                        nth,
                        pt,
                        &mut passed_params,
                    ) {
                        errs.append(&mut es);
                    }
                    nth += 1;
                }
            }
            for kw_arg in kw_args.iter() {
                if let Err(mut es) = self.substitute_kw_arg(
                    &callee,
                    attr_name,
                    kw_arg,
                    nth,
                    subr,
                    &mut passed_params,
                ) {
                    errs.append(&mut es);
                }
                nth += 1;
            }
            for not_passed in subr
                .default_params
                .iter()
                .filter(|pt| pt.name().is_some_and(|name| !passed_params.contains(name)))
            {
                if let ParamTy::KwWithDefault { ty, default, .. } = &not_passed
                    && let Err(mut es) = self.sub_unify(default, ty, obj, not_passed.name())
                {
                    errs.append(&mut es);
                }
            }
        } else {
            let mut nth = 1;
            // pos_args.len() < non_default_params_len
            // don't use `zip`
            let mut params = non_default_params.chain(subr.default_params.iter());
            for pos_arg in pos_args.iter() {
                if let Err(mut es) = self.substitute_pos_arg(
                    &callee,
                    attr_name,
                    &pos_arg.expr,
                    nth,
                    params.next().unwrap(),
                    &mut passed_params,
                ) {
                    errs.append(&mut es);
                }
                nth += 1;
            }
            for kw_arg in kw_args.iter() {
                if let Err(mut es) = self.substitute_kw_arg(
                    &callee,
                    attr_name,
                    kw_arg,
                    nth,
                    subr,
                    &mut passed_params,
                ) {
                    errs.append(&mut es);
                }
                nth += 1;
            }
            let missing_params = subr
                .non_default_params
                .iter()
                .enumerate()
                .filter(|(_, pt)| pt.name().is_none_or(|name| !passed_params.contains(name)))
                .map(|(i, pt)| {
                    let n = if is_method_call { i } else { i + 1 };
                    let nth = switch_lang!(
                        "japanese" => format!("({n}番目の引数)"),
                        "simplified_chinese" => format!("(第{n}个参数)"),
                        "traditional_chinese" => format!("(第{n}個參數)"),
                        "english" => format!("({} param)", ordinal_num(n)),
                    );
                    pt.name()
                        .map_or(nth.clone(), |name| format!("{name} {nth}"))
                        .into()
                })
                .collect::<Vec<_>>();
            if let Some(var_args) = var_args
                && !self.subtype_of(
                    var_args.expr.ref_t(),
                    &poly("Iterable", vec![TyParam::t(Obj)]),
                )
            {
                let err = TyCheckError::type_mismatch_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    var_args.loc(),
                    self.caused_by(),
                    "_",
                    None,
                    &poly("Iterable", vec![TyParam::t(Obj)]),
                    var_args.expr.ref_t(),
                    None,
                    None,
                );
                errs.push(err);
            }
            if let Some(kw_var_args) = kw_var_args
                && !self.subtype_of(
                    kw_var_args.expr.ref_t(),
                    &poly("Mapping", vec![TyParam::t(Obj), TyParam::t(Obj)]),
                )
            {
                let err = TyCheckError::type_mismatch_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    kw_var_args.loc(),
                    self.caused_by(),
                    "_",
                    None,
                    &poly("Mapping", vec![TyParam::t(Obj), TyParam::t(Obj)]),
                    kw_var_args.expr.ref_t(),
                    None,
                    None,
                );
                errs.push(err);
            }
            if missing_params.is_empty() && (var_args.is_some() || kw_var_args.is_some()) {
                let name = callee_name(&callee, attr_name);
                let err = TyCheckError::too_many_args_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    callee.loc(),
                    &name,
                    self.caused_by(),
                    params_len,
                    pos_args.len(),
                    kw_args.len(),
                );
                return Err(TyCheckErrors::from(self.with_signature(err, &name, subr)));
            }
            if !missing_params.is_empty() && var_args.is_none() && kw_var_args.is_none() {
                let name = callee_name(&callee, attr_name);
                let err = TyCheckError::args_missing_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    callee.loc(),
                    &name,
                    self.caused_by(),
                    missing_params,
                );
                return Err(TyCheckErrors::from(self.with_signature(err, &name, subr)));
            }
        }
        if errs.is_empty() {
            /*if subr.has_qvar() {
                panic!("{subr} has qvar");
            }*/
            Ok(SubstituteResult::Ok)
        } else {
            Err(errs)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn substitute_dunder_call(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        instance: &Type,
        pos_args: &[hir::PosArg],
        kw_args: &[hir::KwArg],
        (var_args, kw_var_args): (Option<&hir::PosArg>, Option<&hir::PosArg>),
        namespace: &Context,
    ) -> TyCheckResult<SubstituteResult> {
        let ctxs = self
            .get_singular_ctxs_by_hir_expr(obj, self)
            .ok()
            .unwrap_or_default();
        let one = attr_name
            .as_ref()
            .map(|attr| {
                ctxs.iter()
                    .flat_map(|ctx| {
                        ctx.get_singular_ctxs_by_ident(attr, self)
                            .ok()
                            .unwrap_or_default()
                    })
                    .collect()
            })
            .unwrap_or(ctxs);
        let two = obj
            .qual_name()
            .map(|name| {
                self.get_same_name_context(&name)
                    .map_or(vec![], |ctx| vec![ctx])
            })
            .unwrap_or_default();
        let three = self
            .get_nominal_super_type_ctxs(instance)
            .unwrap_or_default()
            .into_iter()
            .map(|ctx| &ctx.ctx);
        let fallbacks = one.into_iter().chain(two).chain(three);
        for typ_ctx in fallbacks {
            // staticmethod __call__
            if instance.is_type() {
                if let Some(call_vi) =
                    typ_ctx.get_current_scope_var(&VarName::from_static("__call__"))
                {
                    if ERG_MODE && call_vi.vis.is_private() {
                        self.validate_visibility(
                            &Identifier::private_with_loc("__call__".into(), obj.loc()),
                            call_vi,
                            &self.cfg.input,
                            namespace,
                        )?;
                    }
                    let call_instance = self.instantiate_def_type(&call_vi.t)?;
                    if !call_instance.contains_intersec(instance) {
                        let instance = match self.substitute_call(
                            obj,
                            attr_name,
                            &call_instance,
                            pos_args,
                            kw_args,
                            (var_args, kw_var_args),
                            namespace,
                        )? {
                            SubstituteResult::__Call__(instance)
                            | SubstituteResult::Coerced(instance) => instance,
                            SubstituteResult::Ok => call_instance,
                        };
                        debug_assert!(!instance.is_intersection_type());
                        return Ok(SubstituteResult::__Call__(instance));
                    }
                }
            // instance method __call__
            } else if let Some(call_vi) = typ_ctx
                .get_method_context_of(&mono("GenericCallable"))
                .and_then(|method_ctx| {
                    method_ctx.get_current_scope_var(&VarName::from_static("__call__"))
                })
            {
                let call_instance = self.instantiate_def_type(&call_vi.t)?;
                if !call_instance.contains_intersec(instance) {
                    let instance = match self.substitute_call(
                        obj,
                        attr_name,
                        &call_instance,
                        pos_args,
                        kw_args,
                        (var_args, kw_var_args),
                        namespace,
                    )? {
                        SubstituteResult::__Call__(instance)
                        | SubstituteResult::Coerced(instance) => instance,
                        SubstituteResult::Ok => call_instance,
                    };
                    return Ok(SubstituteResult::__Call__(instance));
                }
            }
        }
        let hint = if self.subtype_of(instance, &ClassType) {
            let acc = attr_name.as_ref().map_or(obj.to_string_notype(), |attr| {
                obj.to_string_notype() + &attr.to_string()
            });
            Some(switch_lang! {
                "japanese" => format!("インスタンスを生成したい場合は、{acc}.newを使用してください"),
                "simplified_chinese" => format!("如果要生成实例，请使用 {acc}.new"),
                "traditional_chinese" => format!("如果要生成實例，請使用 {acc}.new"),
                "english" => format!("If you want to generate an instance, use {acc}.new"),
            })
        } else {
            None
        };
        Err(self.not_callable_error(obj, attr_name, instance, hint))
    }

    /// Puts the signature of the callee under the pointer of an error about the number
    /// of arguments: what it takes is the first thing to look up.
    fn with_signature(&self, mut err: TyCheckError, name: &str, subr: &SubrType) -> TyCheckError {
        let sig = self.readable_type(Type::Subr(subr.clone())).into_readable();
        err.core.push_note(format!("{name}: {}", signature(&sig)));
        err
    }

    fn gen_too_many_args_error(
        &self,
        callee: &hir::Expr,
        attr_name: &Option<Identifier>,
        subr_ty: &SubrType,
        is_method: bool,
        pos_args: &[hir::PosArg],
        kw_args: &[hir::KwArg],
    ) -> TyCheckErrors {
        let mut unknown_args = vec![];
        let mut passed_args: Vec<&hir::KwArg> = vec![];
        let mut duplicated_args = vec![];
        for kw_arg in kw_args.iter() {
            if subr_ty
                .non_default_params
                .iter()
                .all(|pt| pt.name() != Some(kw_arg.keyword.inspect()))
                && subr_ty
                    .var_params
                    .as_ref()
                    .map(|pt| pt.name() != Some(kw_arg.keyword.inspect()))
                    .unwrap_or(true)
                && subr_ty
                    .default_params
                    .iter()
                    .all(|pt| pt.name() != Some(kw_arg.keyword.inspect()))
            {
                unknown_args.push(kw_arg);
            }
            if passed_args.iter().any(|a| a.keyword == kw_arg.keyword) {
                duplicated_args.push(kw_arg);
            } else {
                passed_args.push(kw_arg);
            }
        }
        if unknown_args.is_empty() && duplicated_args.is_empty() {
            let params_len = if is_method {
                subr_ty.non_default_params.len().saturating_sub(1) + subr_ty.default_params.len()
            } else {
                subr_ty.non_default_params.len() + subr_ty.default_params.len()
            };
            let name = callee_name(callee, attr_name);
            let err = TyCheckError::too_many_args_error(
                self.cfg.input.clone(),
                line!() as usize,
                callee.loc(),
                &name,
                self.caused_by(),
                params_len,
                pos_args.len(),
                kw_args.len(),
            );
            TyCheckErrors::from(self.with_signature(err, &name, subr_ty))
        } else {
            let unknown_arg_errors = unknown_args.into_iter().map(|arg| {
                let similar =
                    levenshtein::get_similar_name(subr_ty.param_names(), arg.keyword.inspect());
                TyCheckError::unexpected_kw_arg_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    arg.loc(),
                    &callee_name(callee, attr_name),
                    self.caused_by(),
                    arg.keyword.inspect(),
                    similar,
                )
            });
            let duplicated_arg_errors = duplicated_args.into_iter().map(|arg| {
                TyCheckError::multiple_args_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    arg.loc(),
                    &callee_name(callee, attr_name),
                    self.caused_by(),
                    arg.keyword.inspect(),
                )
            });
            unknown_arg_errors.chain(duplicated_arg_errors).collect()
        }
    }

    /// `{T}` if `expr` is a type variable `T`: as a variable it is just a `Type`,
    /// which does not say what `It(T)` is.
    fn type_var_singleton(&self, expr: &hir::Expr) -> Option<Type> {
        let hir::Expr::Accessor(hir::Accessor::Ident(ident)) = expr else {
            return None;
        };
        if ident.ref_t() != &Type::Type {
            return None;
        }
        let ValueObj::Type(t) = self.get_value_from_tv_cache(&ident.raw)? else {
            return None;
        };
        Some(crate::ty::constructors::tp_enum(
            Type::Type,
            set! { TyParam::t(t.typ().clone()) },
        ))
    }

    fn substitute_pos_arg(
        &self,
        callee: &hir::Expr,
        attr_name: &Option<Identifier>,
        arg: &hir::Expr,
        nth: usize,
        param: &ParamTy,
        passed_params: &mut Set<Str>,
    ) -> TyCheckResult<()> {
        let ty_var_t = self.type_var_singleton(arg);
        let arg_t = ty_var_t.as_ref().unwrap_or(arg.ref_t());
        let param_t = param.typ();
        if let Some(name) = param.name() {
            if passed_params.contains(name) {
                return Err(TyCheckErrors::from(TyCheckError::multiple_args_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    callee.loc(),
                    &callee_name(callee, attr_name),
                    self.caused_by(),
                    name,
                )));
            } else {
                passed_params.insert(name.clone());
            }
        } else {
            passed_params.insert(Str::from(format!("({} param)", ordinal_num(nth))));
        }
        self.sub_unify_with_coercion(arg_t, param_t, arg, param.name())
            .map_err(|errs| {
                log!(err "semi-unification failed with {callee}\n{arg_t} !<: {param_t}");
                let name = callee_name(callee, attr_name);
                let name = param_name(name, param.name().map(|s| &s[..]));
                let mut hint = self.get_call_type_mismatch_hint(
                    callee.ref_t(),
                    attr_name.as_ref().map(|i| &i.inspect()[..]),
                    nth,
                    param_t,
                    arg_t,
                );
                let param_t = self.readable_type(param_t.clone());
                let arg_t = self.readable_type(arg_t.clone());
                TyCheckErrors::new(
                    errs.into_iter()
                        .map(|e| {
                            log!("err: {e}");
                            TyCheckError::type_mismatch_error(
                                self.cfg.input.clone(),
                                line!() as usize,
                                e.core.loc,
                                e.caused_by,
                                &name[..],
                                Some(nth),
                                &param_t,
                                &arg_t,
                                self.get_candidates(&arg_t),
                                std::mem::take(&mut hint),
                            )
                        })
                        .collect(),
                )
            })?;
        self.check_mut_arg(callee, attr_name, arg, nth, param)
    }

    /// An argument whose type is wider than the parameter allows is fine to read, but
    /// not to write: it has to be of the same type if it is borrowed (`ref! x: T`).
    /// One that is moved can be widened, since nobody is left who sees the old type.
    fn check_mut_arg(
        &self,
        callee: &hir::Expr,
        attr_name: &Option<Identifier>,
        arg: &hir::Expr,
        nth: usize,
        param: &ParamTy,
    ) -> TyCheckResult<()> {
        let param_t = param.typ();
        let compatible = if matches!(param_t, Type::RefMut { .. }) {
            self.can_borrow_mut_as(param_t, arg.ref_t())
        } else if let Some(params_t) = Self::control_block_t(callee, attr_name, arg) {
            self.can_enter_block(param_t, params_t)
        } else {
            self.can_move_as(param_t, arg)
        };
        if compatible {
            return self.pin_mut_content(param_t, arg.ref_t(), arg);
        }
        let name = if let Some(attr) = attr_name {
            format!("{callee}{attr}")
        } else {
            callee.show_acc().unwrap_or_default()
        };
        let name = name + "::" + param.name().map(|s| readable_name(&s[..])).unwrap_or("");
        Err(TyCheckErrors::from(self.mut_widening_error(
            &name,
            Some(nth),
            param_t,
            arg,
        )))
    }

    /// The type of `arg` if it is a block of a control structure (`for! xs, x => ...`)
    fn control_block_t<'a>(
        callee: &hir::Expr,
        attr_name: &Option<Identifier>,
        arg: &'a hir::Expr,
    ) -> Option<&'a SubrType> {
        let is_control = attr_name.is_none()
            && callee
                .show_acc()
                .is_some_and(|acc| ControlKind::try_from(&acc[..]).is_ok());
        let is_block = is_control && matches!(arg, hir::Expr::Lambda(_));
        <&SubrType>::try_from(arg.ref_t()).ok().filter(|_| is_block)
    }

    /// Can the parameters of a block see what the control structure gives them as they are
    /// declared? The block is not called, so nothing is converted, and what `for!` gives is
    /// still in the collection. An arm of a `match` gets only what is of its type.
    fn can_enter_block(&self, expected: &Type, block: &SubrType) -> bool {
        let Ok(expected) = <&SubrType>::try_from(expected) else {
            return true;
        };
        self.can_pass_mut_params(expected, block, |taken, given| {
            let types = given
                .union_types()
                .unwrap_or_else(|| set! { given.clone() });
            types
                .iter()
                .filter(|t| self.supertype_of(taken, t))
                .all(|t| self.can_borrow_mut_as(taken, t))
        })
    }

    /// `c = Cell!(1)` is a `Cell!(?T(:> {1}))`: what it holds is still open. Once it was
    /// borrowed as a `Cell!(Obj)` anything may be in it, so `?T` has to be an `Obj` from
    /// then on, and not something `c.get()` can be read as a `Nat` from.
    fn pin_mut_content(&self, sup: &Type, sub: &Type, loc: &impl Locational) -> TyCheckResult<()> {
        let sup = match sup {
            Type::RefMut { before, .. } => before.as_ref(),
            Type::Ref(_) => return Ok(()),
            _ => sup,
        };
        if sup.qual_name() != sub.qual_name() {
            return Ok(());
        }
        // the keys and the values of a dict are parameters as well
        let contents = |t: &Type| -> Vec<TyParam> {
            t.typarams()
                .into_iter()
                .flat_map(|tp| {
                    match erg_common::dict::Dict::<TyParam, TyParam>::try_from(tp.clone()) {
                        Ok(kv) if kv.len() == 1 => {
                            kv.into_iter().flat_map(|(k, v)| [k, v]).collect()
                        }
                        _ => vec![tp],
                    }
                })
                .collect()
        };
        for (l, r) in contents(sup).iter().zip(contents(sub).iter()) {
            let (Ok(l), Ok(r)) = (<&Type>::try_from(l), <&Type>::try_from(r)) else {
                continue;
            };
            if !sup.is_mut_type() {
                self.pin_mut_content(l, r, loc)?;
            } else if r.is_unbound_var() && !l.is_unbound_var() {
                self.sub_unify(l, r, loc, None)?;
            }
        }
        Ok(())
    }

    pub(crate) fn mut_widening_error(
        &self,
        name: &str,
        nth: Option<usize>,
        expected: &Type,
        found: &hir::Expr,
    ) -> TyCheckError {
        let hint = switch_lang! {
            "japanese" => "可変オブジェクトは、他から参照されている間は別の型として扱えません（書き込みで元の型が壊れるため）。コピーを渡すか、型を一致させてください",
            "simplified_chinese" => "可变对象在仍被其他地方引用时不能视为另一种类型（写入会破坏原来的类型）。请传递副本，或使类型一致",
            "traditional_chinese" => "可變物件在仍被其他地方引用時不能視為另一種型別（寫入會破壞原來的型別）。請傳遞副本，或使型別一致",
            "english" => "a mutable object cannot be viewed as another type while it is still referred to elsewhere, since writing to it could break its original type. Pass a copy, or make the types match",
        };
        let expected = self.readable_type(expected.clone());
        let found_t = self.readable_type(found.t());
        TyCheckError::type_mismatch_error(
            self.cfg.input.clone(),
            line!() as usize,
            found.loc(),
            self.caused_by(),
            name,
            nth,
            &expected,
            &found_t,
            None,
            Some(hint.to_string()),
        )
    }

    /// Can `expr` be given away as a `sup`? Supposes that `sup` is a supertype.
    ///
    /// A mutable variable is moved, which the ownership checker sees to. It does not
    /// track what is taken out of an object (`p.x`, `xs[0]`), nor an immutable object
    /// with a mutable one inside, so the original stays reachable and these are the
    /// same as borrowed.
    pub(crate) fn can_move_as(&self, sup: &Type, expr: &hir::Expr) -> bool {
        if let Some(values) = hir::branch_values(expr) {
            return values.into_iter().all(|value| self.can_move_as(sup, value));
        }
        // a function is not changed by the conversion, so it does not matter who has it
        if hir::sole_subr(sup).is_some() && <&SubrType>::try_from(expr.ref_t()).is_ok() {
            return self.can_convert_moved(sup, expr.ref_t());
        }
        match expr {
            // what a subroutine takes from outside is still there when it returns
            hir::Expr::Accessor(hir::Accessor::Ident(ident)) if self.is_from_outside(ident) => {
                self.can_borrow_mut_as(sup, expr.ref_t())
            }
            // borrowed from the caller (`ref! x`)
            _ if matches!(expr.ref_t(), Type::Ref(_) | Type::RefMut { .. }) => {
                self.can_borrow_mut_as(sup, expr.ref_t())
            }
            hir::Expr::TypeAsc(tasc) if !tasc.spec.kind().is_force_cast() => {
                self.can_move_as(sup, &tasc.expr)
            }
            // made on the spot
            hir::Expr::TypeAsc(_)
            | hir::Expr::List(_)
            | hir::Expr::Tuple(_)
            | hir::Expr::Set(_)
            | hir::Expr::Dict(_)
            | hir::Expr::Record(_) => true,
            hir::Expr::Accessor(hir::Accessor::Attr(_)) => {
                self.can_borrow_mut_as(sup, expr.ref_t())
            }
            hir::Expr::Call(call)
                if call
                    .attr_name
                    .as_ref()
                    .is_some_and(|attr| matches!(&attr.inspect()[..], "__getitem__" | "get")) =>
            {
                self.can_borrow_mut_as(sup, expr.ref_t())
            }
            // One that only may be a cell is moved like a cell if it is converted, which
            // the ownership checker sees to as well. What was made by a call is ours.
            hir::Expr::Accessor(hir::Accessor::Ident(_)) | hir::Expr::Call(_) => {
                expr.ref_t().is_mut_type() || self.can_convert_moved(sup, expr.ref_t())
            }
            _ => expr.ref_t().is_mut_type() || self.can_borrow_mut_as(sup, expr.ref_t()),
        }
    }

    /// Can `hir::MutConversion` make a `sub` that is ours a `sup`? It converts the builtin
    /// cells only. Supposes that `sup :> sub`.
    fn can_convert_moved(&self, sup: &Type, sub: &Type) -> bool {
        if sup.builtin_mut_class_py_name().is_some() {
            return true;
        }
        if let Some(types) = sub.union_types() {
            return types.iter().all(|t| {
                t.builtin_mut_class_py_name().is_some() || self.can_borrow_mut_as(sup, t)
            });
        }
        if sub.builtin_mut_class_py_name().is_some() {
            return true;
        }
        let sup_subr = hir::sole_subr(sup);
        let sup_subr = sup_subr
            .as_ref()
            .and_then(|t| <&SubrType>::try_from(t).ok());
        let Some((l, r)) = sup_subr.zip(<&SubrType>::try_from(sub).ok()) else {
            return self.can_borrow_mut_as(sup, sub);
        };
        self.can_convert_moved(&l.return_t, &r.return_t)
            && self.can_pass_mut_params(l, r, |taken, given| {
                if matches!(taken, Type::Ref(_) | Type::RefMut { .. }) {
                    self.can_borrow_mut_as(taken, given)
                } else {
                    self.can_convert_moved(taken, given)
                }
            })
    }

    /// Whether `ident` is defined outside of the subroutine we are in
    fn is_from_outside(&self, ident: &hir::Identifier) -> bool {
        let Some(subr) = self.current_true_function_ctx() else {
            return false;
        };
        ident
            .vi
            .def_namespace()
            .strip_prefix(&subr.name[..])
            .is_none_or(|rest| !rest.is_empty() && !rest.starts_with("::"))
    }

    fn substitute_var_arg(
        &self,
        callee: &hir::Expr,
        attr_name: &Option<Identifier>,
        arg: &hir::Expr,
        nth: usize,
        param: &ParamTy,
    ) -> TyCheckResult<()> {
        let arg_t = arg.ref_t();
        let param_t = param.typ();
        self.sub_unify_with_coercion(arg_t, param_t, arg, param.name())
            .map_err(|errs| {
                log!(err "semi-unification failed with {callee}\n{arg_t} !<: {param_t}");
                let name = callee_name(callee, attr_name);
                let name = param_name(name, param.name().map(|s| &s[..]));
                let hint = self.get_simple_type_mismatch_hint(param_t, arg_t);
                let param_t = self.readable_type(param_t.clone());
                let arg_t = self.readable_type(arg_t.clone());
                TyCheckErrors::new(
                    errs.into_iter()
                        .map(|e| {
                            TyCheckError::type_mismatch_error(
                                self.cfg.input.clone(),
                                line!() as usize,
                                e.core.loc,
                                e.caused_by,
                                &name[..],
                                Some(nth),
                                &param_t,
                                &arg_t,
                                self.get_candidates(&arg_t),
                                hint.clone(),
                            )
                        })
                        .collect(),
                )
            })?;
        self.check_mut_arg(callee, attr_name, arg, nth, param)
    }

    fn substitute_kw_arg(
        &self,
        callee: &hir::Expr,
        attr_name: &Option<Identifier>,
        arg: &hir::KwArg,
        nth: usize,
        subr_ty: &SubrType,
        passed_params: &mut Set<Str>,
    ) -> TyCheckResult<()> {
        let arg_t = arg.expr.ref_t();
        let kw_name = arg.keyword.inspect();
        if passed_params.contains(&kw_name[..]) {
            return Err(TyCheckErrors::from(TyCheckError::multiple_args_error(
                self.cfg.input.clone(),
                line!() as usize,
                callee.loc(),
                &callee_name(callee, attr_name),
                self.caused_by(),
                arg.keyword.inspect(),
            )));
        }
        if let Some(pt) = subr_ty
            .non_default_params
            .iter()
            .chain(subr_ty.default_params.iter())
            .find(|pt| pt.name().as_ref() == Some(&kw_name))
        {
            let param_t = pt.typ();
            passed_params.insert(kw_name.clone());
            self.sub_unify_with_coercion(arg_t, param_t, arg, Some(kw_name))
                .map_err(|errs| {
                    log!(err "semi-unification failed with {callee}\n{arg_t} !<: {}", pt.typ());
                    let name = callee_name(callee, attr_name);
                    let name = param_name(name, Some(kw_name));
                    let hint = self.get_simple_type_mismatch_hint(param_t, arg_t);
                    let param_t = self.readable_type(param_t.clone());
                    let arg_t = self.readable_type(arg_t.clone());
                    TyCheckErrors::new(
                        errs.into_iter()
                            .map(|e| {
                                TyCheckError::type_mismatch_error(
                                    self.cfg.input.clone(),
                                    line!() as usize,
                                    e.core.loc,
                                    e.caused_by,
                                    &name[..],
                                    Some(nth),
                                    &param_t,
                                    &arg_t,
                                    self.get_candidates(&arg_t),
                                    hint.clone(),
                                )
                            })
                            .collect(),
                    )
                })?;
            self.check_mut_arg(callee, attr_name, &arg.expr, nth, pt)?;
        } else if let Some(kw_var) = subr_ty.kw_var_params.as_deref() {
            self.sub_unify_with_coercion(arg_t, kw_var.typ(), arg, Some(kw_name))?;
            self.check_mut_arg(callee, attr_name, &arg.expr, nth, kw_var)?;
        } else {
            let similar =
                levenshtein::get_similar_name(subr_ty.param_names(), arg.keyword.inspect());
            return Err(TyCheckErrors::from(TyCheckError::unexpected_kw_arg_error(
                self.cfg.input.clone(),
                line!() as usize,
                arg.keyword.loc(),
                &callee_name(callee, attr_name),
                self.caused_by(),
                kw_name,
                similar,
            )));
        }
        Ok(())
    }

    pub(crate) fn get_call_t_without_args(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        input: &Input,
        expected_return: Option<&Type>,
        namespace: &Context,
    ) -> FailableOption<VarInfo> {
        let found = self
            .search_callee_info_without_args(obj, attr_name, input, namespace)
            .map_err(|err| (None, TyCheckErrors::from(err)))?;
        log!(
            "Found:\ncallee: {obj}{}\nfound: {found}",
            fmt_option!(pre ".", attr_name.as_ref().map(|ident| &ident.name))
        );
        let instance = self.instantiate(found.t.clone(), obj).map_err(|errs| {
            (
                (!found.t.is_quantified_subr()).then_some(found.clone()),
                errs,
            )
        })?;
        log!("Instantiated:\ninstance: {instance}");
        debug_assert!(
            !instance.is_quantified_subr(),
            "{instance} is quantified subr"
        );
        log!(info "Substituted:\ninstance: {instance}");
        debug_assert!(
            instance.has_no_qvar() || self.subtype_of(&instance, &Type::Type),
            "{instance} has qvar (obj: {obj}, attr: {}",
            fmt_option!(attr_name)
        );
        if let Some((expected, instance)) = expected_return.zip(instance.return_t()) {
            let _res = self.sub_unify(instance, expected, obj, None);
        }
        let res = VarInfo {
            t: instance,
            ..found
        };
        Ok(res)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_call_t(
        &self,
        obj: &hir::Expr,
        attr_name: &Option<Identifier>,
        pos_args: &mut [hir::PosArg],
        kw_args: &[hir::KwArg],
        (var_args, kw_var_args): (Option<&hir::PosArg>, Option<&hir::PosArg>),
        input: &Input,
        namespace: &Context,
    ) -> FailableOption<VarInfo> {
        if let Some(local) = obj.as_ident()
            && local.vis().is_private()
        {
            match &local.inspect()[..] {
                "match" => {
                    return self.get_match_call_t(SubrKind::Func, pos_args, kw_args);
                }
                "match!" => {
                    return self.get_match_call_t(SubrKind::Proc, pos_args, kw_args);
                }
                _ => {}
            }
        }
        let found = self
            .search_callee_info(
                obj,
                attr_name,
                pos_args,
                kw_args,
                (var_args, kw_var_args),
                input,
                namespace,
            )
            .map_err(|err| (None, TyCheckErrors::from(err)))?;
        log!(
            "Found:\ncallee: {obj}{}\nfound: {found}",
            fmt_option!(pre ".", attr_name.as_ref().map(|ident| &ident.name))
        );
        let instance = self.instantiate(found.t.clone(), obj).map_err(|errs| {
            (
                (!found.t.is_quantified_subr()).then_some(found.clone()),
                errs,
            )
        })?;
        log!(
            "Instantiated:\ninstance: {instance}\npos_args: ({})\nkw_args: ({})",
            fmt_slice(pos_args),
            fmt_slice(kw_args)
        );
        debug_assert!(instance.has_no_qvar(), "{instance} has qvar");
        let instance = match self
            .substitute_call(
                obj,
                attr_name,
                &instance,
                pos_args,
                kw_args,
                (var_args, kw_var_args),
                namespace,
            )
            .or_else(|errs| {
                if let Some(res) = self.widen_call_type(
                    obj,
                    &found.t,
                    attr_name,
                    pos_args,
                    kw_args,
                    (var_args, kw_var_args),
                ) {
                    Ok(res)
                } else {
                    Err(errs)
                }
            })
            .map_err(|errs| {
                (
                    Some(VarInfo {
                        t: instance.clone(),
                        ..found.clone()
                    }),
                    errs,
                )
            })? {
            SubstituteResult::Ok => instance,
            SubstituteResult::__Call__(__call__) => __call__,
            SubstituteResult::Coerced(coerced) => coerced,
        };
        debug_assert!(
            !instance.is_quantified_subr(),
            "{instance} is quantified subr"
        );
        log!(info "Substituted:\ninstance: {instance}");
        debug_assert!(instance.has_no_qvar(), "{instance} has qvar");
        let res = self
            .eval_t_params(instance, self.level, obj)
            .map_err(|(t, errs)| {
                log!(err "failed to eval: {t}");
                (Some(VarInfo { t, ..found.clone() }), errs)
            })?;
        debug_assert!(res.has_no_qvar(), "{res} has qvar");
        log!(info "Params evaluated:\nres: {res}\n");
        let res = VarInfo { t: res, ..found };
        Ok(res)
    }

    // e.g.
    // ```
    // found_t: (Structural({ .__sub__ = (self: L, other: R) -> O }), R) -> O
    // pos_args [100, 1.0]
    // 100: Nat ==> Float
    // => Coerced((Float, Float) -> Float) # not (Nat, Nat) -> Nat
    // ```
    fn widen_call_type(
        &self,
        obj: &hir::Expr,
        found_t: &Type,
        attr_name: &Option<Identifier>,
        pos_args: &mut [hir::PosArg],
        kw_args: &[hir::KwArg],
        (var_args, kw_var_args): (Option<&hir::PosArg>, Option<&hir::PosArg>),
    ) -> Option<SubstituteResult> {
        let found = <&SubrType>::try_from(found_t).ok()?;
        if found.has_type_satisfies(|t| t.is_structural()) {
            let idx_structural = found
                .non_default_params
                .iter()
                .position(|pt| pt.typ().is_structural())?;
            pos_args.get(idx_structural)?;
            let old_type = pos_args[idx_structural].expr.t();
            for sub in self.get_super_classes_or_self(&old_type).skip(1) {
                let Ok(Type::Subr(subr)) = self.instantiate(found_t.clone(), obj) else {
                    return None;
                };
                let pos_arg = pos_args.get_mut(idx_structural)?;
                *pos_arg.expr.ref_mut_t()? = sub.clone();
                let res = self.substitute_subr_call(
                    obj,
                    attr_name,
                    &subr,
                    pos_args,
                    kw_args,
                    (var_args, kw_var_args),
                );
                if res.is_ok() {
                    return Some(SubstituteResult::Coerced(Type::Subr(subr)));
                }
            }
            *pos_args[idx_structural].expr.ref_mut_t()? = old_type;
        }
        None
    }

    pub(crate) fn get_const_local(
        &self,
        name: &Token,
        namespace: &Str,
    ) -> SingleTyCheckResult<ValueObj> {
        if let Some(obj) = self.consts.get(name.inspect()) {
            Ok(obj.clone())
        } else {
            /*if let Some(parent) = self.get_outer().or_else(|| self.get_builtins()) {
                return parent.get_const_local(name, namespace);
            }*/
            Err(TyCheckError::no_var_error(
                self.cfg.input.clone(),
                line!() as usize,
                name.loc(),
                namespace.into(),
                name.inspect(),
                self.get_similar_name(name.inspect()),
            ))
        }
    }

    pub(crate) fn _get_const_attr(
        &self,
        obj: &hir::Expr,
        name: &Token,
        namespace: &Str,
    ) -> SingleTyCheckResult<ValueObj> {
        let self_t = obj.ref_t();
        for ctx in self.get_nominal_super_type_ctxs(self_t).ok_or_else(|| {
            TyCheckError::type_not_found(
                self.cfg.input.clone(),
                line!() as usize,
                obj.loc(),
                self.caused_by(),
                self_t,
            )
        })? {
            if let Ok(t) = ctx.get_const_local(name, namespace) {
                return Ok(t);
            }
        }
        // TODO: dependent type widening
        if let Some(parent) = self.get_outer_scope_or_builtins() {
            parent._get_const_attr(obj, name, namespace)
        } else {
            Err(TyCheckError::no_attr_error(
                self.cfg.input.clone(),
                line!() as usize,
                name.loc(),
                namespace.into(),
                self_t,
                name.inspect(),
                self.get_no_attr_hint(self_t, name.inspect()),
            ))
        }
    }

    pub(crate) fn get_similar_name(&self, name: &str) -> Option<&str> {
        if self.cfg.fast_error_report {
            return None;
        }
        if let Some((_, found)) = self.get_bang_variant(name) {
            return Some(found);
        }
        levenshtein::get_similar_name(
            self.dir().into_iter().map(|(vn, _)| &vn.inspect()[..]),
            name,
        )
    }

    /// `p` for `p!` and the reverse. The edit distance allowed for a name grows with
    /// its length and is zero for a short one, so `p()` for a procedure `p!` would
    /// get no suggestion, and the `!` is the first thing a newcomer leaves out.
    fn get_bang_variant(&self, name: &str) -> Option<(&VarInfo, &str)> {
        let variant = match name.strip_suffix('!') {
            Some(base) => base.to_string(),
            None => format!("{name}!"),
        };
        self.dir()
            .into_iter()
            .find(|(vn, _)| vn.inspect()[..] == variant)
            .map(|(vn, vi)| (vi, &vn.inspect()[..]))
    }

    pub(crate) fn exists_name(&self, name: &str) -> bool {
        self.dir().iter().any(|(vn, _)| vn.inspect() == name)
    }

    pub(crate) fn get_similar_name_and_info(&self, name: &str) -> Option<(&VarInfo, &str)> {
        if self.cfg.fast_error_report {
            return None;
        }
        if let Some(found) = self.get_bang_variant(name) {
            return Some(found);
        }
        levenshtein::get_similar_name_and_some(
            self.dir()
                .into_iter()
                .map(|(vn, vi)| (vi, &vn.inspect()[..])),
            name,
        )
    }

    pub(crate) fn _get_similar_attr_from_singular<'a>(
        &'a self,
        obj: &hir::Expr,
        name: &str,
    ) -> Option<&'a str> {
        if let Ok(ctxs) = self.get_singular_ctxs_by_hir_expr(obj, self) {
            for ctx in ctxs {
                if let Some(name) = ctx.get_similar_name(name) {
                    return Some(name);
                }
            }
        }
        None
    }

    pub(crate) fn get_similar_attr<'a>(&'a self, self_t: &'a Type, name: &str) -> Option<&'a str> {
        if self.cfg.fast_error_report {
            return None;
        }
        for ctx in self.get_nominal_super_type_ctxs(self_t)? {
            if let Some(name) = ctx.get_similar_name(name) {
                return Some(name);
            }
        }
        None
    }

    pub(crate) fn exists_attr<'a>(&'a self, self_t: &'a Type, name: &str) -> bool {
        let Some(ctxs) = self.get_nominal_super_type_ctxs(self_t) else {
            return false;
        };
        for ctx in ctxs {
            if ctx.exists_name(name) {
                return true;
            }
        }
        false
    }

    // Returns what kind of variance the type has for each parameter Type.
    // Invariant for types not specified
    // selfが示す型が、各パラメータTypeに対してどのような変性Varianceを持つかを返す
    // 特に指定されない型に対してはInvariant
    // e.g. K(T, U) = Class(..., Impl: F(T) and Output(U) and Input(T))
    // -> K.variance() == vec![Contravariant, Covariant]
    // TODO: support keyword arguments
    pub(crate) fn type_params_variance(&self) -> Vec<Variance> {
        let match_tp_name = |tp: &TyParam, name: &VarName| -> bool {
            if let Ok(free) = <&FreeTyParam>::try_from(tp) {
                if let Some(prev) = free.get_undoable_root() {
                    return prev.unbound_name().as_ref() == Some(name.inspect());
                }
            } else if let Ok(free) = <&FreeTyVar>::try_from(tp)
                && let Some(prev) = free.get_undoable_root()
            {
                return prev.unbound_name().as_ref() == Some(name.inspect());
            }
            tp.qual_name().as_ref() == Some(name.inspect())
        };
        let in_inout = |t: &Type, name: &VarName| {
            (&t.qual_name()[..] == "Input" || &t.qual_name()[..] == "Output")
                && t.typarams()
                    .first()
                    .map(|inner| match_tp_name(inner, name))
                    .unwrap_or(false)
        };
        self.params
            .iter()
            .map(|(opt_name, _)| {
                if let Some(name) = opt_name {
                    // トレイトの変性を調べるときはsuper_classesも見る必要がある
                    if let Some(variance_trait) = self
                        .super_traits
                        .iter()
                        .chain(self.super_classes.iter())
                        .find(|t| in_inout(t, name))
                    {
                        match &variance_trait.qual_name()[..] {
                            "Output" => Variance::Covariant,
                            "Input" => Variance::Contravariant,
                            _ => unreachable!(),
                        }
                    } else {
                        Variance::Invariant
                    }
                } else {
                    Variance::Invariant
                }
            })
            .collect()
    }

    /// Perform types linearization.
    /// TODO: Current implementation may be very inefficient.
    ///
    /// C3 linearization requires prior knowledge of inter-type dependencies, and cannot be used for Erg structural subtype linearization
    ///
    /// Algorithm:
    /// ```python
    /// [Int, Str, Nat, Never, Obj, Str!, Module]
    /// => [], [Int, Str, Nat, Never, Obj, Str!, Module]
    /// => [[Int]], [Str, Nat, Never, Obj, Str!, Module]
    /// # 1. If related, put them in the same array; if not, put them in different arrays.
    /// => [[Int], [Str]], [Nat, Never, Obj, Str!, Module]
    /// => ...
    /// => [[Int, Nat, Never, Obj]], [Str, Str!], [Module]]
    /// # 2. Then, perform sorting on the arrays
    /// => [[Never, Nat, Int, Obj], [Str!, Str], [Module]]
    /// # 3. Concatenate the arrays
    /// => [Never, Nat, Int, Obj, Str!, Str, Module]
    /// # 4. From the left, "slide" types as far as it can.
    /// => [Never, Nat, Int, Str!, Str, Module, Obj]
    /// ```
    pub fn sort_types<'a>(&self, types: impl Iterator<Item = &'a Type>) -> Vec<&'a Type> {
        let mut buffers: Vec<Vec<&Type>> = vec![];
        for t in types {
            let mut found = false;
            for buf in buffers.iter_mut() {
                if buf.iter().all(|buf_inner| self.related(buf_inner, t)) {
                    found = true;
                    buf.push(t);
                    break;
                }
            }
            if !found {
                buffers.push(vec![t]);
            }
        }
        for buf in buffers.iter_mut() {
            // this unwrap should be safe
            buf.sort_by(|lhs, rhs| self.cmp_t(lhs, rhs).try_into().unwrap());
        }
        let mut concatenated = buffers.into_iter().flatten().collect::<Vec<_>>();
        let mut idx = 0;
        let len = concatenated.len();
        while let Some(maybe_sup) = concatenated.get(idx) {
            if let Some(pos) = concatenated
                .iter()
                .take(len - idx - 1)
                .rposition(|t| self.supertype_of(maybe_sup, t))
            {
                let sup = concatenated.remove(idx);
                concatenated.insert(pos, sup); // not `pos + 1` because the element was removed at idx
            }
            idx += 1;
        }
        concatenated
    }

    /// Returns the smallest type among the iterators of a given type.
    /// If there is no subtype relationship, returns `None`.
    /// ```erg
    /// min_type([Int, Int]) == Int
    /// min_type([Int, Nat]) == Nat
    /// min_type([Int, Str]) == None
    /// min_type([Int, Str, Nat]) == None
    /// ```
    pub fn min_type<'a>(&self, types: impl Iterator<Item = &'a Type>) -> Option<&'a Type> {
        let mut opt_min = None;
        for t in types {
            if let Some(min) = opt_min {
                if self.subtype_of(min, t) {
                    continue;
                } else if self.subtype_of(t, min) {
                    opt_min = Some(t);
                } else {
                    return None;
                }
            } else {
                opt_min = Some(t);
            }
        }
        opt_min
    }

    /// Returns the largest type among the iterators of a given type.
    /// If there is no subtype relationship, returns `None`.
    /// ```erg
    /// max_type([Int, Int]) == Int
    /// max_type([Int, Nat]) == Int
    /// max_type([Int, Str]) == None
    /// max_type([Int, Str, Nat]) == None
    /// ```
    pub fn max_type<'a>(&self, types: impl Iterator<Item = &'a Type>) -> Option<&'a Type> {
        let mut opt_max = None;
        for t in types {
            if let Some(max) = opt_max {
                if self.supertype_of(max, t) {
                    continue;
                } else if self.supertype_of(t, max) {
                    opt_max = Some(t);
                } else {
                    return None;
                }
            } else {
                opt_max = Some(t);
            }
        }
        opt_max
    }

    pub fn min_by_type<T>(&self, types: Vec<(T, Type)>) -> Option<(T, Type)> {
        let mut opt_min = None;
        for (x, t) in types {
            if let Some((_, min)) = opt_min.as_ref() {
                if self.subtype_of(min, &t) {
                    continue;
                } else if self.subtype_of(&t, min) {
                    opt_min = Some((x, t));
                } else {
                    return None;
                }
            } else {
                opt_min = Some((x, t));
            }
        }
        opt_min
    }

    pub fn max_by_type<T>(&self, types: Vec<(T, Type)>) -> Option<(T, Type)> {
        let mut opt_max = None;
        for (x, t) in types {
            if let Some((_, max)) = opt_max.as_ref() {
                if self.supertype_of(max, &t) {
                    continue;
                } else if self.supertype_of(&t, max) {
                    opt_max = Some((x, t));
                } else {
                    return None;
                }
            } else {
                opt_max = Some((x, t));
            }
        }
        opt_max
    }

    /// ```erg
    /// get_nominal_super_type_ctxs(Nat) == [<Nat>, <Int>, <Float>, ..., <Obj>, <Eq>, ...]
    /// # FIXME: ↓ should be [<Type>, <Obj>, <Eq>, ...]
    /// get_nominal_super_type_ctxs({Nat}) == [<Nat>, <Int>, <Float>, ..., <Obj>, <Eq>, ...]
    /// get_nominal_super_type_ctxs(?T(:> Nat, <: Eq)) == == [<Eq>, ...]
    /// ```
    pub fn get_nominal_super_type_ctxs<'a>(&'a self, t: &Type) -> Option<Vec<&'a TypeContext>> {
        match t {
            Type::FreeVar(fv) if fv.is_linked() => {
                self.get_nominal_super_type_ctxs(&fv.unwrap_linked())
            }
            Type::FreeVar(fv) => {
                if let Some(sup) = fv.get_super() {
                    self.get_nominal_super_type_ctxs(&sup)
                } else {
                    self.get_nominal_super_type_ctxs(&Type)
                }
            }
            Type::And(tys, _) => {
                let mut acc = vec![];
                // What is known first: of `?T and Nat` that is `Nat`, and `?T` is an `Obj`
                let (vars, known): (Vec<_>, Vec<_>) = tys.iter().partition(|t| t.is_unbound_var());
                for ctxs in known
                    .into_iter()
                    .chain(vars)
                    .filter_map(|t| self.get_nominal_super_type_ctxs(t))
                {
                    acc.extend(ctxs);
                }
                if acc.is_empty() { None } else { Some(acc) }
            }
            // `{I: ?T and Nat | I >= 2}` is what `i` is below `if! i > 1` in a loop, where
            // the type of `i` is yet to be determined. There is no type of that name
            // and `{I: ?T | I != 1}` below `if! i != 1`, or in the other branch
            Type::Refinement(refine)
                if refine.t.is_intersection_type() || refine.t.is_unbound_var() =>
            {
                self.get_nominal_super_type_ctxs(&refine.t)
            }
            Type::Or(tys) => {
                // `Panic` is uninhabited, so `T or Panic` has whatever `T` has
                let union = tys
                    .iter()
                    .filter(|t| !t.is_panic())
                    .fold(Never, |l, r| self.union(&l, &r.upper_bounded()));
                if union.is_union_type() {
                    self.get_nominal_super_type_ctxs(&Obj)
                } else {
                    self.get_nominal_super_type_ctxs(&union)
                }
            }
            _ => self
                .get_simple_nominal_super_type_ctxs(t)
                .map(|ctxs| ctxs.collect()),
        }
    }

    /// include `t` itself
    fn get_simple_nominal_super_type_ctxs<'a>(
        &'a self,
        t: &Type,
    ) -> Option<impl Iterator<Item = &'a TypeContext>> {
        let ctx = self.get_nominal_type_ctx(t)?;
        let sups = ctx.super_classes.iter().chain(ctx.super_traits.iter());
        let mut sup_ctxs = vec![];
        for sup in sups {
            if let Some(ctx) = self.get_nominal_type_ctx(sup) {
                sup_ctxs.push(ctx);
            } else if DEBUG_MODE {
                todo!("no ctx ({} / {}) for {sup}", self.name, self.kind);
            }
        }
        Some(vec![ctx].into_iter().chain(sup_ctxs))
    }

    pub(crate) fn get_super_traits(&self, typ: &Type) -> Option<impl Iterator<Item = Type>> {
        self.get_nominal_type_ctx(typ)
            .map(|ctx| ctx.super_traits.clone().into_iter())
    }

    /// include `typ` itself.
    /// if `typ` is a refinement type, include the base type (refine.t)
    pub(crate) fn get_super_classes(
        &self,
        typ: &Type,
    ) -> Option<impl Iterator<Item = Type> + Clone> {
        self.get_nominal_type_ctx(typ).map(|ctx| {
            let super_classes = ctx.super_classes.clone();
            let derefined = typ.derefine();
            if typ != &derefined {
                vec![ctx.typ.clone(), derefined]
                    .into_iter()
                    .chain(super_classes)
            } else {
                vec![ctx.typ.clone()].into_iter().chain(super_classes)
            }
        })
    }

    pub(crate) fn get_super_classes_or_self(
        &self,
        typ: &Type,
    ) -> impl Iterator<Item = Type> + Clone {
        self.get_nominal_type_ctx(typ)
            .map(|ctx| {
                let super_classes = ctx.super_classes.clone();
                let derefined = typ.derefine();
                if typ != &derefined {
                    vec![ctx.typ.clone(), derefined]
                        .into_iter()
                        .chain(super_classes)
                } else {
                    vec![ctx.typ.clone()].into_iter().chain(super_classes)
                }
            })
            .unwrap_or(vec![typ.clone()].into_iter().chain(vec![]))
    }

    /// include `typ` itself.
    pub(crate) fn get_super_types(&self, typ: &Type) -> Option<impl Iterator<Item = Type> + Clone> {
        self.get_nominal_type_ctx(typ).map(|ctx| {
            let super_classes = ctx.super_classes.clone();
            let super_traits = ctx.super_traits.clone();
            let derefined = typ.derefine();
            if typ != &derefined {
                vec![ctx.typ.clone(), derefined]
                    .into_iter()
                    .chain(super_classes)
                    .chain(super_traits)
            } else {
                vec![ctx.typ.clone()]
                    .into_iter()
                    .chain(super_classes)
                    .chain(super_traits)
            }
        })
    }

    // TODO: Never
    /// ```erg
    /// get_nominal_type_ctx(Int) == Some(<Int>)
    /// get_nominal_type_ctx({Int}) == Some(<Int>) # FIXME: should be <Type>
    /// get_nominal_type_ctx(Int -> Int) == Some(<FuncMetaType>)
    /// get_nominal_type_ctx({ .x = Int }) == Some(<RecordMetaType>)
    /// get_nominal_type_ctx(?T(<: Int)) == Some(<Int>)
    /// get_nominal_type_ctx(?T(:> Int)) == None # you need to coerce it to Int
    /// get_nominal_type_ctx(T or U) == Some(<Or>)
    /// get_nominal_type_ctx(T and U) == None
    /// ```
    pub fn get_nominal_type_ctx<'a>(&'a self, typ: &Type) -> Option<&'a TypeContext> {
        match typ {
            Type::FreeVar(fv) if fv.is_linked() => {
                if let Some(res) = self.get_nominal_type_ctx(&fv.unwrap_linked()) {
                    return Some(res);
                }
            }
            Type::FreeVar(fv) => {
                let sup = fv.get_super()?;
                if let Some(res) = self.get_nominal_type_ctx(&sup) {
                    return Some(res);
                }
            }
            Type::Refinement(refine) => {
                // FIXME: Not good
                if let Predicate::Equal {
                    rhs: TyParam::Value(ValueObj::Type(typ)),
                    ..
                } = refine.pred.as_ref()
                    && let Some(res) = self.get_nominal_type_ctx(typ.typ())
                {
                    return Some(res);
                }
                if let Some(res) = self.get_nominal_type_ctx(&refine.t) {
                    return Some(res);
                }
            }
            Type::Quantified(quant) => {
                let quant_ctx = self.get_nominal_type_ctx(quant);
                if quant_ctx.is_some_and(|ctx| &ctx.typ.qual_name() == "ProcMetaType") {
                    if let Some(ctx) = self
                        .get_builtins_not_self()
                        .unwrap_or(self)
                        .rec_local_get_mono_type("QuantifiedProcMetaType")
                    {
                        return Some(ctx);
                    }
                } else if quant_ctx.is_some_and(|ctx| &ctx.typ.qual_name() == "FuncMetaType")
                    && let Some(ctx) = self
                        .get_builtins_not_self()
                        .unwrap_or(self)
                        .rec_local_get_mono_type("QuantifiedFuncMetaType")
                {
                    return Some(ctx);
                }
                if let Some(ctx) = self
                    .get_builtins_not_self()
                    .unwrap_or(self)
                    .rec_local_get_mono_type("QuantifiedFunc")
                {
                    return Some(ctx);
                }
            }
            Type::Subr(subr) => match subr.kind {
                SubrKind::Func => {
                    if self.subtype_of(&subr.return_t, &Type)
                        && let Some(ctx) = self
                            .get_builtins_not_self()
                            .unwrap_or(self)
                            .rec_local_get_mono_type("FuncMetaType")
                    {
                        return Some(ctx);
                    }
                    if let Some(ctx) = self
                        .get_builtins_not_self()
                        .unwrap_or(self)
                        .rec_local_get_mono_type("Func")
                    {
                        return Some(ctx);
                    }
                }
                SubrKind::Proc => {
                    if self.subtype_of(&subr.return_t, &Type)
                        && let Some(ctx) = self
                            .get_builtins_not_self()
                            .unwrap_or(self)
                            .rec_local_get_mono_type("ProcMetaType")
                    {
                        return Some(ctx);
                    }
                    if let Some(ctx) = self
                        .get_builtins_not_self()
                        .unwrap_or(self)
                        .rec_local_get_mono_type("Proc")
                    {
                        return Some(ctx);
                    }
                }
            },
            Type::Mono(name) => {
                // First try mono_types, then fall back to poly_types
                // This handles user-defined polymorphic classes where gen_type returns Mono
                // but the class is registered as polymorphic
                if let Some(ctx) = self.get_mono_type(name) {
                    return Some(ctx);
                }
                return self.get_poly_type(name);
            }
            Type::Poly { name, .. } => {
                return self.get_poly_type(name);
            }
            Type::Record(rec) => {
                if rec.values().all(|t| self.subtype_of(t, &Type))
                    && let Some(ctx) = self
                        .get_builtins_not_self()
                        .unwrap_or(self)
                        .rec_local_get_mono_type("RecordMetaType")
                {
                    return Some(ctx);
                }
                return self
                    .get_builtins_not_self()
                    .unwrap_or(self)
                    .rec_local_get_mono_type("Record");
            }
            Type::NamedTuple(_) => {
                return self
                    .get_builtins_not_self()
                    .unwrap_or(self)
                    .rec_local_get_mono_type("GenericNamedTuple");
            }
            Type::Or(_) => {
                if let Some(ctx) = self.get_nominal_type_ctx(&poly("Or", vec![])) {
                    return Some(ctx);
                }
            }
            Type::Guard(_) => {
                return self.get_nominal_type_ctx(&Bool);
            }
            // FIXME: `F()`などの場合、実際は引数が省略されていてもmonomorphicになる
            other if other.is_monomorphic() => {
                if let Some(ctx) = self.rec_local_get_mono_type(&other.local_name()) {
                    return Some(ctx);
                }
            }
            Type::Ref(t) | Type::RefMut { before: t, .. } => {
                if let Some(res) = self.get_nominal_type_ctx(t) {
                    return Some(res);
                }
            }
            Type::Bounded { sup, .. } => {
                if let Some(res) = self.get_nominal_type_ctx(sup) {
                    return Some(res);
                }
            }
            Type::Proj { lhs, rhs } => {
                if let Ok(evaled) = self.eval_proj(*lhs.clone(), rhs.clone(), self.level, &())
                    && typ != &evaled
                {
                    return self.get_nominal_type_ctx(&evaled);
                }
            }
            Type::ProjCall {
                lhs,
                attr_name,
                args,
            } => {
                if let Ok(evaled) = self.eval_proj_call_t(
                    *lhs.clone(),
                    attr_name.clone(),
                    args.clone(),
                    self.level,
                    &(),
                ) && typ != &evaled
                {
                    return self.get_nominal_type_ctx(&evaled);
                }
            }
            other => {
                log!("{other} has no nominal definition");
            }
        }
        None
    }

    /// It is currently not possible to get the type defined in another module
    // TODO: Never
    pub(crate) fn get_mut_nominal_type_ctx<'a>(
        &'a mut self,
        typ: &Type,
    ) -> Option<&'a mut TypeContext> {
        match typ {
            Type::FreeVar(fv) if fv.is_linked() => {
                if let Some(res) = self.get_mut_nominal_type_ctx(&fv.unwrap_linked()) {
                    return Some(res);
                }
            }
            Type::FreeVar(fv) => {
                if let Some(res) = fv
                    .get_super()
                    .and_then(|sup| self.get_mut_nominal_type_ctx(&sup))
                {
                    return Some(res);
                }
            }
            Type::Refinement(refine) => {
                if let Some(res) = self.get_mut_nominal_type_ctx(&refine.t) {
                    return Some(res);
                }
            }
            Type::Quantified(_) => {
                if let Some(res) = self.get_mut_nominal_type_ctx(&mono("QuantifiedFunc")) {
                    return Some(res);
                }
            }
            Type::Mono(_) => {
                if let Some(ctx) = self.rec_get_mut_mono_type(&typ.local_name()) {
                    return Some(ctx);
                }
            }
            Type::Poly { .. } => {
                if let Some(ctx) = self.rec_get_mut_poly_type(&typ.local_name()) {
                    return Some(ctx);
                }
            }
            // FIXME: `F()`などの場合、実際は引数が省略されていてもmonomorphicになる
            other if other.is_monomorphic() => {
                if let Some(ctx) = self.rec_get_mut_mono_type(&other.local_name()) {
                    return Some(ctx);
                }
            }
            Type::Ref(t) | Type::RefMut { before: t, .. } => {
                if let Some(res) = self.get_mut_nominal_type_ctx(t) {
                    return Some(res);
                }
            }
            Type::Bounded { sup, .. } => {
                if let Some(res) = self.get_mut_nominal_type_ctx(sup) {
                    return Some(res);
                }
            }
            Type::Proj { lhs, rhs } => {
                if let Ok(evaled) = self.eval_proj(*lhs.clone(), rhs.clone(), self.level, &())
                    && typ != &evaled
                {
                    return self.get_mut_nominal_type_ctx(&evaled);
                }
            }
            Type::ProjCall {
                lhs,
                attr_name,
                args,
            } => {
                if let Ok(evaled) = self.eval_proj_call_t(
                    *lhs.clone(),
                    attr_name.clone(),
                    args.clone(),
                    self.level,
                    &(),
                ) && typ != &evaled
                {
                    return self.get_mut_nominal_type_ctx(&evaled);
                }
            }
            other => {
                log!("{other} has no nominal definition");
            }
        }
        None
    }

    pub(crate) fn get_trait_impls(&self, trait_: &Type) -> Set<TraitImpl> {
        match trait_ {
            // And(Add, Sub) == intersection({Int <: Add(Int), Bool <: Add(Bool) ...}, {Int <: Sub(Int), ...})
            // == {Int <: Add(Int) and Sub(Int), ...}
            Type::And(tys, _) => {
                let impls = tys
                    .iter()
                    .flat_map(|ty| self.get_trait_impls(ty))
                    .collect::<Set<_>>();
                let bases = impls.iter().map(|ti| &ti.sub_type);
                let mut isec = set! {};
                for base in bases {
                    let base_impls = impls.iter().filter(|ti| ti.sub_type == *base);
                    let sup_trait =
                        base_impls.fold(Obj, |l, r| self.intersection(&l, &r.sup_trait));
                    if sup_trait != Obj {
                        isec.insert(TraitImpl::new(base.clone(), sup_trait, None));
                    }
                }
                isec
            }
            Type::Or(tys) => {
                // FIXME:
                tys.iter()
                    .fold(set! {}, |acc, ty| acc.union(&self.get_trait_impls(ty)))
            }
            _ => self.get_simple_trait_impls(trait_),
        }
    }

    pub(crate) fn get_simple_trait_impls(&self, trait_: &Type) -> Set<TraitImpl> {
        let current = if let Some(impls) = self.trait_impls().get(&trait_.qual_name()) {
            impls.clone()
        } else {
            set! {}
        };
        if let Some(outer) = self.get_outer_scope_or_builtins() {
            current.union(&outer.get_simple_trait_impls(trait_))
        } else {
            current
        }
    }

    /// The glue patches of the modules that are imported here, and of what these
    /// re-export. That a class implements a trait has no name to import it by: it is
    /// true wherever the module that says so is known. A private patch is for its module.
    pub(crate) fn imported_glue_patches(&self) -> Vec<&Context> {
        let mut patches = vec![];
        let mut visited = vec![PathBuf::from(self.module_path())];
        let mut scope = Some(self);
        while let Some(ctx) = scope {
            self.collect_imported_glue_patches(ctx, false, &mut visited, &mut patches);
            scope = ctx.get_outer_scope();
        }
        patches
    }

    fn collect_imported_glue_patches<'a>(
        &'a self,
        ctx: &'a Context,
        public_only: bool,
        visited: &mut Vec<PathBuf>,
        patches: &mut Vec<&'a Context>,
    ) {
        for vi in ctx.locals.values() {
            if !vi.t.is_erg_module() || (public_only && !vi.vis.is_public()) {
                continue;
            }
            let Some(path) = vi.t.module_path().filter(|path| !visited.contains(path)) else {
                continue;
            };
            let module = self.get_mod_with_path(&path);
            visited.push(path);
            let Some(module) = module else {
                continue;
            };
            let glue_patches = module.patches.iter().filter(|(name, patch)| {
                matches!(patch.kind, ContextKind::GluePatch(_))
                    && module
                        .get_current_scope_var(name)
                        .is_some_and(|vi| vi.vis.is_public())
            });
            patches.extend(glue_patches.map(|(_, patch)| patch));
            self.collect_imported_glue_patches(module, true, visited, patches);
        }
    }

    /// The attributes that glue patches of other modules provide for `t`.
    ///
    /// What defines one is a function of a module that may have no name here, so it is
    /// not called as such, but as a member of the trait: `HIRDesugarer` has it looked up
    /// at run time.
    fn find_imported_glue_attrs(
        &self,
        t: &Type,
        attr_name: &Identifier,
        callable_only: bool,
    ) -> Vec<(&Context, VarInfo)> {
        let mut found = vec![];
        for patch in self.imported_glue_patches() {
            let ContextKind::GluePatch(tr_impl) = &patch.kind else {
                continue;
            };
            let Some(vi) = Self::patch_attr(patch, &attr_name.name, callable_only) else {
                continue;
            };
            if self.supertype_of(&tr_impl.sub_type, t) {
                let mut vi = vi.clone();
                vi.ctx = ContextKind::Trait;
                vi.py_name = None;
                vi.vis.def_namespace = tr_impl.sup_trait.qual_name();
                found.push((patch, vi));
            }
        }
        found
    }

    /// The patches whose methods the types have here: those defined in this module, and
    /// those of other modules that have a name in it.
    pub(crate) fn all_patches(&self) -> Vec<&Context> {
        let mut patches = self.defined_patches();
        patches.extend(self.imported_patches().into_iter().map(|(_, patch)| patch));
        patches
    }

    /// The patches of other modules that a variable is a name of: `Rev` after
    /// `{Rev;} = import "pat"` or `Rev = pat.Rev`.
    ///
    /// Glue patches need no name (`imported_glue_patches`).
    pub(crate) fn imported_patches(&self) -> Vec<(&VarName, &Context)> {
        let mut patches = vec![];
        let mut scope = Some(self);
        while let Some(ctx) = scope {
            for (name, val) in ctx.consts.iter() {
                let ValueObj::Type(TypeObj::Builtin {
                    t,
                    meta_t: Type::Patch,
                }) = val
                else {
                    continue;
                };
                let is_defined_here = self
                    .defined_patches()
                    .iter()
                    .any(|p| p.name == t.qual_name());
                if is_defined_here {
                    continue;
                }
                if let Some(patch) = self.get_patch(t)
                    && matches!(patch.kind, ContextKind::Patch(_))
                {
                    patches.push((name, patch));
                }
            }
            scope = ctx.get_outer_scope();
        }
        patches
    }

    /// The patch named `t`, `pat.Rev`
    fn get_patch(&self, t: &Type) -> Option<&Context> {
        let name = t.qual_name();
        self.defined_patches()
            .into_iter()
            .find(|patch| patch.name == name)
            .or_else(|| {
                let module = self.get_namespace(&t.namespace())?;
                module.patches.get(&t.local_name()[..])
            })
    }

    fn defined_patches(&self) -> Vec<&Context> {
        if let Some(outer) = self.get_outer_scope_or_builtins() {
            [outer.defined_patches(), self.patches.values().collect()].concat()
        } else {
            self.patches.values().collect()
        }
    }

    /// get a module by its name in the current scope
    ///
    /// name: Identifier.inspect()
    // FIXME: imported modules can access from any scope with the current implementation
    // 現在の実装だとimportしたモジュールはどこからでも見れる
    pub(crate) fn get_mod(&self, name: &str) -> Option<&Context> {
        if name == "module" && ERG_MODE {
            self.get_module()
        } else if name == "global" {
            self.get_builtins()
        } else {
            let t = self.get_var_info(name).map(|(_, vi)| &vi.t)?;
            self.get_mod_with_t(t)
        }
    }

    pub fn get_mod_with_t(&self, mod_t: &Type) -> Option<&Context> {
        self.get_mod_with_path(&mod_t.module_path()?)
    }

    // rec_get_const_localとは違い、位置情報を持たないしエラーとならない
    pub(crate) fn rec_get_const_obj(&self, name: &str) -> Option<&ValueObj> {
        if name.split('.').count() > 1 {
            let typ = Type::Mono(Str::rc(name));
            let namespace = self.get_namespace(&typ.namespace())?;
            return namespace.rec_get_const_obj(&typ.local_name());
        }
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        if name == "Self"
            && let Some(ty) = self.rec_get_self_t()
        {
            return self.rec_get_const_obj(&ty.local_name());
        }
        if let Some(val) = self.consts.get(name) {
            return Some(val);
        }
        for ctx in self.methods_list.iter() {
            if let Some(val) = ctx.consts.get(name) {
                return Some(val);
            }
        }
        if let Some(outer) = self.get_outer_scope_or_builtins() {
            outer.rec_get_const_obj(name)
        } else {
            None
        }
    }

    pub(crate) fn _rec_get_const_param_defaults(&self, name: &str) -> Option<&Vec<ConstTemplate>> {
        if let Some(impls) = self.const_param_defaults.get(name) {
            Some(impls)
        } else if let Some(outer) = self.get_outer_scope_or_builtins() {
            outer._rec_get_const_param_defaults(name)
        } else {
            None
        }
    }

    // TODO: poly type
    pub(crate) fn rec_get_self_t(&self) -> Option<Type> {
        if let ContextKind::MethodDefs {
            class: Some(class), ..
        } = &self.kind
        {
            // e.g. `Wrapper(T).` => Self == Wrapper(T)
            Some(class.clone())
        } else if self.kind.is_method_def() || self.kind.is_type() {
            // In a polymorphic type definition (e.g. `MyTr|T| = Trait ...`),
            // `Self` refers to the polymorphic form (e.g. `MyTr(T)`)
            if self.kind.is_type()
                && let Some(tv_cache) = &self.tv_cache
            {
                let params = tv_cache.ordered_instances();
                if !params.is_empty() {
                    return Some(poly(self.name.clone(), params));
                }
            }
            Some(mono(self.name.clone()))
        } else if let ContextKind::PatchMethodDefs(t) = &self.kind {
            Some(t.clone())
        } else if let Some(outer) = self.get_outer_scope() {
            outer.rec_get_self_t()
        } else {
            None
        }
    }

    pub(crate) fn gen_type(&self, ident: &ast::Identifier) -> Type {
        let vis = ident.vis.display_as_accessor();
        mono(format!("{}{vis}{}", self.name, ident.inspect()))
    }

    pub(crate) fn get_namespace_path(&self, namespace: &Str) -> Option<PathBuf> {
        if let Some(path) = self
            .shared
            .as_ref()
            .and_then(|shared| shared.names.get_path(namespace))
        {
            return Some(path.to_path_buf());
        }
        // get the true name
        let namespace = if let Some((_, vi)) = self.get_var_info(namespace) {
            if let Some(path) = vi.t.module_path() {
                return Some(path);
            } else {
                namespace.clone()
            }
        } else {
            namespace.clone()
        };
        let mut namespaces = namespace.split_with(&[".", "::"]);
        let mut str_namespace = namespaces.first().map(|n| n.to_string())?;
        namespaces.remove(0);
        while str_namespace.is_empty() || str_namespace.ends_with('.') {
            if namespaces.is_empty() {
                break;
            }
            str_namespace.push('.');
            str_namespace.push_str(namespaces.remove(0));
        }
        let path = Path::new(&str_namespace);
        let mut path = self.cfg.input.resolve_path(path, &self.cfg)?;
        for p in namespaces.into_iter() {
            path = Input::try_push_path(path, Path::new(p)).ok()?;
        }
        Some(path) // NG: path.canonicalize().ok()
    }

    pub(crate) fn get_namespace(&self, namespace: &Str) -> Option<&Context> {
        if &namespace[..] == "global" {
            return self.get_builtins();
        } else if &namespace[..] == "module" || namespace.is_empty() {
            return self.get_module();
        }
        // The main module has no other name. What imports it is checked in the middle of it.
        if &namespace[..] == "<module>" {
            let mut outers = std::iter::successors(Some(self), |ctx| ctx.get_outer());
            return outers.find(|ctx| ctx.kind.is_module() && &ctx.name == namespace);
        }
        self.get_mod_with_path(self.get_namespace_path(namespace)?.as_path())
    }

    /// `deep.C` is in `deep`, but `deeper` and `deep/er` are not
    fn is_in_namespace(&self, namespace: &str) -> bool {
        namespace.is_empty()
            || self
                .name
                .strip_prefix(namespace)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', ':']))
    }

    pub(crate) fn get_mono_type(&self, name: &Str) -> Option<&TypeContext> {
        if let Some(ctx) = self.rec_local_get_mono_type(name) {
            return Some(ctx);
        }
        let typ = Type::Mono(Str::rc(name));
        if self.is_in_namespace(&typ.namespace())
            && let Some(ctx) = self.rec_local_get_mono_type(&typ.local_name())
        {
            return Some(ctx);
        }
        if let Some(ctx) = self.get_namespace(&typ.namespace())
            && let Some(ctx) = ctx.rec_local_get_mono_type(&typ.local_name())
        {
            return Some(ctx);
        }
        None
    }

    /// you should use `get_mono_type` instead of this
    pub(crate) fn rec_local_get_mono_type(&self, name: &str) -> Option<&TypeContext> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        if let Some(ctx) = self.mono_types.get(name) {
            Some(ctx)
        } else if let Some(outer) = self.get_outer_scope_or_builtins() {
            outer.rec_local_get_mono_type(name)
        } else {
            None
        }
    }

    pub(crate) fn rec_local_get_poly_type(&self, name: &str) -> Option<&TypeContext> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        if let Some(ctx) = self.poly_types.get(name) {
            Some(ctx)
        } else if let Some(outer) = self.get_outer_scope_or_builtins() {
            outer.rec_local_get_poly_type(name)
        } else {
            None
        }
    }

    pub(crate) fn get_poly_type(&self, name: &Str) -> Option<&TypeContext> {
        if let Some(ctx) = self.rec_local_get_poly_type(name) {
            return Some(ctx);
        }
        let typ = Type::Mono(Str::rc(name));
        if self.is_in_namespace(&typ.namespace())
            && let Some(ctx) = self.rec_local_get_poly_type(&typ.local_name())
        {
            return Some(ctx);
        }
        if let Some(ctx) = self.get_namespace(&typ.namespace())
            && let Some(ctx) = ctx.rec_local_get_poly_type(&typ.local_name())
        {
            return Some(ctx);
        }
        None
    }

    fn rec_get_mut_mono_type(&mut self, name: &str) -> Option<&mut TypeContext> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        if let Some(ctx) = self.mono_types.get_mut(name) {
            Some(ctx)
        } else if let Some(outer) = self.outer.as_mut() {
            // builtins cannot be got as mutable
            Arc::make_mut(outer).rec_get_mut_mono_type(name)
        } else {
            None
        }
    }

    fn rec_get_mut_poly_type(&mut self, name: &str) -> Option<&mut TypeContext> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        if let Some(ctx) = self.poly_types.get_mut(name) {
            Some(ctx)
        } else if let Some(outer) = self.outer.as_mut() {
            Arc::make_mut(outer).rec_get_mut_poly_type(name)
        } else {
            None
        }
    }

    pub(crate) fn rec_get_mut_type(&mut self, name: &str) -> Option<&mut TypeContext> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        if let Some(ctx) = self.mono_types.get_mut(name) {
            Some(ctx)
        } else if let Some(ctx) = self.poly_types.get_mut(name) {
            Some(ctx)
        } else if let Some(outer) = self.outer.as_mut() {
            Arc::make_mut(outer).rec_get_mut_type(name)
        } else {
            None
        }
    }

    pub fn get_type_ctx(&self, name: &str) -> Option<&TypeContext> {
        if let Some(ctx) = self.rec_local_get_type(name) {
            return Some(ctx);
        }
        let typ = Type::Mono(Str::rc(name));
        if self.is_in_namespace(&typ.namespace())
            && let Some(ctx) = self.rec_local_get_type(&typ.local_name())
        {
            return Some(ctx);
        }
        if let Some(ctx) = self.get_namespace(&typ.namespace())
            && let Some(ctx) = ctx.rec_local_get_type(&typ.local_name())
        {
            return Some(ctx);
        }
        None
    }

    pub fn get_type_info_by_str(&self, name: &str) -> Option<(&VarName, &VarInfo)> {
        self.get_type_ctx(name)
            .and_then(|ctx| self.get_type_info(&ctx.typ))
    }

    /// you should use `get_type` instead of this
    pub(crate) fn rec_local_get_type(&self, name: &str) -> Option<&TypeContext> {
        #[cfg(feature = "py_compat")]
        let name = self.erg_to_py_names.get(name).map_or(name, |s| &s[..]);
        if let Some(ctx) = self.mono_types.get(name) {
            Some(ctx)
        } else if let Some(ctx) = self.poly_types.get(name) {
            Some(ctx)
        } else if let Some(value) = self.consts.get(name) {
            value
                .as_type(self)
                .and_then(|typ_obj| self.get_nominal_type_ctx(typ_obj.typ()))
        } else if let Some(outer) = self.get_outer_scope_or_builtins() {
            outer.rec_local_get_type(name)
        } else {
            None
        }
    }

    pub(crate) fn rec_get_patch(&self, name: &str) -> Option<&Context> {
        if let Some(ctx) = self.patches.get(name) {
            Some(ctx)
        } else if let Some(outer) = self.get_outer_scope_or_builtins() {
            outer.rec_get_patch(name)
        } else {
            None
        }
    }

    pub(crate) fn rec_get_guards(&self) -> Vec<&GuardType> {
        if let Some(outer) = self.get_outer_scope() {
            [self.guards.iter().collect(), outer.rec_get_guards()].concat()
        } else {
            self.guards.iter().collect()
        }
    }

    // TODO: `Override` decorator should also be used
    /// e.g.
    /// ```erg
    /// [Int -> Bool, Float -> Bool] => true
    /// [Int -> Bool, (Float, Str) -> Bool] => false
    /// [Int -> Bool, Int -> Str] => false
    /// [] => true
    /// ```
    fn same_shape<'t>(&self, mut candidates: impl Iterator<Item = &'t Type>) -> bool {
        let Some(first) = candidates.next() else {
            return true;
        };
        for cand in candidates {
            if cand
                .return_t()
                .zip(first.return_t())
                .is_none_or(|(a, b)| a != b)
            {
                return false;
            }
            if cand
                .non_default_params()
                .zip(first.non_default_params())
                .is_none_or(|(a, b)| a.len() != b.len())
            {
                return false;
            }
            if cand.var_params().is_some() != first.var_params().is_some() {
                return false;
            }
            if cand
                .default_params()
                .zip(first.default_params())
                .is_none_or(|(a, b)| {
                    a.len() != b.len() || a.iter().zip(b.iter()).any(|(a, b)| a.name() != b.name())
                })
            {
                return false;
            }
        }
        true
    }

    /// The upper bounds of the type variables in the current scope
    /// (e.g. `Structural(SAdd)` in the body of `add|A <: SAdd| x, y: A = ...`)
    fn rec_tyvar_sup_bounds(&self) -> Vec<Type> {
        let mut bounds = vec![];
        let mut ctx = Some(self);
        while let Some(cur) = ctx {
            if let Some(tv_cache) = &cur.tv_cache {
                for tyvar in tv_cache.tyvar_instances.values() {
                    if let Some(sup) = tyvar.as_free().and_then(|fv| fv.get_super()) {
                        bounds.push(sup);
                    }
                }
            }
            ctx = cur.get_outer_scope();
        }
        bounds
    }

    fn get_attr_type<'m>(
        &self,
        obj: &hir::Expr,
        attr: &Identifier,
        candidates: &'m [MethodPair],
        namespace: &Context,
    ) -> Triple<&'m MethodPair, TyCheckError> {
        if candidates.is_empty() {
            return Triple::None;
        }
        let matches = candidates
            .iter()
            .filter(|mp| self.supertype_of(&mp.definition_type, obj.ref_t()))
            .collect::<Vec<_>>();
        if matches.len() == 1 {
            let method_pair = matches[0];
            if method_pair
                .method_info
                .vis
                .compatible(&attr.acc_kind(), self)
            {
                return Triple::Ok(method_pair);
            }
        }
        // Even if the receiver alone cannot narrow the candidates down (e.g. an untyped
        // parameter), the type bounds in scope can: in
        // `add|A <: SAdd| x, y: A = x.__add__ y`, only `SAdd` among the candidates
        // appears as a bound, so `.__add__` is resolved to `SAdd`'s.
        // Exact type equality is required because e.g. two structural traits with the
        // same requirements are mutual supertypes.
        if matches.len() > 1 {
            let bounds = namespace.rec_tyvar_sup_bounds();
            let bounded = matches
                .iter()
                .filter(|mp| bounds.iter().any(|bound| &mp.definition_type == bound))
                .collect::<Vec<_>>();
            if bounded.len() == 1 {
                let method_pair = *bounded[0];
                if method_pair
                    .method_info
                    .vis
                    .compatible(&attr.acc_kind(), self)
                {
                    return Triple::Ok(method_pair);
                }
            }
        }
        if self.same_shape(candidates.iter().map(|mp| &mp.method_info.t)) {
            // if all methods have the same return type, the minimum type (has biggest param types) is selected
            // e.g. [Float -> Bool, Int -> Bool] => Float -> Bool
            // REVIEW: should [Int -> Bool, Str -> Bool] => (Str or Int) -> Bool?
            // -> get_union_method_type
            if let Some(min) = self.min_type(candidates.iter().map(|mp| &mp.method_info.t)) {
                let min_pair = candidates
                    .iter()
                    .find(|mp| &mp.method_info.t == min)
                    .unwrap();
                if min_pair.method_info.vis.compatible(&attr.acc_kind(), self) {
                    return Triple::Ok(min_pair);
                }
            }
        }
        Triple::Err(TyCheckError::ambiguous_method_error(
            namespace.cfg.input.clone(),
            line!() as usize,
            obj,
            attr,
            &candidates
                .iter()
                .map(|mp| self.readable_type(mp.definition_type.clone()))
                .collect::<Vec<_>>(),
            namespace.caused_by(),
        ))
    }

    pub fn partial_get_methods_by_name(
        &self,
        partial_attr: &Identifier,
    ) -> Vec<(&Str, &Vec<MethodPair>)> {
        let mut res = vec![];
        for candidates in self
            .method_to_traits
            .iter()
            .filter(|(key, _)| key.starts_with(&partial_attr.inspect()[..]))
        {
            res.push(candidates);
        }
        for candidates in self
            .method_to_classes
            .iter()
            .filter(|(key, _)| key.starts_with(&partial_attr.inspect()[..]))
        {
            res.push(candidates);
        }
        if let Some(outer) = self.get_outer_scope_or_builtins() {
            res.extend(outer.partial_get_methods_by_name(partial_attr));
        }
        res
    }

    // (Int -> Bool, Float -> Bool) => Int or Float -> Bool
    fn get_union_method_type(&self, candidates: &[MethodPair]) -> Option<Type> {
        let fst = candidates.first()?;
        let mut kind = fst.method_info.t.subr_kind()?;
        let mut union_nds = fst.method_info.t.non_default_params()?.clone();
        let mut union_var = fst.method_info.t.var_params().cloned();
        let mut union_ds = fst.method_info.t.default_params()?.clone();
        let mut union_kw_var = fst.method_info.t.kw_var_params().cloned();
        let mut union_return = fst.method_info.t.return_t()?.clone();
        for cand in candidates.iter().skip(1) {
            kind = kind | cand.method_info.t.subr_kind()?;
            for (union, r) in union_nds
                .iter_mut()
                .zip(cand.method_info.t.non_default_params()?)
            {
                *union.typ_mut() = self.union(union.typ(), r.typ());
            }
            if let Some((union, r)) = union_var.as_mut().zip(cand.method_info.t.var_params()) {
                *union.typ_mut() = self.union(union.typ(), r.typ());
            }
            for (union, r) in union_ds
                .iter_mut()
                .zip(cand.method_info.t.default_params()?)
            {
                *union.typ_mut() = self.union(union.typ(), r.typ());
            }
            if let Some((union, r)) = union_kw_var
                .as_mut()
                .zip(cand.method_info.t.kw_var_params())
            {
                *union.typ_mut() = self.union(union.typ(), r.typ());
            }
            union_return = self.union(&union_return, cand.method_info.t.return_t()?);
        }
        let subr = Type::Subr(SubrType::new(
            kind,
            union_nds,
            union_var,
            union_ds,
            union_kw_var,
            union_return,
        ));
        if subr.has_qvar() {
            Some(subr.quantify())
        } else {
            Some(subr)
        }
    }

    /// Infer the receiver type from the attribute name.
    /// Returns an error if multiple candidates are found. If nothing is found, returns None.
    fn get_attr_type_by_name(
        &self,
        receiver: &hir::Expr,
        attr: &Identifier,
        namespace: &Context,
    ) -> Triple<&MethodPair, TyCheckError> {
        if let Some(candidates) = self.method_to_traits.get(attr.inspect()) {
            return self.get_attr_type(receiver, attr, candidates, namespace);
        }
        if let Some(candidates) = self.method_to_classes.get(attr.inspect()) {
            return self.get_attr_type(receiver, attr, candidates, namespace);
        }
        if let Some(outer) = self.get_outer_scope_or_builtins() {
            outer.get_attr_type_by_name(receiver, attr, namespace)
        } else {
            Triple::None
        }
    }

    fn get_union_attr_type_by_name(&self, attr: &Identifier) -> Option<Type> {
        if let Some(candidates) = self.method_to_traits.get(attr.inspect()) {
            return self.get_union_method_type(candidates);
        }
        if let Some(candidates) = self.method_to_classes.get(attr.inspect()) {
            return self.get_union_method_type(candidates);
        }
        if let Some(outer) = self.get_outer_scope_or_builtins() {
            outer.get_union_attr_type_by_name(attr)
        } else {
            None
        }
    }

    fn _get_gen_t_require_attr_t<'a>(
        &'a self,
        gen_type: &'a GenTypeObj,
        attr: &str,
    ) -> Option<&'a Type> {
        match gen_type.base_or_sup().map(|req_sup| req_sup.typ()) {
            Some(Type::Record(rec)) => {
                if let Some(t) = rec.get(attr) {
                    return Some(t);
                }
            }
            Some(other) => {
                let obj = self.rec_get_const_obj(&other.local_name());
                let obj = option_enum_unwrap!(obj, Some:(ValueObj::Type:(TypeObj::Generated:(_))))?;
                if let Some(t) = self._get_gen_t_require_attr_t(obj, attr) {
                    return Some(t);
                }
            }
            None => {}
        }
        if let Some(additional) = gen_type.additional()
            && let Type::Record(rec) = additional.typ()
            && let Some(t) = rec.get(attr)
        {
            return Some(t);
        }
        None
    }

    // TODO: params, polymorphic types
    pub(crate) fn get_candidates(&self, t: &Type) -> Option<Set<Type>> {
        match t {
            Type::Proj { lhs, rhs } => Some(self.get_proj_candidates(lhs, rhs)),
            Type::Subr(subr) => {
                let candidates = self.get_candidates(&subr.return_t)?;
                Some(
                    candidates
                        .into_iter()
                        .map(|ret_t| {
                            let subr = SubrType::new(
                                subr.kind,
                                subr.non_default_params.clone(),
                                subr.var_params.as_deref().cloned(),
                                subr.default_params.clone(),
                                subr.kw_var_params.as_deref().cloned(),
                                ret_t,
                            );
                            Type::Subr(subr)
                        })
                        .collect(),
                )
            }
            _ => None,
        }
    }

    fn get_proj_candidates(&self, lhs: &Type, rhs: &Str) -> Set<Type> {
        match lhs {
            Type::FreeVar(fv) => {
                if let Some(sup) = fv.get_super() {
                    if self.is_trait(&sup) {
                        self.get_trait_proj_candidates(&sup, rhs)
                    } else {
                        self.eval_proj(sup, rhs.clone(), self.level, &())
                            .map_or(set! {}, |t| set! {t})
                    }
                } else {
                    set! {}
                }
            }
            Type::Failure | Type::Never => set! { lhs.clone() },
            _ => set! {},
        }
    }

    /// Whether `imp` can be the implementation of `trait_` (which may contain type variables)
    fn may_be_impl_of(&self, imp: &TraitImpl, trait_: &Type) -> bool {
        // e.g. Add(?R(:> ?L.Output)): `?R` does not narrow the implementations until `?L` is
        // known. Comparing it would enumerate the candidates of `?L.Output` for each
        // implementation, which is exponential in the depth of `a + (b + (c + ...))`
        let params = trait_.typarams();
        if !params.is_empty()
            && imp.sup_trait.qual_name() == trait_.qual_name()
            && params
                .iter()
                .all(|tp| is_bounded_by_proj(tp) && tp.has_unbound_var())
        {
            return true;
        }
        self.supertype_of(&imp.sup_trait, trait_)
    }

    fn get_trait_proj_candidates(&self, trait_: &Type, rhs: &Str) -> Set<Type> {
        let impls = self.get_trait_impls(trait_);
        let candidates = impls.into_iter().filter_map(move |imp| {
            if self.may_be_impl_of(&imp, trait_) {
                self.eval_t_params(proj(imp.sub_type, rhs), self.level, &())
                    .ok()
            } else {
                None
            }
        });
        candidates.collect()
    }

    pub(crate) fn get_proj_impl_candidates(&self, lhs: &Type, rhs: &Str) -> Set<(TraitImpl, Type)> {
        match lhs {
            Type::FreeVar(fv) => {
                if let Some(sup) = fv.get_super() {
                    if self.is_trait(&sup) {
                        self.get_trait_proj_impl_candidates(&sup, rhs)
                    } else {
                        set! {}
                    }
                } else {
                    set! {}
                }
            }
            _ => set! {},
        }
    }

    fn get_trait_proj_impl_candidates(&self, trait_: &Type, rhs: &Str) -> Set<(TraitImpl, Type)> {
        let impls = self.get_trait_impls(trait_);
        let candidates = impls.into_iter().filter_map(move |imp| {
            if self.may_be_impl_of(&imp, trait_) {
                let evaled = self
                    .eval_t_params(proj(imp.sub_type.clone(), rhs), self.level, &())
                    .ok()?;
                Some((imp, evaled))
            } else {
                None
            }
        });
        candidates.collect()
    }

    pub fn is_class(&self, typ: &Type) -> bool {
        match typ {
            Type::Never => true,
            Type::FreeVar(fv) if fv.is_linked() => self.is_class(&fv.unwrap_linked()),
            Type::FreeVar(_) => false,
            Type::And(_, _) => false,
            Type::Or(tys) => tys.iter().all(|t| self.is_class(t)),
            Type::Not(ty) => self.is_class(ty),
            Type::Proj { lhs, rhs } => self
                .get_proj_candidates(lhs, rhs)
                .iter()
                .all(|t| self.is_class(t)),
            Type::Refinement(refine) => self.is_class(&refine.t),
            Type::Ref(t) | Type::RefMut { before: t, .. } => self.is_class(t),
            Type::Structural(_) => false,
            Type::Record(_) => true,
            Type::Subr(_) => true,
            _ => {
                if let Some(ctx) = self.get_nominal_type_ctx(typ) {
                    ctx.kind.is_class()
                } else {
                    // TODO: unknown types
                    false
                }
            }
        }
    }

    pub fn is_trait(&self, typ: &Type) -> bool {
        match typ {
            Type::Never => false,
            Type::FreeVar(fv) if fv.is_linked() => self.is_trait(&fv.unwrap_linked()),
            Type::FreeVar(_) => false,
            Type::And(tys, _) => tys.iter().any(|t| self.is_trait(t)),
            Type::Or(tys) => tys.iter().all(|t| self.is_trait(t)),
            Type::Not(ty) => self.is_trait(ty),
            Type::Proj { lhs, rhs } => self
                .get_proj_candidates(lhs, rhs)
                .iter()
                .all(|t| self.is_trait(t)),
            Type::Refinement(refine) => self.is_trait(&refine.t),
            Type::Ref(t) | Type::RefMut { before: t, .. } => self.is_trait(t),
            Type::Structural(_) => false,
            Type::Record(_) => false,
            Type::Subr(_) => false,
            _ => {
                if let Some(ctx) = self.get_nominal_type_ctx(typ) {
                    ctx.kind.is_trait()
                } else {
                    false
                }
            }
        }
    }

    // TODO:
    /// ```erg
    /// Int.meta_type() == ClassType (<: Type)
    /// Show.meta_type() == TraitType (<: Type)
    /// [Int; 3].meta_type() == [ClassType; 3] (<: Type)
    /// (Int, Str).meta_type() == (ClassType, ClassType) (<: Type)
    /// {Str: Int}.meta_type() == {ClassType: ClassType} (<: Type)
    /// Indexable(T).meta_type() == TraitType (<: Type)
    /// NamedTuple({ .x = Int; .y = Str }).meta_type() == NamedTuple({ .x = ClassType; .y = ClassType })
    /// ```
    pub fn meta_type(&self, typ: &Type) -> Type {
        match typ {
            Type::Poly { name, params } if typ.is_list() || typ.is_set() || typ.is_tuple() => poly(
                name.clone(),
                params
                    .iter()
                    .map(|tp| {
                        if let Ok(t) = self.convert_tp_into_type(tp.clone()) {
                            TyParam::t(self.meta_type(&t))
                        } else {
                            tp.clone()
                        }
                    })
                    .collect(),
            ),
            Type::Poly { params, .. } if typ.is_dict() => self
                .convert_tp_into_value(params[0].clone())
                .map(|value| {
                    if let ValueObj::Dict(dict) = value {
                        let mut ty = dict! {};
                        for (k, v) in dict {
                            let Ok(k) = self.convert_value_into_type(k) else {
                                return Type;
                            };
                            let Ok(v) = self.convert_value_into_type(v) else {
                                return Type;
                            };
                            ty.insert(self.meta_type(&k), self.meta_type(&v));
                        }
                        Type::from(ty)
                    } else {
                        Type
                    }
                })
                .unwrap_or(Type),
            NamedTuple(tuple) => NamedTuple(
                tuple
                    .iter()
                    .map(|(name, tp)| (name.clone(), self.meta_type(tp)))
                    .collect(),
            ),
            Record(rec) => Record(
                rec.iter()
                    .map(|(name, tp)| (name.clone(), self.meta_type(tp)))
                    .collect(),
            ),
            _ => Type,
        }
    }

    pub(crate) fn get_tp_from_tv_cache<'v>(
        &'v self,
        name: &str,
        tmp_tv_cache: &'v TyVarCache,
    ) -> Option<TyParam> {
        if let Some(tp) = tmp_tv_cache.get_typaram(name) {
            Some(tp.clone())
        } else if let Some(t) = tmp_tv_cache.get_tyvar(name) {
            Some(TyParam::t(t.clone()))
        } else if let Some(tv_ctx) = &self.tv_cache {
            if let Some(t) = tv_ctx.get_tyvar(name) {
                Some(TyParam::t(t.clone()))
            } else {
                tv_ctx.get_typaram(name).cloned()
            }
        } else {
            None
        }
    }

    pub(crate) fn get_tp_and_vi_from_tv_cache<'v>(
        &'v self,
        name: &str,
        tmp_tv_cache: &'v TyVarCache,
    ) -> Option<(TyParam, &'v VarInfo)> {
        if let Some(tp) = tmp_tv_cache.get_typaram(name) {
            Some((tp.clone(), tmp_tv_cache.var_infos.get(name)?))
        } else if let Some(t) = tmp_tv_cache.get_tyvar(name) {
            Some((TyParam::t(t.clone()), tmp_tv_cache.var_infos.get(name)?))
        } else if let Some(tv_ctx) = &self.tv_cache {
            if let Some(t) = tv_ctx.get_tyvar(name) {
                Some((TyParam::t(t.clone()), tv_ctx.var_infos.get(name)?))
            } else {
                tv_ctx
                    .get_typaram(name)
                    .cloned()
                    .and_then(|tp| Some((tp, tv_ctx.var_infos.get(name)?)))
            }
        } else {
            None
        }
    }

    /// What a predicate narrowing gives a receiver of a *mutable* class.
    ///
    /// The refinement a comparison builds is based on the class of the value it
    /// compares against -- `x == 5` gives `{5}`, whose base is `Nat` -- which is a
    /// sibling of a mutable class rather than a supertype of it, so intersecting
    /// the two is empty although the cell holds exactly such a value. The cell
    /// keeps its own class and takes the predicate instead:
    /// ```erg
    /// x as Int! = !1
    /// assert x == 5 # x: {I: Int! | I == 5}
    /// ```
    /// Only a predicate carries over, so the guard has to be one that expands to
    /// a refinement: `x in Nat` gives `{I: Int! | I >= 0}`, where `x in Str` has
    /// nothing to say about an `Int!` and is left to the caller's own fallbacks.
    fn narrow_mut_receiver(&self, base: &Type, to: &Type) -> Option<Type> {
        if !(matches!(to, Type::Refinement(_)) || to.is_refinement_expandable()) {
            return None;
        }
        let class = base.derefine();
        // the immutable class is the one the compared value can belong to
        let immut = class.immutate()?;
        if self.subtype_of(&self.intersection(to, &immut), &Type::Never) {
            return None;
        }
        let RefinementType { var, pred, .. } = to.clone().into_refinement();
        let pred = match base {
            Type::Refinement(own) => {
                let own = own.pred.as_ref().clone().change_subject_name(var.clone());
                self.intersection_pred(own, *pred)
            }
            _ => *pred,
        };
        Some(refinement(var, class, pred))
    }

    /// What `m == v` gives a mutable collection `m`, where `v` is a value that can also be
    /// read as a type (`{"a": 1}`, `{1}`, `[Int]`): the class of `m` with the parameters of
    /// the class of `v`. The elements are not narrowed to those of `v`, as `m` can get others:
    /// ```erg
    /// m = !{"a": 1}
    /// assert m == {"a": 1} # m: Dict!({Str: Nat})
    /// m.insert! "b", 2
    /// ```
    fn widen_mut_collection(&self, base: &Type, to: &Type) -> Option<Type> {
        let Type::Refinement(refine) = to else {
            return None;
        };
        let Predicate::Equal { rhs, .. } = refine.pred.as_ref() else {
            return None;
        };
        let class = base.derefine();
        if !class.is_mut_type()
            || !class.is_polymorphic()
            || class.immutate()?.qual_name() != refine.t.qual_name()
            || self.convert_tp_into_type(rhs.clone()).is_err()
        {
            return None;
        }
        Some(poly(class.qual_name(), refine.t.typarams()))
    }

    /// ```erg
    /// recover_typarams(Int, Nat) == Nat
    /// recover_typarams(List!(Int, _), List(Nat, 2)) == List!(Nat, 2)
    /// recover_typarams(Str or NoneType, {"a", "b"}) == {"a", "b"}
    /// ```
    /// ```erg
    /// # REVIEW: should be?
    /// recover_typarams(Nat or Str, Int) == Nat
    /// ```
    pub(crate) fn recover_typarams(&self, base: &Type, guard: &GuardType) -> TyCheckResult<Type> {
        if let Some(widened) = self.widen_mut_collection(base, &guard.to) {
            return Ok(widened);
        }
        let intersec = self.intersection(&guard.to, base);
        let is_never =
            guard.to.as_ref() != &Type::Never && self.subtype_of(&intersec, &Type::Never);
        if !is_never {
            // an integer greater than 1 is at least 2
            return Ok(match intersec {
                Type::Refinement(refine) if self.subtype_of(&refine.t, &Type::Int) => {
                    let (var, t, pred) = refine.deconstruct();
                    refinement(var, t, pred.of_integer())
                }
                other => other,
            });
        }
        if let Some(narrowed) = self.narrow_mut_receiver(base, &guard.to) {
            return Ok(narrowed);
        }
        if guard.to.is_monomorphic() {
            if self.related(base, &guard.to) {
                return Ok(*guard.to.clone());
            } else {
                return Err(TyCheckErrors::from(TyCheckError::invalid_type_cast_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    guard.target.loc(),
                    self.caused_by(),
                    &guard.target.to_string(),
                    base,
                    &guard.to,
                    None,
                )));
            }
        }
        // List(Nat, 2) !<: List!(Int, _)
        let base_def_t = self
            .get_nominal_type_ctx(base)
            .map(|ctx| &ctx.typ)
            .unwrap_or(&Type::Obj);
        let assert_def_t = self
            .get_nominal_type_ctx(&guard.to)
            .map(|ctx| &ctx.typ)
            .unwrap_or(&Type::Obj);
        if self.related(base_def_t, assert_def_t) {
            // FIXME: Vec(_), List(Int, 2) -> Vec(2)
            let casted = if base.is_polymorphic() {
                poly(base.qual_name(), guard.to.typarams())
            } else {
                *guard.to.clone()
            };
            Ok(casted)
        } else {
            Err(TyCheckErrors::from(TyCheckError::invalid_type_cast_error(
                self.cfg.input.clone(),
                line!() as usize,
                guard.target.loc(),
                self.caused_by(),
                &guard.target.to_string(),
                base,
                &guard.to,
                None,
            )))
        }
    }

    pub(crate) fn get_instance_attr(&self, name: &str) -> Option<&VarInfo> {
        if let Some(vi) = self.locals.get(name)
            && vi.kind.is_instance_attr()
        {
            return Some(vi);
        }
        if let Some(vi) = self.decls.get(name)
            && vi.kind.is_instance_attr()
        {
            return Some(vi);
        }
        if self.kind.is_method_def() {
            self.get_nominal_type_ctx(&mono(&self.name))
                .and_then(|ctx| ctx.get_instance_attr(name))
        } else {
            self.methods_list.iter().find_map(|ctx| {
                if ctx.kind.is_trait_impl() {
                    None
                } else {
                    ctx.get_instance_attr(name)
                }
            })
        }
    }

    /// does not remove instance attribute declarations
    pub(crate) fn remove_class_attr(&mut self, name: &str) -> Option<(VarName, VarInfo)> {
        if let Some((k, v)) = self.locals.remove_entry(name) {
            if v.kind.is_instance_attr() {
                self.locals.insert(k, v);
            } else {
                return Some((k, v));
            }
        } else if let Some((k, v)) = self.decls.remove_entry(name) {
            if v.kind.is_instance_attr() {
                self.decls.insert(k, v);
            } else {
                return Some((k, v));
            }
        }
        if self.kind.is_method_def() {
            self.get_mut_nominal_type_ctx(&mono(&self.name))
                .and_then(|ctx| ctx.remove_class_attr(name))
        } else {
            self.methods_list.iter_mut().find_map(|ctx| {
                if ctx.kind.is_trait_impl() {
                    None
                } else {
                    ctx.remove_class_attr(name)
                }
            })
        }
    }

    /// does not include instance attribute declarations
    /// see also: `get_class_member`
    pub(crate) fn get_class_attr(&self, name: &str) -> Option<(&VarName, &VarInfo)> {
        if let Some((k, v)) = self.locals.get_key_value(name) {
            if !v.kind.is_instance_attr() {
                return Some((k, v));
            }
        } else if let Some((k, v)) = self.decls.get_key_value(name)
            && !v.kind.is_instance_attr()
        {
            return Some((k, v));
        }
        if self.kind.is_method_def() {
            self.get_nominal_type_ctx(&mono(&self.name))
                .and_then(|ctx| ctx.get_class_attr(name))
        } else {
            self.methods_list.iter().find_map(|ctx| {
                if ctx.kind.is_trait_impl() {
                    None
                } else {
                    ctx.get_class_attr(name)
                }
            })
        }
    }
}
