use std::fmt;
use std::mem;
use std::option::Option; // conflicting to Type::Option

use erg_common::Str;
use erg_common::consts::DEBUG_MODE;
use erg_common::dict::Dict;
use erg_common::error::Location;
#[allow(unused)]
use erg_common::log;
use erg_common::set::Set;
use erg_common::traits::Locational;
use erg_common::{enum_unwrap, set_recursion_limit};
use erg_parser::ast::VarName;

use crate::ty::ConstSubr;
use crate::ty::GuardType;
use crate::ty::ValueObj;
use crate::ty::constructors::*;
use crate::ty::free::{Constraint, FreeTyParam, FreeTyVar, GENERIC_LEVEL, HasLevel};
use crate::ty::typaram::{TyParam, TyParamLambda};
use crate::ty::{HasType, Predicate, Type};
use crate::{mono_type_pattern, unreachable_error};
use Type::*;

use crate::context::{Context, VarInfo};
use crate::error::{TyCheckError, TyCheckErrors, TyCheckResult};
use crate::hir;

/// Context for instantiating a quantified type
/// For example, cloning each type variable of quantified type `?T -> ?T` would result in `?1 -> ?2`.
/// To avoid this, an environment to store type variables is needed, which is `TyVarCache`.
/// 量化型をインスタンス化するための文脈
/// e.g. List -> [("T": ?T(: Type)), ("N": ?N(: Nat))]
/// FIXME: current implementation is wrong
/// It will not work unless the type variable is used with the same name as the definition.
#[derive(Debug, Clone)]
pub struct TyVarCache {
    _level: usize,
    pub(crate) already_appeared: Set<Str>,
    pub(crate) tyvar_instances: Dict<VarName, Type>,
    pub(crate) typaram_instances: Dict<VarName, TyParam>,
    pub(crate) var_infos: Dict<VarName, VarInfo>,
    /// The names of `tyvar_instances`/`typaram_instances` in the order they were pushed
    /// (`Dict` is a hash map, so its iteration order does not respect the declaration
    /// order of e.g. `|T, U|`)
    pub(crate) ordered_names: Vec<VarName>,
    /// The variables are those of a quantified type (`|T| T -> T`): `T` is bound there, and has
    /// nothing to do with a `T` of the scope the type is used in
    is_bound: bool,
}

impl fmt::Display for TyVarCache {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "TyVarContext {{ tyvar_instances: {}, typaram_instances: {}, var_infos: {} }}",
            self.tyvar_instances, self.typaram_instances, self.var_infos
        )
    }
}

impl TyVarCache {
    /// For instantiating a quantified type
    fn of_quantified(level: usize, ctx: &Context) -> Self {
        Self {
            is_bound: true,
            ..Self::new(level, ctx)
        }
    }

    pub fn new(level: usize, _ctx: &Context) -> Self {
        Self {
            is_bound: false,
            _level: level,
            already_appeared: Set::new(),
            tyvar_instances: Dict::new(),
            typaram_instances: Dict::new(),
            var_infos: Dict::new(),
            ordered_names: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tyvar_instances.is_empty() && self.typaram_instances.is_empty()
    }

    fn push_name_order(&mut self, name: &VarName) {
        if !self.ordered_names.contains(name) {
            self.ordered_names.push(name.clone());
        }
    }

    /// Returns the registered type variables/parameters in the order they were pushed
    /// (e.g. the declaration order of `|T, U|`)
    pub(crate) fn ordered_instances(&self) -> Vec<TyParam> {
        self.ordered_names
            .iter()
            .filter_map(|name| {
                if let Some(t) = self.tyvar_instances.get(name) {
                    Some(TyParam::t(t.clone()))
                } else {
                    self.typaram_instances.get(name).cloned()
                }
            })
            .collect()
    }

    pub fn merge(&mut self, outer: &Self) {
        for (name, ty) in outer.tyvar_instances.iter() {
            if self.tyvar_instances.contains_key(name) {
                continue;
            } else {
                self.tyvar_instances.insert(name.clone(), ty.clone());
            }
        }
        for (name, ty) in outer.typaram_instances.iter() {
            if self.typaram_instances.contains_key(name) {
                continue;
            } else {
                self.typaram_instances.insert(name.clone(), ty.clone());
            }
        }
        for (name, vi) in outer.var_infos.iter() {
            if self.var_infos.contains_key(name) {
                continue;
            } else {
                self.var_infos.insert(name.clone(), vi.clone());
            }
        }
        for name in outer.ordered_names.iter() {
            self.push_name_order(name);
        }
    }

    pub fn purge(&mut self, other: &Self) {
        for name in other.tyvar_instances.keys() {
            self.tyvar_instances.remove(name);
        }
        for name in other.typaram_instances.keys() {
            self.typaram_instances.remove(name);
        }
        for name in other.var_infos.keys() {
            self.var_infos.remove(name);
        }
        self.ordered_names
            .retain(|name| !other.ordered_names.contains(name));
    }

    pub fn remove(&mut self, name: &str) {
        self.tyvar_instances.remove(name);
        self.typaram_instances.remove(name);
        self.var_infos.remove(name);
        self.ordered_names.retain(|n| n.inspect() != name);
    }

    /// Warn when a type does not need to be a type variable, such as `|T| T -> Int` (it should be `Obj -> Int`).
    ///
    /// TODO: This warning is currently disabled because it raises a false warning in cases like `|T|(x: T) -> (y: T) -> (x, y)`.
    pub fn warn_isolated_vars(&self, ctx: &Context) {
        for (name, vi) in self.var_infos.iter() {
            let Some(val) = ctx.index().get_refs(&vi.def_loc) else {
                log!(err "no referrers for {name}");
                continue;
            };
            if val.referrers.len() == 1 {
                let warn = TyCheckError::unnecessary_tyvar_warning(
                    ctx.cfg.input.clone(),
                    line!() as usize,
                    vi.def_loc.loc,
                    name.inspect(),
                    ctx.caused_by(),
                );
                ctx.shared().warns.push(warn);
            }
        }
    }

    fn instantiate_constraint(
        &mut self,
        constr: Constraint,
        ctx: &Context,
        loc: &impl Locational,
    ) -> TyCheckResult<Constraint> {
        match constr {
            Constraint::Sandwiched { sub, sup } => Ok(Constraint::new_sandwiched(
                ctx.instantiate_t_inner(sub, self, loc)?,
                ctx.instantiate_t_inner(sup, self, loc)?,
            )),
            Constraint::TypeOf(t) => Ok(Constraint::new_type_of(
                ctx.instantiate_t_inner(t, self, loc)?,
            )),
            Constraint::Uninited => Ok(Constraint::Uninited),
        }
    }

    /// Some of the quantified types are circulating.
    /// e.g.
    /// ```erg
    /// add: |T <: Add(T(<: Add(T(<: ...))))|(T, T) -> T.Output
    /// ```
    /// `T` in `Add` should be instantiated as `Constraint::Uninited`.
    /// And with the outer `T`, the Compiler will overwrite the inner `T`'s constraint.
    /// ```erg
    /// T <: Add(?T(: Uninited))
    /// ↓
    /// ?T <: Add(?T(<: Add(?T(<: ...))))
    /// ```
    /// After the instantiation:
    /// ```erg
    /// add: (?T(<: Add(?T)), ?T(<: ...)) -> ?T(<: ...).Output
    /// ```
    /// Therefore, it is necessary to register the type variables that appear inside.
    pub(crate) fn push_appeared(&mut self, name: Str) {
        self.already_appeared.insert(name);
    }

    pub(crate) fn push_or_init_tyvar(
        &mut self,
        name: &VarName,
        tv: &Type,
        ctx: &Context,
    ) -> TyCheckResult<()> {
        if name.inspect() == "_" {
            return Ok(());
        }
        if self.var_infos.get(name).is_none() {
            let vi = VarInfo::type_var(Type::Type, ctx.absolutize(name.loc()), ctx.name.clone());
            ctx.index().register(name.inspect().clone(), &vi);
            self.var_infos.insert(name.clone(), vi);
        }
        if let Some(inst) = self.tyvar_instances.get(name) {
            self.update_tyvar(inst, tv, ctx);
        } else if let Some(inst) = self.typaram_instances.get(name) {
            if let Ok(inst) = <&Type>::try_from(inst) {
                self.update_tyvar(inst, tv, ctx);
            } else if let TyParam::FreeVar(_fv) = inst {
                inst.destructive_link(&TyParam::t(tv.clone()));
            } else if let Ok(inst) = ctx.convert_tp_into_type(inst.clone()) {
                self.update_tyvar(&inst, tv, ctx);
            } else if DEBUG_MODE {
                unreachable!("{name} / {inst} / {tv}");
            }
        } else {
            self.tyvar_instances.insert(name.clone(), tv.clone());
            self.push_name_order(name);
        }
        Ok(())
    }

    pub(crate) fn dummy_push_or_init_tyvar(&mut self, name: &VarName, tv: &Type, ctx: &Context) {
        if name.inspect() == "_" {
            return;
        }
        if let Some(inst) = self.tyvar_instances.get(name) {
            self.update_tyvar(inst, tv, ctx);
        } else if let Some(inst) = self.typaram_instances.get(name) {
            if let Ok(inst) = <&Type>::try_from(inst) {
                self.update_tyvar(inst, tv, ctx);
            } else if let TyParam::FreeVar(_fv) = inst {
                inst.destructive_link(&TyParam::t(tv.clone()));
            } else if let Ok(inst) = ctx.convert_tp_into_type(inst.clone()) {
                self.update_tyvar(&inst, tv, ctx);
            } else if DEBUG_MODE {
                unreachable!("{name} / {inst} / {tv}");
            }
        } else {
            self.tyvar_instances.insert(name.clone(), tv.clone());
            self.push_name_order(name);
        }
    }

    fn update_tyvar(&self, inst: &Type, tv: &Type, ctx: &Context) {
        // T<tv> <: Eq(T<inst>)
        // T<inst> is uninitialized
        // T<inst>.link(T<tv>);
        // T <: Eq(T <: Eq(T <: ...))
        let Ok(free_inst) = <&FreeTyVar>::try_from(inst) else {
            if DEBUG_MODE {
                todo!("{inst}");
            }
            return;
        };
        if free_inst.constraint_is_uninited() {
            inst.destructive_link(tv);
        } else {
            // inst: ?T(<: Int) => old_sub: Never, old_sup: Int
            // tv: ?T(:> Nat) => new_sub: Nat, new_sup: Obj
            // => ?T(:> Nat, <: Int)
            // inst: ?T(:> Str)
            // tv: ?T(:> Nat)
            // => ?T(:> Nat or Str)
            let Some((old_sub, old_sup)) = free_inst.get_subsup() else {
                if DEBUG_MODE {
                    todo!("{free_inst}");
                }
                return;
            };
            let Ok(tv) = <&FreeTyVar>::try_from(tv) else {
                if DEBUG_MODE {
                    todo!("{tv}");
                }
                return;
            };
            let Some((new_sub, new_sup)) = tv.get_subsup() else {
                if DEBUG_MODE {
                    todo!("{tv}");
                }
                return;
            };
            let new_constraint = Constraint::new_sandwiched(
                ctx.union(&old_sub, &new_sub),
                ctx.intersection(&old_sup, &new_sup),
            );
            inst.update_constraint(new_constraint, None, true);
        }
    }

    pub(crate) fn push_or_init_typaram(
        &mut self,
        name: &VarName,
        tp: &TyParam,
        ctx: &Context,
    ) -> TyCheckResult<()> {
        if name.inspect() == "_" {
            return Ok(());
        }
        if ctx.rec_get_const_obj(name.inspect()).is_some() {
            return Err(TyCheckError::reassign_error(
                ctx.cfg.input.clone(),
                line!() as usize,
                name.loc(),
                ctx.caused_by(),
                name.inspect(),
            )
            .into());
        }
        if self.var_infos.get(name).is_none() {
            let t = ctx.get_tp_t(tp).unwrap_or(Type::Obj);
            let vi = VarInfo::type_var(t, ctx.absolutize(name.loc()), ctx.name.clone());
            ctx.index().register(name.inspect().clone(), &vi);
            self.var_infos.insert(name.clone(), vi);
        }
        // FIXME:
        if let Some(inst) = self.typaram_instances.get(name) {
            self.update_typaram(inst, tp, ctx);
        } else if let Some(inst) = self.tyvar_instances.get(name) {
            if let Ok(tv) = <&Type>::try_from(tp) {
                self.update_tyvar(inst, tv, ctx);
            } else if let Ok(tv) = ctx.convert_tp_into_type(tp.clone()) {
                self.update_tyvar(inst, &tv, ctx);
            } else if DEBUG_MODE {
                unreachable!("{name} / {inst} / {tp}");
            }
        } else {
            self.typaram_instances.insert(name.clone(), tp.clone());
            self.push_name_order(name);
        }
        Ok(())
    }

    pub(crate) fn push_refine_var(&mut self, name: &VarName, t: Type, ctx: &Context) {
        if name.inspect() == "_" {
            return;
        }
        let vi = VarInfo::type_var(t, ctx.absolutize(name.loc()), ctx.name.clone());
        ctx.index().register(name.inspect().clone(), &vi);
        self.var_infos.insert(name.clone(), vi);
        let tp = TyParam::mono(name.inspect());
        self.typaram_instances.insert(name.clone(), tp);
        self.push_name_order(name);
    }

    pub(crate) fn dummy_push_or_init_typaram(
        &mut self,
        name: &VarName,
        tp: &TyParam,
        ctx: &Context,
    ) {
        if name.inspect() == "_" {
            return;
        }
        // FIXME:
        if let Some(inst) = self.typaram_instances.get(name) {
            self.update_typaram(inst, tp, ctx);
        } else if let Some(inst) = self.tyvar_instances.get(name) {
            if let Ok(tv) = <&Type>::try_from(tp) {
                self.update_tyvar(inst, tv, ctx);
            } else if let Ok(tv) = ctx.convert_tp_into_type(tp.clone()) {
                self.update_tyvar(inst, &tv, ctx);
            } else if DEBUG_MODE {
                unreachable!("{name} / {inst} / {tp}")
            }
        } else {
            self.typaram_instances.insert(name.clone(), tp.clone());
            self.push_name_order(name);
        }
    }

    fn update_typaram(&self, inst: &TyParam, tp: &TyParam, ctx: &Context) {
        if inst.level() == Some(GENERIC_LEVEL) {
            log!(err "{inst} is fixed");
            return;
        }
        let Ok(free_inst) = <&FreeTyParam>::try_from(inst) else {
            if let (Ok(inst), Ok(t)) = (<&Type>::try_from(inst), <&Type>::try_from(tp)) {
                return self.update_tyvar(inst, t, ctx);
            } else {
                if DEBUG_MODE {
                    todo!("{inst}");
                }
                return;
            }
        };
        if free_inst.constraint_is_uninited() {
            inst.destructive_link(tp);
        } else {
            let Some(old_type) = free_inst.get_type() else {
                if DEBUG_MODE {
                    todo!("{free_inst}");
                }
                return;
            };
            let Ok(tv) = <&FreeTyParam>::try_from(tp) else {
                if DEBUG_MODE {
                    todo!("{tp}");
                }
                return;
            };
            let Some(new_type) = tv.get_type() else {
                if DEBUG_MODE {
                    todo!("{tv}");
                }
                return;
            };
            let new_constraint = Constraint::new_type_of(ctx.intersection(&old_type, &new_type));
            free_inst.update_constraint(new_constraint, true);
        }
    }

    pub(crate) fn appeared(&self, name: &Str) -> bool {
        self.already_appeared.contains(name)
    }

    pub(crate) fn get_tyvar(&self, name: &str) -> Option<&Type> {
        self.tyvar_instances.get(name).or_else(|| {
            self.typaram_instances.get(name).and_then(|tp| {
                <&Type>::try_from(tp)
                    .map_err(|_| {
                        log!(err "cannot convert {tp} into a type");
                    })
                    .ok()
            })
        })
    }

    pub(crate) fn get_typaram(&self, name: &str) -> Option<&TyParam> {
        self.typaram_instances.get(name)
    }
}

/// An explicit type argument from `f|Int|` / `f|T: Int|` / `f|T := Int|`.
#[derive(Debug, Clone)]
pub(crate) struct ExplicitTypeArg {
    pub name: Option<Str>,
    pub typ: Type,
    pub loc: Location,
}

impl Context {
    fn instantiate_tp(
        &self,
        quantified: TyParam,
        tmp_tv_cache: &mut TyVarCache,
        loc: &impl Locational,
    ) -> TyCheckResult<TyParam> {
        match quantified {
            TyParam::FreeVar(fv) if fv.is_linked() => {
                let tp = fv.crack().clone();
                self.instantiate_tp(tp, tmp_tv_cache, loc)
            }
            TyParam::FreeVar(fv) if fv.is_generalized() => {
                let (name, constr) = (fv.unbound_name().unwrap(), fv.constraint().unwrap());
                if let Some(tp) = tmp_tv_cache.get_typaram(&name) {
                    let tp = tp.clone();
                    if let TyParam::FreeVar(fv) = &tp {
                        if fv
                            .constraint()
                            .map(|cons| cons.is_uninited())
                            .unwrap_or(false)
                        {
                            let new_constr =
                                tmp_tv_cache.instantiate_constraint(constr, self, loc)?;
                            fv.update_constraint(new_constr, true);
                        }
                    } else {
                        todo!("{tp}");
                    }
                    Ok(tp)
                } else if let Some(t) = tmp_tv_cache.get_tyvar(&name) {
                    let t = t.clone();
                    if let Some(fv) = t.as_free() {
                        if fv
                            .constraint()
                            .map(|cons| cons.is_uninited())
                            .unwrap_or(false)
                        {
                            let new_constr =
                                tmp_tv_cache.instantiate_constraint(constr, self, loc)?;
                            t.update_constraint(new_constr, None, true);
                        }
                    } else {
                        todo!("{t}");
                    }
                    Ok(TyParam::t(t))
                } else {
                    let varname = VarName::from_str(name.clone());
                    if tmp_tv_cache.appeared(&name) {
                        let tp =
                            TyParam::named_free_var(name.clone(), self.level, Constraint::Uninited);
                        tmp_tv_cache.dummy_push_or_init_typaram(&varname, &tp, self);
                        return Ok(tp);
                    }
                    let scope = self.tv_cache.as_ref().filter(|_| !tmp_tv_cache.is_bound);
                    if let Some(tv_cache) = scope {
                        if let Some(tp) = tv_cache.get_typaram(&name) {
                            return Ok(tp.clone());
                        } else if let Some(t) = tv_cache.get_tyvar(&name) {
                            return Ok(TyParam::t(t.clone()));
                        }
                    }
                    tmp_tv_cache.push_appeared(name.clone());
                    let constr = tmp_tv_cache.instantiate_constraint(constr, self, loc)?;
                    let tp = TyParam::named_free_var(name.clone(), self.level, constr);
                    tmp_tv_cache.dummy_push_or_init_typaram(&varname, &tp, self);
                    Ok(tp)
                }
            }
            TyParam::Dict(dict) => {
                let dict = dict
                    .into_iter()
                    .map(|(k, v)| {
                        let k = self.instantiate_tp(k, tmp_tv_cache, loc)?;
                        let v = self.instantiate_tp(v, tmp_tv_cache, loc)?;
                        Ok((k, v))
                    })
                    .collect::<TyCheckResult<_>>()?;
                Ok(TyParam::Dict(dict))
            }
            TyParam::List(lis) => {
                let lis = lis
                    .into_iter()
                    .map(|v| self.instantiate_tp(v, tmp_tv_cache, loc))
                    .collect::<TyCheckResult<_>>()?;
                Ok(TyParam::List(lis))
            }
            TyParam::UnsizedList(elem) => {
                let elem = self.instantiate_tp(*elem, tmp_tv_cache, loc)?;
                Ok(TyParam::UnsizedList(Box::new(elem)))
            }
            TyParam::Set(set) => {
                let set = set
                    .into_iter()
                    .map(|v| self.instantiate_tp(v, tmp_tv_cache, loc))
                    .collect::<TyCheckResult<_>>()?;
                Ok(TyParam::Set(set))
            }
            TyParam::Tuple(tup) => {
                let tup = tup
                    .into_iter()
                    .map(|v| self.instantiate_tp(v, tmp_tv_cache, loc))
                    .collect::<TyCheckResult<_>>()?;
                Ok(TyParam::Tuple(tup))
            }
            TyParam::Record(rec) => {
                let rec = rec
                    .into_iter()
                    .map(|(k, v)| {
                        let v = self.instantiate_tp(v, tmp_tv_cache, loc)?;
                        Ok((k, v))
                    })
                    .collect::<TyCheckResult<_>>()?;
                Ok(TyParam::Record(rec))
            }
            TyParam::DataClass { name, fields } => {
                let fields = fields
                    .into_iter()
                    .map(|(k, v)| {
                        let v = self.instantiate_tp(v, tmp_tv_cache, loc)?;
                        Ok((k, v))
                    })
                    .collect::<TyCheckResult<_>>()?;
                Ok(TyParam::DataClass { name, fields })
            }
            TyParam::Lambda(lambda) => {
                let nd_params = lambda
                    .nd_params
                    .into_iter()
                    .map(|pt| {
                        pt.try_map_type(&mut |t| self.instantiate_t_inner(t, tmp_tv_cache, loc))
                    })
                    .collect::<TyCheckResult<_>>()?;
                let var_params = lambda
                    .var_params
                    .map(|pt| {
                        pt.try_map_type(&mut |t| self.instantiate_t_inner(t, tmp_tv_cache, loc))
                    })
                    .transpose()?;
                let d_params = lambda
                    .d_params
                    .into_iter()
                    .map(|pt| {
                        pt.try_map_type(&mut |t| self.instantiate_t_inner(t, tmp_tv_cache, loc))
                    })
                    .collect::<TyCheckResult<_>>()?;
                let kw_var_params = lambda
                    .kw_var_params
                    .map(|pt| {
                        pt.try_map_type(&mut |t| self.instantiate_t_inner(t, tmp_tv_cache, loc))
                    })
                    .transpose()?;
                let body = lambda
                    .body
                    .into_iter()
                    .map(|v| self.instantiate_tp(v, tmp_tv_cache, loc))
                    .collect::<TyCheckResult<_>>()?;
                Ok(TyParam::Lambda(TyParamLambda::new(
                    lambda.const_,
                    nd_params,
                    var_params,
                    d_params,
                    kw_var_params,
                    body,
                )))
            }
            TyParam::UnaryOp { op, val } => {
                let res = self.instantiate_tp(*val, tmp_tv_cache, loc)?;
                Ok(TyParam::unary(op, res))
            }
            TyParam::BinOp { op, lhs, rhs } => {
                let lhs = self.instantiate_tp(*lhs, tmp_tv_cache, loc)?;
                let rhs = self.instantiate_tp(*rhs, tmp_tv_cache, loc)?;
                Ok(TyParam::bin(op, lhs, rhs))
            }
            TyParam::App { name, args } => {
                let mut new_args = Vec::with_capacity(args.len());
                for arg in args {
                    new_args.push(self.instantiate_tp(arg, tmp_tv_cache, loc)?);
                }
                Ok(TyParam::app(name, new_args))
            }
            TyParam::ProjCall { obj, attr, args } => {
                let obj = self.instantiate_tp(*obj, tmp_tv_cache, loc)?;
                let mut new_args = Vec::with_capacity(args.len());
                for arg in args {
                    new_args.push(self.instantiate_tp(arg, tmp_tv_cache, loc)?);
                }
                Ok(TyParam::proj_call(obj, attr, new_args))
            }
            TyParam::Proj { obj, attr } => {
                let obj = self.instantiate_tp(*obj, tmp_tv_cache, loc)?;
                Ok(TyParam::proj(obj, attr))
            }
            TyParam::Type(t) => {
                let t = self.instantiate_t_inner(*t, tmp_tv_cache, loc)?;
                Ok(TyParam::t(t))
            }
            TyParam::Value(val) => {
                let val = self.instantiate_value(val, tmp_tv_cache, loc)?;
                Ok(TyParam::Value(val))
            }
            TyParam::Erased(t) => {
                let t = self.instantiate_t_inner(*t, tmp_tv_cache, loc)?;
                Ok(TyParam::Erased(Box::new(t)))
            }
            p @ (TyParam::Mono(_) | TyParam::FreeVar(_) | TyParam::Failure) => Ok(p),
        }
    }

    fn instantiate_pred(
        &self,
        pred: Predicate,
        tmp_tv_cache: &mut TyVarCache,
        loc: &impl Locational,
    ) -> TyCheckResult<Predicate> {
        match pred {
            Predicate::And(l, r) => {
                let l = self.instantiate_pred(*l, tmp_tv_cache, loc)?;
                let r = self.instantiate_pred(*r, tmp_tv_cache, loc)?;
                Ok(Predicate::and(l, r))
            }
            Predicate::Or(preds) => {
                let mut new_preds = Set::with_capacity(preds.len());
                for pred in preds {
                    new_preds.insert(self.instantiate_pred(pred, tmp_tv_cache, loc)?);
                }
                Ok(Predicate::Or(new_preds))
            }
            Predicate::Not(pred) => {
                let pred = self.instantiate_pred(*pred, tmp_tv_cache, loc)?;
                Ok(Predicate::invert(pred))
            }
            Predicate::Equal { lhs, rhs } => {
                let rhs = self.instantiate_tp(rhs, tmp_tv_cache, loc)?;
                Ok(Predicate::eq(lhs, rhs))
            }
            Predicate::NotEqual { lhs, rhs } => {
                let rhs = self.instantiate_tp(rhs, tmp_tv_cache, loc)?;
                Ok(Predicate::ne(lhs, rhs))
            }
            Predicate::GreaterEqual { lhs, rhs } => {
                let rhs = self.instantiate_tp(rhs, tmp_tv_cache, loc)?;
                Ok(Predicate::ge(lhs, rhs))
            }
            Predicate::LessEqual { lhs, rhs } => {
                let rhs = self.instantiate_tp(rhs, tmp_tv_cache, loc)?;
                Ok(Predicate::le(lhs, rhs))
            }
            Predicate::Value(value) => {
                let value = self.instantiate_value(value, tmp_tv_cache, loc)?;
                Ok(Predicate::Value(value))
            }
            Predicate::Call {
                receiver,
                name,
                args,
            } => {
                let receiver = self.instantiate_tp(receiver, tmp_tv_cache, loc)?;
                let mut new_args = Vec::with_capacity(args.len());
                for arg in args {
                    new_args.push(self.instantiate_tp(arg, tmp_tv_cache, loc)?);
                }
                Ok(Predicate::call(receiver, name, new_args))
            }
            Predicate::GeneralEqual { lhs, rhs } => {
                let lhs = self.instantiate_pred(*lhs, tmp_tv_cache, loc)?;
                let rhs = self.instantiate_pred(*rhs, tmp_tv_cache, loc)?;
                Ok(Predicate::general_eq(lhs, rhs))
            }
            Predicate::GeneralGreaterEqual { lhs, rhs } => {
                let lhs = self.instantiate_pred(*lhs, tmp_tv_cache, loc)?;
                let rhs = self.instantiate_pred(*rhs, tmp_tv_cache, loc)?;
                Ok(Predicate::general_ge(lhs, rhs))
            }
            Predicate::GeneralLessEqual { lhs, rhs } => {
                let lhs = self.instantiate_pred(*lhs, tmp_tv_cache, loc)?;
                let rhs = self.instantiate_pred(*rhs, tmp_tv_cache, loc)?;
                Ok(Predicate::general_le(lhs, rhs))
            }
            Predicate::GeneralNotEqual { lhs, rhs } => {
                let lhs = self.instantiate_pred(*lhs, tmp_tv_cache, loc)?;
                let rhs = self.instantiate_pred(*rhs, tmp_tv_cache, loc)?;
                Ok(Predicate::general_ne(lhs, rhs))
            }
            Predicate::Attr { receiver, name } => {
                let receiver = self.instantiate_tp(receiver, tmp_tv_cache, loc)?;
                Ok(Predicate::attr(receiver, name))
            }
            Predicate::Tp(tp) => self
                .instantiate_tp(tp, tmp_tv_cache, loc)
                .map(Predicate::Tp),
            Predicate::Const(_) | Predicate::Failure => Ok(pred),
        }
    }

    fn instantiate_value(
        &self,
        value: ValueObj,
        tmp_tv_cache: &mut TyVarCache,
        loc: &impl Locational,
    ) -> TyCheckResult<ValueObj> {
        match value {
            ValueObj::Type(mut typ) => {
                let t = mem::take(typ.typ_mut());
                let t = self.instantiate_t_inner(t, tmp_tv_cache, loc)?;
                *typ.typ_mut() = t;
                Ok(ValueObj::Type(typ))
            }
            ValueObj::Subr(subr) => match subr {
                ConstSubr::Builtin(mut builtin) => {
                    let t = mem::take(&mut builtin.sig_t);
                    let t = self.instantiate_t_inner(t, tmp_tv_cache, loc)?;
                    builtin.sig_t = t;
                    Ok(ValueObj::Subr(ConstSubr::Builtin(builtin)))
                }
                ConstSubr::Gen(mut generator) => {
                    let t = mem::take(&mut generator.sig_t);
                    let t = self.instantiate_t_inner(t, tmp_tv_cache, loc)?;
                    generator.sig_t = t;
                    Ok(ValueObj::Subr(ConstSubr::Gen(generator)))
                }
                ConstSubr::User(mut user) => {
                    let t = mem::take(&mut user.sig_t);
                    let t = self.instantiate_t_inner(t, tmp_tv_cache, loc)?;
                    user.sig_t = t;
                    Ok(ValueObj::Subr(ConstSubr::User(user)))
                }
            },
            ValueObj::List(lis) => {
                let mut new = vec![];
                for v in lis.iter().cloned() {
                    new.push(self.instantiate_value(v, tmp_tv_cache, loc)?);
                }
                Ok(ValueObj::List(new.into()))
            }
            ValueObj::UnsizedList(lis) => {
                let lis = self.instantiate_value(*lis, tmp_tv_cache, loc)?;
                Ok(ValueObj::UnsizedList(Box::new(lis)))
            }
            ValueObj::Tuple(tup) => {
                let mut new = vec![];
                for v in tup.iter().cloned() {
                    new.push(self.instantiate_value(v, tmp_tv_cache, loc)?);
                }
                Ok(ValueObj::Tuple(new.into()))
            }
            ValueObj::Set(set) => {
                let mut new = Set::new();
                for v in set.into_iter() {
                    let v = self.instantiate_value(v, tmp_tv_cache, loc)?;
                    new.insert(v);
                }
                Ok(ValueObj::Set(new))
            }
            ValueObj::Dict(dict) => {
                let mut new = Dict::new();
                for (k, v) in dict.into_iter() {
                    let k = self.instantiate_value(k, tmp_tv_cache, loc)?;
                    let v = self.instantiate_value(v, tmp_tv_cache, loc)?;
                    new.insert(k, v);
                }
                Ok(ValueObj::Dict(new))
            }
            ValueObj::Record(rec) => {
                let mut new = Dict::new();
                for (k, v) in rec.into_iter() {
                    let v = self.instantiate_value(v, tmp_tv_cache, loc)?;
                    new.insert(k, v);
                }
                Ok(ValueObj::Record(new))
            }
            ValueObj::DataClass { name, fields } => {
                let mut new = Dict::new();
                for (k, v) in fields.into_iter() {
                    let v = self.instantiate_value(v, tmp_tv_cache, loc)?;
                    new.insert(k, v);
                }
                Ok(ValueObj::DataClass { name, fields: new })
            }
            ValueObj::Int(_)
            | ValueObj::Nat(_)
            | ValueObj::Ratio(..)
            | ValueObj::Float(_)
            | ValueObj::Str(_)
            | ValueObj::Bool(_)
            | ValueObj::Code(_)
            | ValueObj::None
            | ValueObj::Ellipsis
            | ValueObj::Inf
            | ValueObj::NegInf
            | ValueObj::NotImplemented
            | ValueObj::Failure => Ok(value),
        }
    }

    /// 'T -> ?T (quantified to free)
    fn instantiate_t_inner(
        &self,
        unbound: Type,
        tmp_tv_cache: &mut TyVarCache,
        loc: &impl Locational,
    ) -> TyCheckResult<Type> {
        match unbound {
            FreeVar(fv) if fv.is_linked() => {
                let t = fv.crack().clone();
                self.instantiate_t_inner(t, tmp_tv_cache, loc)
            }
            FreeVar(fv) if fv.is_generalized() => {
                let (name, constr) = (fv.unbound_name().unwrap(), fv.constraint().unwrap());
                if let Some(t) = tmp_tv_cache.get_tyvar(&name) {
                    let t = t.clone();
                    Ok(t)
                } else if let Some(tp) = tmp_tv_cache.get_typaram(&name) {
                    if let Ok(t) = self.convert_tp_into_type(tp.clone()) {
                        Ok(t)
                    } else {
                        todo!(
                            "typaram_insts: {}\ntyvar_insts:{}\n{tp}",
                            tmp_tv_cache.typaram_instances,
                            tmp_tv_cache.tyvar_instances,
                        )
                    }
                } else {
                    let varname = VarName::from_str(name.clone());
                    if tmp_tv_cache.appeared(&name) {
                        let tyvar = named_free_var(name.clone(), self.level, Constraint::Uninited);
                        tmp_tv_cache.dummy_push_or_init_tyvar(&varname, &tyvar, self);
                        return Ok(tyvar);
                    }
                    let scope = self.tv_cache.as_ref().filter(|_| !tmp_tv_cache.is_bound);
                    if let Some(tv_ctx) = scope {
                        if let Some(t) = tv_ctx.get_tyvar(&name) {
                            return Ok(t.clone());
                        } else if let Some(tp) = tv_ctx.get_typaram(&name) {
                            if let Ok(t) = self.convert_tp_into_type(tp.clone()) {
                                return Ok(t);
                            } else {
                                todo!(
                                    "typaram_insts: {}\ntyvar_insts:{}\n{tp}",
                                    tmp_tv_cache.typaram_instances,
                                    tmp_tv_cache.tyvar_instances,
                                )
                            }
                        }
                    }
                    tmp_tv_cache.push_appeared(name.clone());
                    let constr = tmp_tv_cache.instantiate_constraint(constr, self, loc)?;
                    let tyvar = named_free_var(name.clone(), self.level, constr);
                    tmp_tv_cache.dummy_push_or_init_tyvar(&varname, &tyvar, self);
                    Ok(tyvar)
                }
            }
            FreeVar(fv) => {
                if let Some((sub, sup)) = fv.get_subsup() {
                    let sub = if sub.is_recursive() {
                        sub
                    } else {
                        self.instantiate_t_inner(sub, tmp_tv_cache, loc)?
                    };
                    let sup = if sup.is_recursive() {
                        sup
                    } else {
                        self.instantiate_t_inner(sup, tmp_tv_cache, loc)?
                    };
                    let new_constraint = Constraint::new_sandwiched(sub, sup);
                    let ty = FreeVar(fv.clone());
                    ty.update_constraint(new_constraint, None, true);
                } else if let Some(ty) = fv.get_type() {
                    let ty = if ty.is_recursive() {
                        ty
                    } else {
                        self.instantiate_t_inner(ty, tmp_tv_cache, loc)?
                    };
                    let new_constraint = Constraint::new_type_of(ty);
                    let ty = FreeVar(fv.clone());
                    ty.update_constraint(new_constraint, None, true);
                }
                Ok(Type::FreeVar(fv))
            }
            Refinement(mut refine) => {
                refine.t = Box::new(self.instantiate_t_inner(*refine.t, tmp_tv_cache, loc)?);
                refine.pred = Box::new(self.instantiate_pred(*refine.pred, tmp_tv_cache, loc)?);
                Ok(Type::Refinement(refine))
            }
            Subr(mut subr) => {
                for pt in subr.non_default_params.iter_mut() {
                    *pt.typ_mut() =
                        self.instantiate_t_inner(mem::take(pt.typ_mut()), tmp_tv_cache, loc)?;
                }
                if let Some(var) = subr.var_params.as_mut() {
                    *var.typ_mut() =
                        self.instantiate_t_inner(mem::take(var.typ_mut()), tmp_tv_cache, loc)?;
                }
                for pt in subr.default_params.iter_mut() {
                    *pt.typ_mut() =
                        self.instantiate_t_inner(mem::take(pt.typ_mut()), tmp_tv_cache, loc)?;
                    if let Some(default) = pt.default_typ_mut() {
                        *default =
                            self.instantiate_t_inner(mem::take(default), tmp_tv_cache, loc)?;
                    }
                }
                if let Some(kw_var) = subr.kw_var_params.as_mut() {
                    *kw_var.typ_mut() =
                        self.instantiate_t_inner(mem::take(kw_var.typ_mut()), tmp_tv_cache, loc)?;
                    if let Some(default) = kw_var.default_typ_mut() {
                        *default =
                            self.instantiate_t_inner(mem::take(default), tmp_tv_cache, loc)?;
                    }
                }
                let return_t = self.instantiate_t_inner(*subr.return_t, tmp_tv_cache, loc)?;
                let res = subr_t(
                    subr.kind,
                    subr.non_default_params,
                    subr.var_params.map(|p| *p),
                    subr.default_params,
                    subr.kw_var_params.map(|p| *p),
                    return_t,
                );
                Ok(res)
            }
            Quantified(subr) => self.instantiate_t_inner(*subr, tmp_tv_cache, loc),
            Record(mut dict) => {
                for v in dict.values_mut() {
                    *v = self.instantiate_t_inner(mem::take(v), tmp_tv_cache, loc)?;
                }
                Ok(Type::Record(dict))
            }
            NamedTuple(mut tup) => {
                for (_, v) in tup.iter_mut() {
                    *v = self.instantiate_t_inner(mem::take(v), tmp_tv_cache, loc)?;
                }
                Ok(Type::NamedTuple(tup))
            }
            Ref(t) => {
                let t = self.instantiate_t_inner(*t, tmp_tv_cache, loc)?;
                Ok(ref_(t))
            }
            RefMut { before, after } => {
                let before = self.instantiate_t_inner(*before, tmp_tv_cache, loc)?;
                let after = after
                    .map(|aft| self.instantiate_t_inner(*aft, tmp_tv_cache, loc))
                    .transpose()?;
                Ok(ref_mut(before, after))
            }
            Proj { lhs, rhs } => {
                let lhs = self.instantiate_t_inner(*lhs, tmp_tv_cache, loc)?;
                Ok(proj(lhs, rhs))
            }
            ProjCall {
                lhs,
                attr_name,
                mut args,
            } => {
                let lhs = self.instantiate_tp(*lhs, tmp_tv_cache, loc)?;
                for arg in args.iter_mut() {
                    *arg = self.instantiate_tp(mem::take(arg), tmp_tv_cache, loc)?;
                }
                Ok(proj_call(lhs, attr_name, args))
            }
            Poly { name, mut params } => {
                for param in params.iter_mut() {
                    *param = self.instantiate_tp(mem::take(param), tmp_tv_cache, loc)?;
                }
                Ok(poly(name, params))
            }
            Structural(t) => {
                // Structural types may have recursive structures
                set_recursion_limit!(Ok(Structural(t)), 128);
                let t = self.instantiate_t_inner(*t, tmp_tv_cache, loc)?;
                Ok(t.structuralize())
            }
            And(tys, _) => {
                let mut new_tys = vec![];
                for ty in tys {
                    new_tys.push(self.instantiate_t_inner(ty, tmp_tv_cache, loc)?);
                }
                Ok(new_tys
                    .into_iter()
                    .fold(Obj, |l, r| self.intersection(&l, &r)))
            }
            Or(tys) => {
                let mut new_tys = vec![];
                for ty in tys {
                    new_tys.push(self.instantiate_t_inner(ty, tmp_tv_cache, loc)?);
                }
                Ok(new_tys.into_iter().fold(Never, |l, r| self.union(&l, &r)))
            }
            Not(ty) => {
                let ty = self.instantiate_t_inner(*ty, tmp_tv_cache, loc)?;
                Ok(self.complement(&ty))
            }
            Guard(guard) => {
                let to = self.instantiate_t_inner(*guard.to, tmp_tv_cache, loc)?;
                Ok(Type::Guard(GuardType::new(
                    guard.namespace,
                    *guard.target,
                    to,
                )))
            }
            Bounded { sub, sup } => {
                let sub = self.instantiate_t_inner(*sub, tmp_tv_cache, loc)?;
                let sup = self.instantiate_t_inner(*sup, tmp_tv_cache, loc)?;
                Ok(bounded(sub, sup))
            }
            Callable { param_ts, return_t } => {
                let param_ts = param_ts
                    .into_iter()
                    .map(|t| self.instantiate_t_inner(t, tmp_tv_cache, loc))
                    .collect::<TyCheckResult<_>>()?;
                let return_t = self.instantiate_t_inner(*return_t, tmp_tv_cache, loc)?;
                Ok(callable(param_ts, return_t))
            }
            mono_type_pattern!() => Ok(unbound),
        }
    }

    pub(crate) fn instantiate(&self, quantified: Type, callee: &hir::Expr) -> TyCheckResult<Type> {
        match quantified {
            FreeVar(fv) if fv.is_linked() => {
                let t = fv.crack().clone();
                self.instantiate(t, callee)
            }
            And(tys, _idx) => {
                let tys = tys
                    .into_iter()
                    .map(|t| self.instantiate(t, callee))
                    .collect::<TyCheckResult<Vec<_>>>()?;
                Ok(tys.into_iter().fold(Obj, |l, r| l & r))
            }
            Quantified(quant) => {
                let mut tmp_tv_cache = TyVarCache::of_quantified(self.level, self);
                let ty = self.instantiate_t_inner(*quant, &mut tmp_tv_cache, callee)?;
                if let Some(self_t) = ty.self_t() {
                    self.self_unify(
                        callee.ref_t(),
                        self_t,
                        &ty,
                        callee,
                        Some(&Str::ever("self")),
                    )?;
                }
                if DEBUG_MODE && ty.has_qvar() {
                    panic!("{ty} has qvar")
                }
                Ok(ty)
            }
            // HACK: {op: |T|(T -> T) | op == F} => ?T -> ?T
            Refinement(refine) if refine.t.is_quantified_subr() => {
                let t = self.instantiate(*refine.t, callee)?;
                match &t {
                    Type::Subr(subr) => {
                        if let Some(self_t) = subr.self_t() {
                            self.self_unify(
                                callee.ref_t(),
                                self_t,
                                &t,
                                callee,
                                Some(&Str::ever("self")),
                            )?;
                        }
                    }
                    Type::And(tys, _) => {
                        for ty in tys {
                            if let Some(self_t) = ty.self_t() {
                                self.self_unify(
                                    callee.ref_t(),
                                    self_t,
                                    ty,
                                    callee,
                                    Some(&Str::ever("self")),
                                )?;
                            }
                        }
                    }
                    other => unreachable!("{other}"),
                }
                Ok(t)
            }
            Subr(subr) if subr.has_qvar() => {
                log!(err "{subr} has qvar");
                self.instantiate(Type::Subr(subr).quantify(), callee)
            }
            // There are no quantified types inside normal types (rank-0 types) due to the rank-1 restriction
            // rank-1制限により、通常の型(rank-0型)の内側に量化型は存在しない
            other => Ok(other),
        }
    }

    pub(crate) fn instantiate_dummy(&self, quantified: Type) -> TyCheckResult<Type> {
        match quantified {
            FreeVar(fv) if fv.is_linked() => {
                let t = fv.crack().clone();
                self.instantiate_dummy(t)
            }
            And(tys, _) => {
                let tys = tys
                    .into_iter()
                    .map(|t| self.instantiate_dummy(t))
                    .collect::<TyCheckResult<Vec<_>>>()?;
                Ok(tys.into_iter().fold(Obj, |l, r| l & r))
            }
            Quantified(quant) => {
                let mut tmp_tv_cache = TyVarCache::of_quantified(self.level, self);
                let ty = self.instantiate_t_inner(*quant, &mut tmp_tv_cache, &())?;
                if DEBUG_MODE && ty.has_qvar() {
                    panic!("{ty} has qvar")
                }
                Ok(ty)
            }
            Refinement(refine) if refine.t.is_quantified_subr() => {
                let quant = enum_unwrap!(*refine.t, Type::Quantified);
                let mut tmp_tv_cache = TyVarCache::of_quantified(self.level, self);
                self.instantiate_t_inner(*quant, &mut tmp_tv_cache, &())
            }
            _other => unreachable_error!(TyCheckErrors, TyCheckError, self),
        }
    }

    pub(crate) fn instantiate_def_type(&self, typ: &Type) -> TyCheckResult<Type> {
        let mut tv_cache = TyVarCache::new(self.level, self);
        self.instantiate_t_inner(typ.clone(), &mut tv_cache, &())
    }

    /// Specialize a quantified type with explicit type arguments (`id|Int|` → `Int -> Int`).
    ///
    /// Type variables that are not applied explicitly are re-quantified, so that a partially
    /// applied type (`f|Int|` of `f|T, U|`) is still polymorphic in the remaining variables.
    ///
    /// FIXME: positional type arguments are matched in the order the type variables first appear
    /// in the signature, which is not necessarily the declaration order of `|T, U|`
    /// (`Type::Quantified` does not keep it). Use `f|T := Int|` when the order matters.
    pub(crate) fn instantiate_type_app(
        &self,
        quantified: Type,
        args: &[ExplicitTypeArg],
        callee_name: &str,
        loc: &impl Locational,
    ) -> TyCheckResult<Type> {
        // e.g. an erroneous `f|<: T|`: keep the type as it is (the error is reported by the caller)
        if args.is_empty() {
            return Ok(quantified);
        }
        let inner = Self::peel_quantified(quantified);
        // the callee is already erroneous: do not report a second, misleading error
        if inner.is_failure() {
            return Ok(inner);
        }
        if !inner.has_qvar() {
            return Err(TyCheckErrors::from(TyCheckError::too_many_type_args_error(
                self.cfg.input.clone(),
                line!() as usize,
                loc.loc(),
                callee_name,
                self.caused_by(),
                0,
                args.len(),
            )));
        }
        let mut tmp_tv_cache = TyVarCache::new(self.level, self);
        let inst = self.instantiate_t_inner(inner, &mut tmp_tv_cache, loc)?;
        let mut assigned = Set::<Str>::new();
        let mut pos_cursor = 0usize;
        for arg in args {
            let name = if let Some(name) = &arg.name {
                name.clone()
            } else {
                loop {
                    let Some(next) = tmp_tv_cache.ordered_names.get(pos_cursor) else {
                        return Err(TyCheckErrors::from(TyCheckError::too_many_type_args_error(
                            self.cfg.input.clone(),
                            line!() as usize,
                            arg.loc,
                            callee_name,
                            self.caused_by(),
                            tmp_tv_cache.ordered_names.len(),
                            args.len(),
                        )));
                    };
                    pos_cursor += 1;
                    let next_name = next.inspect().clone();
                    if !assigned.contains(&next_name) {
                        break next_name;
                    }
                }
            };
            if !assigned.insert(name.clone()) {
                return Err(TyCheckErrors::from(TyCheckError::syntax_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    arg.loc,
                    self.caused_by(),
                    format!("type variable `{name}` is specified more than once"),
                    None,
                )));
            }
            if let Some(tv) = tmp_tv_cache.get_tyvar(&name).cloned() {
                self.bind_explicit_type_arg(&tv, &arg.typ, &arg.loc, &name)?;
            } else if let Some(tp) = tmp_tv_cache.get_typaram(&name).cloned() {
                if let Ok(tv) = <&Type>::try_from(&tp) {
                    self.bind_explicit_type_arg(tv, &arg.typ, &arg.loc, &name)?;
                } else {
                    tp.destructive_link(&TyParam::t(arg.typ.clone()));
                }
            } else {
                return Err(TyCheckErrors::from(TyCheckError::no_var_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    arg.loc,
                    self.caused_by(),
                    &name,
                    self.get_similar_name(&name),
                )));
            }
        }
        Ok(self.requantify_rest(inst, &tmp_tv_cache, &assigned))
    }

    /// Generalize the type variables that were not given explicitly and re-quantify the type.
    /// Without this, `g = f|Int|` (`f|T, U|`) would leak `?U` and get fixed at the first call.
    fn requantify_rest(&self, inst: Type, tv_cache: &TyVarCache, assigned: &Set<Str>) -> Type {
        let mut generalized = false;
        for name in tv_cache.ordered_names.iter() {
            if assigned.contains(name.inspect()) {
                continue;
            }
            if let Some(tv) = tv_cache.get_tyvar(name.inspect()) {
                if let Ok(fv) = <&FreeTyVar>::try_from(tv)
                    && !fv.is_linked()
                    && !fv.is_generalized()
                {
                    fv.generalize();
                    generalized = true;
                }
            } else if let Some(tp) = tv_cache.get_typaram(name.inspect())
                && let Ok(fv) = <&FreeTyParam>::try_from(tp)
                && !fv.is_linked()
                && !fv.is_generalized()
            {
                fv.generalize();
                generalized = true;
            }
        }
        if generalized && inst.is_subr() && inst.has_qvar() {
            inst.quantify()
        } else {
            inst
        }
    }

    fn peel_quantified(t: Type) -> Type {
        match t {
            FreeVar(fv) if fv.is_linked() => Self::peel_quantified(fv.crack().clone()),
            Quantified(quant) => *quant,
            Refinement(refine) if refine.t.is_quantified_subr() => Self::peel_quantified(*refine.t),
            other => other,
        }
    }

    fn bind_explicit_type_arg(
        &self,
        instance: &Type,
        provided: &Type,
        loc: &impl Locational,
        name: &str,
    ) -> TyCheckResult<()> {
        let name = Str::rc(name);
        // `sub_unify` would report the bound as the (unresolved) type variable itself,
        // so check a concrete bound (`|T <: Int|`) here to name the expected type.
        if let Some(sup) = instance.get_super()
            && sup != Obj
            && !sup.has_unbound_var()
            && !self.subtype_of(provided, &sup)
        {
            return Err(TyCheckErrors::from(TyCheckError::type_mismatch_error(
                self.cfg.input.clone(),
                line!() as usize,
                loc.loc(),
                self.caused_by(),
                &name,
                None,
                &sup,
                provided,
                None,
                None,
            )));
        }
        self.sub_unify(provided, instance, loc, Some(&name))?;
        if instance.is_unbound_var() {
            instance.destructive_link(provided);
        }
        Ok(())
    }
}
