//! defines `ValueObj` (used in the compiler, VM).
//!
//! コンパイラ、VM等で使われる(データも保持した)値オブジェクトを定義する
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Add, Deref, Div, Mul, Neg, Rem, Sub};
use std::sync::Arc;

use erg_common::consts::DEBUG_MODE;
use erg_common::dict::Dict;
use erg_common::error::{ErrorCore, ErrorKind, Location, SubMessage};
use erg_common::fresh::FRESH_GEN;
use erg_common::io::Input;
use erg_common::python_util::PythonVersion;
use erg_common::serialize::*;
use erg_common::set::Set;
use erg_common::traits::LimitedDisplay;
use erg_common::{ArcArray, Str};
use erg_common::{dict, fmt_iter, log, switch_lang};
use erg_parser::ast::{ConstArgs, ConstExpr};

use crate::context::Context;
use crate::context::eval::type_from_token_kind;

use self::value_set::inner_class;

use super::codeobj::{CodeObj, tuple_into_bytes};
use super::constructors::{dict_t, list_t, poly, refinement, set_t, tuple_t, unsized_list_t};
use super::free::{Constraint, FreeTyVar, HasLevel};
use super::typaram::{IntervalOp, OpKind, TyParam};
use super::{CONTAINER_OMIT_THRESHOLD, GENERIC_LEVEL, STR_OMIT_THRESHOLD};
use super::{ConstSubr, Field, HasType, Predicate, SharedFrees, Type};

pub struct EvalValueError {
    pub core: Box<ErrorCore>,
    pub value: Option<ValueObj>,
    /// The call is well-formed and the program will run; only *folding* it
    /// failed, because the result has no compile-time representation
    /// (`pow(2, 10000)` does not fit an `Int`). A context that does not need a
    /// constant drops this and leaves the call to run time, and one that does
    /// reports it as "cannot be folded", not as a missing feature.
    pub not_foldable: bool,
}

impl From<ErrorCore> for EvalValueError {
    fn from(core: ErrorCore) -> Self {
        Self {
            core: Box::new(core),
            value: None,
            not_foldable: false,
        }
    }
}

impl From<EvalValueError> for ErrorCore {
    fn from(err: EvalValueError) -> Self {
        *err.core
    }
}

impl EvalValueError {
    /// `what` could not be folded because of `why`. Not an error on its own:
    /// see the `not_foldable` field.
    pub fn not_foldable(what: impl std::fmt::Display, why: impl std::fmt::Display) -> Self {
        let mut err = Self::from(ErrorCore::new(
            vec![SubMessage::only_loc(Location::Unknown)],
            format!("cannot fold `{what}`: {why}"),
            line!() as usize,
            ErrorKind::NotConstExpr,
            Location::Unknown,
        ));
        err.not_foldable = true;
        err
    }

    pub fn feature_error(_input: Input, loc: Location, name: &str, caused_by: String) -> Self {
        Self::from(ErrorCore::new(
            vec![],
            format!("{name} is not supported yet: {caused_by}"),
            0,
            ErrorKind::FeatureError,
            loc,
        ))
    }
}

pub type EvalValueResult<T> = Result<T, EvalValueError>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClassTypeObj {
    pub t: Type,
    pub base: Option<Box<TypeObj>>,
    pub impls: Option<Box<TypeObj>>,
    pub inited: bool,
}

impl ClassTypeObj {
    pub fn new(t: Type, base: Option<TypeObj>, impls: Option<TypeObj>, inited: bool) -> Self {
        Self {
            t,
            base: base.map(Box::new),
            impls: impls.map(Box::new),
            inited,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InheritedTypeObj {
    pub t: Type,
    pub sup: Box<TypeObj>,
    pub impls: Option<Box<TypeObj>>,
    pub additional: Option<Box<TypeObj>>,
}

impl InheritedTypeObj {
    pub fn new(t: Type, sup: TypeObj, impls: Option<TypeObj>, additional: Option<TypeObj>) -> Self {
        Self {
            t,
            sup: Box::new(sup),
            impls: impls.map(Box::new),
            additional: additional.map(Box::new),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TraitTypeObj {
    pub t: Type,
    pub requires: Box<TypeObj>,
    pub impls: Option<Box<TypeObj>>,
    pub inited: bool,
}

impl TraitTypeObj {
    pub fn new(t: Type, requires: TypeObj, impls: Option<TypeObj>, inited: bool) -> Self {
        Self {
            t,
            requires: Box::new(requires),
            impls: impls.map(Box::new),
            inited,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SubsumedTypeObj {
    pub t: Type,
    pub sup: Box<TypeObj>,
    pub impls: Option<Box<TypeObj>>,
    pub additional: Option<Box<TypeObj>>,
}

impl SubsumedTypeObj {
    pub fn new(t: Type, sup: TypeObj, impls: Option<TypeObj>, additional: Option<TypeObj>) -> Self {
        Self {
            t,
            sup: Box::new(sup),
            impls: impls.map(Box::new),
            additional: additional.map(Box::new),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UnionTypeObj {
    pub t: Type,
    pub lhs: Box<TypeObj>,
    pub rhs: Box<TypeObj>,
}

impl UnionTypeObj {
    pub fn new(t: Type, lhs: TypeObj, rhs: TypeObj) -> Self {
        Self {
            t,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IntersectionTypeObj {
    pub t: Type,
    pub lhs: Box<TypeObj>,
    pub rhs: Box<TypeObj>,
}

impl IntersectionTypeObj {
    pub fn new(t: Type, lhs: TypeObj, rhs: TypeObj) -> Self {
        Self {
            t,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StructuralTypeObj {
    pub t: Type,
    pub base: Box<TypeObj>,
}

impl StructuralTypeObj {
    pub fn new(t: Type, base: TypeObj) -> Self {
        Self {
            t,
            base: Box::new(base),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PatchObj {
    pub t: Type,
    pub base: Box<TypeObj>,
    pub impls: Option<Box<TypeObj>>,
}

impl PatchObj {
    pub fn new(t: Type, base: TypeObj, impls: Option<TypeObj>) -> Self {
        Self {
            t,
            base: Box::new(base),
            impls: impls.map(Box::new),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum GenTypeObj {
    Class(ClassTypeObj),
    Subclass(InheritedTypeObj),
    Trait(TraitTypeObj),
    Subtrait(SubsumedTypeObj),
    Structural(StructuralTypeObj),
    Union(UnionTypeObj),
    Intersection(IntersectionTypeObj),
    Patch(PatchObj),
}

impl fmt::Display for GenTypeObj {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if DEBUG_MODE {
            write!(f, "<")?;
        }
        self.typ().fmt(f)?;
        if DEBUG_MODE {
            write!(f, ">")?;
        }
        Ok(())
    }
}

impl LimitedDisplay for GenTypeObj {
    fn limited_fmt<W: std::fmt::Write>(&self, f: &mut W, limit: isize) -> std::fmt::Result {
        if DEBUG_MODE {
            write!(f, "<")?;
        }
        self.typ().limited_fmt(f, limit)?;
        if DEBUG_MODE {
            write!(f, ">")?;
        }
        Ok(())
    }
}

impl GenTypeObj {
    pub fn class(t: Type, require: Option<TypeObj>, impls: Option<TypeObj>, inited: bool) -> Self {
        GenTypeObj::Class(ClassTypeObj::new(t, require, impls, inited))
    }

    pub fn inherited(
        t: Type,
        sup: TypeObj,
        impls: Option<TypeObj>,
        additional: Option<TypeObj>,
    ) -> Self {
        GenTypeObj::Subclass(InheritedTypeObj::new(t, sup, impls, additional))
    }

    pub fn trait_(t: Type, require: TypeObj, impls: Option<TypeObj>, inited: bool) -> Self {
        GenTypeObj::Trait(TraitTypeObj::new(t, require, impls, inited))
    }

    pub fn patch(t: Type, base: TypeObj, impls: Option<TypeObj>) -> Self {
        GenTypeObj::Patch(PatchObj::new(t, base, impls))
    }

    pub fn subsumed(
        t: Type,
        sup: TypeObj,
        impls: Option<TypeObj>,
        additional: Option<TypeObj>,
    ) -> Self {
        GenTypeObj::Subtrait(SubsumedTypeObj::new(t, sup, impls, additional))
    }

    pub fn union(t: Type, lhs: TypeObj, rhs: TypeObj) -> Self {
        GenTypeObj::Union(UnionTypeObj::new(t, lhs, rhs))
    }

    pub fn intersection(t: Type, lhs: TypeObj, rhs: TypeObj) -> Self {
        GenTypeObj::Intersection(IntersectionTypeObj::new(t, lhs, rhs))
    }

    pub fn structural(t: Type, type_: TypeObj) -> Self {
        GenTypeObj::Structural(StructuralTypeObj::new(t, type_))
    }

    pub fn is_inited(&self) -> bool {
        match self {
            Self::Class(class) => class.inited,
            Self::Trait(trait_) => trait_.inited,
            // a structural trait is inited iff the wrapped trait is inited
            // (`T = Structural Trait {...}` is pre-registered uninited, like a plain trait)
            Self::Structural(structural) => match structural.base.as_ref() {
                TypeObj::Generated(generator) => generator.is_inited(),
                _ => true,
            },
            _ => true,
        }
    }

    pub fn base_or_sup(&self) -> Option<&TypeObj> {
        match self {
            Self::Class(class) => class.base.as_ref().map(AsRef::as_ref),
            Self::Subclass(subclass) => Some(subclass.sup.as_ref()),
            Self::Trait(trait_) => Some(trait_.requires.as_ref()),
            Self::Subtrait(subtrait) => Some(subtrait.sup.as_ref()),
            Self::Structural(type_) => Some(type_.base.as_ref()),
            Self::Patch(patch) => Some(patch.base.as_ref()),
            _ => None,
        }
    }

    pub fn impls(&self) -> Option<&TypeObj> {
        match self {
            Self::Class(class) => class.impls.as_ref().map(|x| x.as_ref()),
            Self::Subclass(subclass) => subclass.impls.as_ref().map(|x| x.as_ref()),
            Self::Subtrait(subtrait) => subtrait.impls.as_ref().map(|x| x.as_ref()),
            Self::Patch(patch) => patch.impls.as_ref().map(|x| x.as_ref()),
            _ => None,
        }
    }

    pub fn impls_mut(&mut self) -> Option<&mut Option<Box<TypeObj>>> {
        match self {
            Self::Class(class) => Some(&mut class.impls),
            Self::Subclass(subclass) => Some(&mut subclass.impls),
            Self::Subtrait(subtrait) => Some(&mut subtrait.impls),
            Self::Patch(patch) => Some(&mut patch.impls),
            _ => None,
        }
    }

    pub fn additional(&self) -> Option<&TypeObj> {
        match self {
            Self::Subclass(subclass) => subclass.additional.as_ref().map(|x| x.as_ref()),
            Self::Subtrait(subtrait) => subtrait.additional.as_ref().map(|x| x.as_ref()),
            _ => None,
        }
    }

    pub fn meta_type(&self) -> Type {
        match self {
            Self::Class(_) | Self::Subclass(_) => Type::ClassType,
            Self::Trait(_) | Self::Subtrait(_) => Type::TraitType,
            Self::Patch(_) => Type::Patch,
            Self::Structural(_) => Type::Type,
            _ => Type::Type,
        }
    }

    pub fn typ(&self) -> &Type {
        match self {
            Self::Class(class) => &class.t,
            Self::Subclass(subclass) => &subclass.t,
            Self::Trait(trait_) => &trait_.t,
            Self::Subtrait(subtrait) => &subtrait.t,
            Self::Structural(struct_) => &struct_.t,
            Self::Union(union_) => &union_.t,
            Self::Intersection(intersection) => &intersection.t,
            Self::Patch(patch) => &patch.t,
        }
    }

    pub fn typ_mut(&mut self) -> &mut Type {
        match self {
            Self::Class(class) => &mut class.t,
            Self::Subclass(subclass) => &mut subclass.t,
            Self::Trait(trait_) => &mut trait_.t,
            Self::Subtrait(subtrait) => &mut subtrait.t,
            Self::Structural(struct_) => &mut struct_.t,
            Self::Union(union_) => &mut union_.t,
            Self::Intersection(intersection) => &mut intersection.t,
            Self::Patch(patch) => &mut patch.t,
        }
    }

    pub fn into_typ(self) -> Type {
        match self {
            Self::Class(class) => class.t,
            Self::Subclass(subclass) => subclass.t,
            Self::Trait(trait_) => trait_.t,
            Self::Subtrait(subtrait) => subtrait.t,
            Self::Structural(struct_) => struct_.t,
            Self::Union(union_) => union_.t,
            Self::Intersection(intersection) => intersection.t,
            Self::Patch(patch) => patch.t,
        }
    }

    pub fn map_t(&mut self, f: impl FnOnce(Type) -> Type) {
        *self.typ_mut() = f(std::mem::take(self.typ_mut()));
    }

    pub fn map_tp(&mut self, f: &mut impl FnMut(TyParam) -> TyParam, tvs: &SharedFrees) {
        *self.typ_mut() = std::mem::take(self.typ_mut()).map_tp(f, tvs);
    }

    pub fn try_map_t<E>(&mut self, f: impl FnOnce(Type) -> Result<Type, E>) -> Result<(), E> {
        *self.typ_mut() = f(std::mem::take(self.typ_mut()))?;
        Ok(())
    }

    pub fn try_map_tp<E>(
        &mut self,
        f: &mut impl FnMut(TyParam) -> Result<TyParam, E>,
        tvs: &SharedFrees,
    ) -> Result<(), E> {
        *self.typ_mut() = std::mem::take(self.typ_mut()).try_map_tp(f, tvs)?;
        Ok(())
    }
}

#[derive(Clone, Debug, Eq)]
pub enum TypeObj {
    Builtin { t: Type, meta_t: Type },
    Generated(GenTypeObj),
}

impl PartialEq for TypeObj {
    fn eq(&self, other: &Self) -> bool {
        self.typ() == other.typ()
    }
}

impl Hash for TypeObj {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.typ().hash(state);
    }
}

impl fmt::Display for TypeObj {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.limited_fmt(f, <Self as LimitedDisplay>::DEFAULT_LIMIT)
    }
}

impl LimitedDisplay for TypeObj {
    fn limited_fmt<W: std::fmt::Write>(&self, f: &mut W, limit: isize) -> std::fmt::Result {
        match self {
            TypeObj::Builtin { t, .. } => {
                if DEBUG_MODE {
                    write!(f, "<type ")?;
                    t.limited_fmt(f, limit - 1)?;
                    write!(f, ">")
                } else {
                    t.limited_fmt(f, limit - 1)
                }
            }
            TypeObj::Generated(t) => {
                if DEBUG_MODE {
                    write!(f, "<user type ")?;
                    t.limited_fmt(f, limit - 1)?;
                    write!(f, ">")
                } else {
                    t.limited_fmt(f, limit - 1)
                }
            }
        }
    }
}

impl TypeObj {
    pub fn builtin_type(t: Type) -> Self {
        TypeObj::Builtin {
            t,
            meta_t: Type::Type,
        }
    }

    pub fn builtin_trait(t: Type) -> Self {
        TypeObj::Builtin {
            t,
            meta_t: Type::TraitType,
        }
    }

    pub fn is_inited(&self) -> bool {
        match self {
            Self::Builtin { .. } => true,
            Self::Generated(generator) => generator.is_inited(),
        }
    }

    pub fn typ(&self) -> &Type {
        match self {
            TypeObj::Builtin { t, .. } => t,
            TypeObj::Generated(t) => t.typ(),
        }
    }

    pub fn typ_mut(&mut self) -> &mut Type {
        match self {
            TypeObj::Builtin { t, .. } => t,
            TypeObj::Generated(t) => t.typ_mut(),
        }
    }

    pub fn into_typ(self) -> Type {
        match self {
            TypeObj::Builtin { t, .. } => t,
            TypeObj::Generated(t) => t.into_typ(),
        }
    }

    pub fn contains_intersec(&self, other: &Type) -> bool {
        match self {
            TypeObj::Builtin { t, .. } => t.contains_intersec(other),
            TypeObj::Generated(t) => t.typ().contains_intersec(other),
        }
    }

    pub fn map_t(&mut self, f: impl FnOnce(Type) -> Type) {
        match self {
            TypeObj::Builtin { t, .. } => *t = f(std::mem::take(t)),
            TypeObj::Generated(t) => t.map_t(f),
        }
    }

    pub fn map_tp(&mut self, f: &mut impl FnMut(TyParam) -> TyParam, tvs: &SharedFrees) {
        match self {
            TypeObj::Builtin { t, .. } => *t = std::mem::take(t).map_tp(f, tvs),
            TypeObj::Generated(t) => t.map_tp(f, tvs),
        }
    }

    pub fn mapped_t(mut self, f: impl FnOnce(Type) -> Type) -> Self {
        self.map_t(f);
        self
    }

    pub fn mapped_tp(mut self, f: &mut impl FnMut(TyParam) -> TyParam, tvs: &SharedFrees) -> Self {
        self.map_tp(f, tvs);
        self
    }

    pub fn try_map_t<E>(&mut self, f: &mut impl FnMut(Type) -> Result<Type, E>) -> Result<(), E> {
        match self {
            TypeObj::Builtin { t, .. } => {
                *t = f(std::mem::take(t))?;
                Ok(())
            }
            TypeObj::Generated(t) => t.try_map_t(f),
        }
    }

    pub fn try_mapped_t<E>(
        mut self,
        f: &mut impl FnMut(Type) -> Result<Type, E>,
    ) -> Result<Self, E> {
        self.try_map_t(f)?;
        Ok(self)
    }

    pub fn try_map_tp<E>(
        &mut self,
        f: &mut impl FnMut(TyParam) -> Result<TyParam, E>,
        tvs: &SharedFrees,
    ) -> Result<(), E> {
        match self {
            TypeObj::Builtin { t, .. } => {
                *t = std::mem::take(t).try_map_tp(f, tvs)?;
                Ok(())
            }
            TypeObj::Generated(t) => t.try_map_tp(f, tvs),
        }
    }

    pub fn try_mapped_tp<E>(
        mut self,
        f: &mut impl FnMut(TyParam) -> Result<TyParam, E>,
        tvs: &SharedFrees,
    ) -> Result<Self, E> {
        self.try_map_tp(f, tvs)?;
        Ok(self)
    }
}

#[allow(clippy::derive_ord_xor_partial_ord)]
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
#[allow(clippy::derive_ord_xor_partial_ord)]
pub struct Float(f64);

impl fmt::Display for Float {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Eq for Float {}
impl Ord for Float {
    fn cmp(&self, other: &Self) -> Ordering {
        // total_cmp は NaN でも panic せず全順序を返す(partial_cmp().unwrap() は NaN で panic)
        self.0.total_cmp(&other.0)
    }
}

// HACK:
impl Hash for Float {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

impl Deref for Float {
    type Target = f64;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Neg for Float {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}
impl Add for Float {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}
impl Sub for Float {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }
}
impl Mul for Float {
    type Output = Self;
    fn mul(self, other: Self) -> Self {
        Self(self.0 * other.0)
    }
}
impl Div for Float {
    type Output = Self;
    fn div(self, other: Self) -> Self {
        Self(self.0 / other.0)
    }
}
impl Rem for Float {
    type Output = Self;
    fn rem(self, other: Self) -> Self {
        Self(self.0 % other.0)
    }
}

/// 値オブジェクト
/// コンパイル時評価ができ、シリアライズも可能(Typeなどはシリアライズ不可)
#[derive(Clone, Default)]
pub enum ValueObj {
    Int(i64),
    /// An exact rational, kept in lowest terms with a positive denominator.
    ///
    /// `i128`/`u128` rather than `i64`/`u64` because SI-prefix literals reach
    /// `1e+30` and `1e-30` (see `lib/std/unit.er`).
    Ratio(i128, u128),
    Nat(u64),
    Float(Float),
    Str(Str),
    Bool(bool),
    List(ArcArray<ValueObj>),
    UnsizedList(Box<ValueObj>),
    Set(Set<ValueObj>),
    Dict(Dict<ValueObj, ValueObj>),
    Tuple(ArcArray<ValueObj>),
    Record(Dict<Field, ValueObj>),
    DataClass {
        name: Str,
        fields: Dict<Field, ValueObj>,
    },
    Code(Box<CodeObj>),
    Subr(ConstSubr),
    Type(TypeObj),
    None,
    Ellipsis,
    NotImplemented,
    NegInf,
    /// different from `Float.Inf`
    Inf,
    #[default]
    Failure, // placeholder for illegal values
}

#[macro_export]
macro_rules! mono_value_pattern {
    () => {
        $crate::ty::ValueObj::Int(_)
            | $crate::ty::ValueObj::Nat(_)
            | $crate::ty::ValueObj::Ratio(..)
            | $crate::ty::ValueObj::Float(_)
            | $crate::ty::ValueObj::Inf
            | $crate::ty::ValueObj::NegInf
            | $crate::ty::ValueObj::Bool(_)
            | $crate::ty::ValueObj::Str(_)
            | $crate::ty::ValueObj::Code(_)
            | $crate::ty::ValueObj::None
            | $crate::ty::ValueObj::NotImplemented
            | $crate::ty::ValueObj::Ellipsis
            | $crate::ty::ValueObj::Failure
    };
    (-Failure) => {
        $crate::ty::ValueObj::Int(_)
            | $crate::ty::ValueObj::Nat(_)
            | $crate::ty::ValueObj::Ratio(..)
            | $crate::ty::ValueObj::Float(_)
            | $crate::ty::ValueObj::Inf
            | $crate::ty::ValueObj::NegInf
            | $crate::ty::ValueObj::Bool(_)
            | $crate::ty::ValueObj::Str(_)
            | $crate::ty::ValueObj::Code(_)
            | $crate::ty::ValueObj::None
            | $crate::ty::ValueObj::NotImplemented
            | $crate::ty::ValueObj::Ellipsis
    };
}

/// The exact decimal expansion of `num`/`den`, or `None` when there is none.
///
/// A rational in lowest terms is a finite decimal exactly when its denominator
/// is `2^a * 5^b`, and the digits are then `num * 10^k / den` for
/// `k = max(a, b)`. That is computed as `num * 2^(k - a) * 5^(k - b)`, so the
/// `10^k` -- which can be far larger than either -- is never formed. `None`
/// once even that overflows, which `_erg_ratio.py` mirrors so that a folded
/// constant prints exactly like the expression it was folded from.
fn ratio_decimal(num: i128, den: u128) -> Option<String> {
    // `ratio()` never builds a zero denominator, but a hand-built value would
    // loop below forever, so refuse it rather than trust every caller
    if den == 0 {
        return None;
    }
    let mut rest = den;
    let mut twos = 0;
    while rest.is_multiple_of(2) {
        rest /= 2;
        twos += 1;
    }
    let mut fives = 0;
    while rest.is_multiple_of(5) {
        rest /= 5;
        fives += 1;
    }
    if rest != 1 {
        return None;
    }
    // no forced fractional digit: `Fraction(3)` prints `3`, and the compiler
    // folds an integral rational to a `Nat`/`Int`, which prints the same way
    let k = twos.max(fives);
    if k == 0 {
        return Some(num.to_string());
    }
    let scale = 2i128
        .checked_pow(k - twos)?
        .checked_mul(5i128.checked_pow(k - fives)?)?;
    let digits = num.checked_mul(scale)?;
    let sign = if digits < 0 { "-" } else { "" };
    let digits = format!("{:0>width$}", digits.unsigned_abs(), width = k as usize + 1);
    let (int_part, frac) = digits.split_at(digits.len() - k as usize);
    Some(format!("{sign}{int_part}.{frac}"))
}

impl fmt::Debug for ValueObj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ratio(n, d) => {
                if DEBUG_MODE {
                    write!(f, "Ratio({n}/{d})")
                } else {
                    match ratio_decimal(*n, *d) {
                        Some(decimal) => write!(f, "{decimal}"),
                        None => write!(f, "{n}/{d}"),
                    }
                }
            }
            Self::Int(i) => {
                if DEBUG_MODE {
                    write!(f, "Int({i})")
                } else {
                    write!(f, "{i}")
                }
            }
            Self::Nat(n) => {
                if DEBUG_MODE {
                    write!(f, "Nat({n})")
                } else {
                    write!(f, "{n}")
                }
            }
            Self::Float(fl) => {
                // Rust omits the `.0` of an integral float, so add it back. The
                // test has to be exact: `fract()` is negative for a negative
                // float and tiny for a small one, so a tolerance here would
                // print -1.75 as -1.8 and 6.6e-34 as 0.0.
                if fl.fract() == 0.0 {
                    write!(f, "{fl:.1}")?;
                } else {
                    write!(f, "{fl}")?;
                }
                if DEBUG_MODE {
                    write!(f, "f64")?;
                }
                Ok(())
            }
            Self::Str(s) => write!(f, "\"{}\"", s.escape()),
            Self::Bool(b) => {
                if *b {
                    write!(f, "True")
                } else {
                    write!(f, "False")
                }
            }
            Self::List(lis) => write!(f, "[{}]", fmt_iter(lis.iter())),
            Self::UnsizedList(elem) => write!(f, "[{elem}; _]"),
            Self::Dict(dict) => {
                write!(f, "{{")?;
                for (i, (k, v)) in dict.iter().enumerate() {
                    if i != 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k}: {v}")?;
                }
                write!(f, "}}")
            }
            Self::Tuple(tup) => write!(f, "({})", fmt_iter(tup.iter())),
            Self::Set(st) => write!(f, "{{{}}}", fmt_iter(st.iter())),
            Self::Code(code) => write!(f, "{code}"),
            Self::Record(rec) => {
                write!(f, "{{")?;
                for (i, (k, v)) in rec.iter().enumerate() {
                    if i != 0 {
                        write!(f, "; ")?;
                    }
                    write!(f, "{k} = {v}")?;
                }
                write!(f, "}}")
            }
            Self::DataClass { name, fields } => {
                write!(f, "{name} {{")?;
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i != 0 {
                        write!(f, "; ")?;
                    }
                    write!(f, "{k} = {v}")?;
                }
                write!(f, "}}")
            }
            Self::Subr(subr) => subr.fmt(f),
            Self::Type(t) => t.fmt(f),
            Self::None => write!(f, "None"),
            Self::Ellipsis => write!(f, "Ellipsis"),
            Self::NotImplemented => write!(f, "NotImplemented"),
            Self::NegInf => write!(f, "-Inf"),
            Self::Inf => write!(f, "Inf"),
            Self::Failure => write!(f, "<failure>"),
        }
    }
}

impl fmt::Display for ValueObj {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // as `Ratio.__str__` prints it (lib/core/_erg_ratio.py)
            Self::Ratio(n, d) => match ratio_decimal(*n, *d) {
                Some(decimal) => write!(f, "{decimal}"),
                None => write!(f, "{n}/{d}"),
            },
            Self::Int(i) => {
                if DEBUG_MODE {
                    write!(f, "Int({i})")
                } else {
                    write!(f, "{i}")
                }
            }
            Self::Nat(n) => {
                if DEBUG_MODE {
                    write!(f, "Nat({n})")
                } else {
                    write!(f, "{n}")
                }
            }
            Self::Float(fl) => {
                // Rust omits the `.0` of an integral float, so add it back. The
                // test has to be exact: `fract()` is negative for a negative
                // float and tiny for a small one, so a tolerance here would
                // print -1.75 as -1.8 and 6.6e-34 as 0.0.
                if fl.fract() == 0.0 {
                    write!(f, "{fl:.1}")?;
                } else {
                    write!(f, "{fl}")?;
                }
                if DEBUG_MODE {
                    write!(f, "f64")?;
                }
                Ok(())
            }
            Self::Str(s) => write!(f, "\"{}\"", s.escape()),
            Self::Bool(b) => {
                if *b {
                    write!(f, "True")
                } else {
                    write!(f, "False")
                }
            }
            Self::List(lis) => write!(f, "[{}]", fmt_iter(lis.iter())),
            Self::UnsizedList(elem) => write!(f, "[{elem}; _]"),
            Self::Dict(dict) => {
                write!(f, "{{")?;
                for (i, (k, v)) in dict.iter().enumerate() {
                    if i != 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k}: {v}")?;
                }
                write!(f, "}}")
            }
            Self::Tuple(tup) => write!(f, "({})", fmt_iter(tup.iter())),
            Self::Set(st) => write!(f, "{{{}}}", fmt_iter(st.iter())),
            Self::Code(code) => write!(f, "{code}"),
            Self::Record(rec) => {
                write!(f, "{{")?;
                for (i, (k, v)) in rec.iter().enumerate() {
                    if i != 0 {
                        write!(f, "; ")?;
                    }
                    write!(f, "{k} = {v}")?;
                }
                write!(f, "}}")
            }
            Self::DataClass { name, fields } => {
                write!(f, "{name} {{")?;
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i != 0 {
                        write!(f, "; ")?;
                    }
                    write!(f, "{k} = {v}")?;
                }
                write!(f, "}}")
            }
            Self::Subr(subr) => subr.fmt(f),
            Self::Type(t) => t.fmt(f),
            Self::None => write!(f, "None"),
            Self::Ellipsis => write!(f, "Ellipsis"),
            Self::NotImplemented => write!(f, "NotImplemented"),
            Self::NegInf => write!(f, "-Inf"),
            Self::Inf => write!(f, "Inf"),
            Self::Failure => write!(f, "<failure>"),
        }
    }
}

impl LimitedDisplay for ValueObj {
    fn limited_fmt<W: std::fmt::Write>(&self, f: &mut W, limit: isize) -> std::fmt::Result {
        if limit == 0 {
            return write!(f, "...");
        }
        match self {
            Self::Str(s) => {
                if limit.is_positive() && s.len() >= STR_OMIT_THRESHOLD {
                    write!(f, "\"(...)\"")
                } else {
                    write!(f, "\"{}\"", s.escape())
                }
            }
            Self::List(lis) => {
                write!(f, "[")?;
                for (i, item) in lis.iter().enumerate() {
                    if i != 0 {
                        write!(f, ", ")?;
                    }
                    if limit.is_positive() && i >= CONTAINER_OMIT_THRESHOLD {
                        write!(f, "...")?;
                        break;
                    }
                    item.limited_fmt(f, limit - 1)?;
                }
                write!(f, "]")
            }
            Self::Dict(dict) => {
                write!(f, "{{")?;
                for (i, (k, v)) in dict.iter().enumerate() {
                    if i != 0 {
                        write!(f, ", ")?;
                    }
                    if limit.is_positive() && i >= CONTAINER_OMIT_THRESHOLD {
                        write!(f, "...")?;
                        break;
                    }
                    k.limited_fmt(f, limit - 1)?;
                    write!(f, ": ")?;
                    v.limited_fmt(f, limit - 1)?;
                }
                write!(f, "}}")
            }
            Self::Tuple(tup) => {
                write!(f, "(")?;
                for (i, item) in tup.iter().enumerate() {
                    if i != 0 {
                        write!(f, ", ")?;
                    }
                    if limit.is_positive() && i >= CONTAINER_OMIT_THRESHOLD {
                        write!(f, "...")?;
                        break;
                    }
                    item.limited_fmt(f, limit - 1)?;
                }
                write!(f, ")")
            }
            Self::Set(st) => {
                write!(f, "{{")?;
                for (i, item) in st.iter().enumerate() {
                    if i != 0 {
                        write!(f, ", ")?;
                    }
                    if limit.is_positive() && i >= CONTAINER_OMIT_THRESHOLD {
                        write!(f, "...")?;
                        break;
                    }
                    item.limited_fmt(f, limit - 1)?;
                }
                write!(f, "}}")
            }
            Self::Record(rec) => {
                write!(f, "{{")?;
                for (i, (field, v)) in rec.iter().enumerate() {
                    if i != 0 {
                        write!(f, "; ")?;
                    }
                    if limit.is_positive() && i >= CONTAINER_OMIT_THRESHOLD {
                        write!(f, "...")?;
                        break;
                    }
                    write!(f, "{field} = ")?;
                    v.limited_fmt(f, limit - 1)?;
                }
                if rec.is_empty() {
                    write!(f, "=")?;
                }
                write!(f, "}}")
            }
            Self::DataClass { name, fields } => {
                write!(f, "{name} {{")?;
                for (i, (field, v)) in fields.iter().enumerate() {
                    if i != 0 {
                        write!(f, "; ")?;
                    }
                    if limit.is_positive() && i >= CONTAINER_OMIT_THRESHOLD {
                        write!(f, "...")?;
                        break;
                    }
                    write!(f, "{field} = ")?;
                    v.limited_fmt(f, limit - 1)?;
                }
                if fields.is_empty() {
                    write!(f, "=")?;
                }
                write!(f, "}}")
            }
            Self::Type(typ) => typ.limited_fmt(f, limit),
            _ => write!(f, "{self}"),
        }
    }
}

impl PartialEq for ValueObj {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Int(i1), Self::Int(i2)) => i1 == i2,
            (Self::Nat(n1), Self::Nat(n2)) => n1 == n2,
            (Self::Int(i), Self::Nat(n)) | (Self::Nat(n), Self::Int(i)) => {
                *i >= 0 && *i as u64 == *n
            }
            (Self::Ratio(n1, d1), Self::Ratio(n2, d2)) => n1 == n2 && d1 == d2,
            // `Fraction(2, 1) == 2` at run time, so an integral ratio equals the integer
            (Self::Ratio(n, 1), other) | (other, Self::Ratio(n, 1)) => {
                other.as_ratio() == Some((*n, 1))
            }
            (Self::Float(f1), Self::Float(f2)) => f1 == f2,
            (Self::Str(s1), Self::Str(s2)) => s1 == s2,
            (Self::Bool(b1), Self::Bool(b2)) => b1 == b2,
            (Self::List(l1), Self::List(l2)) => l1 == l2,
            (Self::UnsizedList(l1), Self::UnsizedList(l2)) => l1 == l2,
            (Self::Set(s1), Self::Set(s2)) => s1.linear_eq(s2),
            (Self::Dict(d1), Self::Dict(d2)) => d1.linear_eq(d2),
            (Self::Tuple(t1), Self::Tuple(t2)) => t1 == t2,
            (Self::Record(r1), Self::Record(r2)) => r1 == r2,
            (
                Self::DataClass {
                    name: n1,
                    fields: f1,
                },
                Self::DataClass {
                    name: n2,
                    fields: f2,
                },
            ) => n1 == n2 && f1 == f2,
            (Self::Code(c1), Self::Code(c2)) => c1 == c2,
            (Self::Subr(s1), Self::Subr(s2)) => s1 == s2,
            (Self::Type(t1), Self::Type(t2)) => t1 == t2,
            (Self::None, Self::None)
            | (Self::Ellipsis, Self::Ellipsis)
            | (Self::NotImplemented, Self::NotImplemented)
            | (Self::NegInf, Self::NegInf)
            | (Self::Inf, Self::Inf)
            | (Self::Failure, Self::Failure) => true,
            _ => false,
        }
    }
}

impl Eq for ValueObj {}

// `PartialEq` で `Int(n) == Nat(n)`(n >= 0)としているため、
// `a == b ⟹ hash(a) == hash(b)` を満たすには手動実装が必要。
// 非負 `Int` と `Nat` を同一のハッシュに正規化する。
impl std::hash::Hash for ValueObj {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            // 非負 Int と Nat は等値なので同一タグ・同一表現でハッシュ
            Self::Int(i) if *i >= 0 => {
                1u8.hash(state);
                (*i as u64).hash(state);
            }
            Self::Nat(n) => {
                1u8.hash(state);
                n.hash(state);
            }
            Self::Int(i) => {
                0u8.hash(state);
                i.hash(state);
            }
            // `Ratio(n, 1)` compares equal to the integer `n`, so hash it alike
            Self::Ratio(n, 1) if *n < 0 => {
                0u8.hash(state);
                (*n as i64).hash(state);
            }
            // an integral ratio compares equal to the integer, so it must hash alike
            Self::Ratio(n, 1) if *n >= 0 => {
                1u8.hash(state);
                (*n as u64).hash(state);
            }
            Self::Ratio(n, d) => {
                21u8.hash(state);
                n.hash(state);
                d.hash(state);
            }
            Self::Float(f) => {
                2u8.hash(state);
                f.hash(state);
            }
            Self::Str(s) => {
                3u8.hash(state);
                s.hash(state);
            }
            Self::Bool(b) => {
                4u8.hash(state);
                b.hash(state);
            }
            Self::List(l) => {
                5u8.hash(state);
                l.hash(state);
            }
            Self::UnsizedList(l) => {
                6u8.hash(state);
                l.hash(state);
            }
            Self::Set(s) => {
                7u8.hash(state);
                s.hash(state);
            }
            Self::Dict(d) => {
                8u8.hash(state);
                d.hash(state);
            }
            Self::Tuple(t) => {
                9u8.hash(state);
                t.hash(state);
            }
            Self::Record(r) => {
                10u8.hash(state);
                r.hash(state);
            }
            Self::DataClass { name, fields } => {
                11u8.hash(state);
                name.hash(state);
                fields.hash(state);
            }
            Self::Code(c) => {
                12u8.hash(state);
                c.hash(state);
            }
            Self::Subr(s) => {
                13u8.hash(state);
                s.hash(state);
            }
            Self::Type(t) => {
                14u8.hash(state);
                t.hash(state);
            }
            Self::None => 15u8.hash(state),
            Self::Ellipsis => 16u8.hash(state),
            Self::NotImplemented => 17u8.hash(state),
            Self::NegInf => 18u8.hash(state),
            Self::Inf => 19u8.hash(state),
            Self::Failure => 20u8.hash(state),
        }
    }
}

impl Neg for ValueObj {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        match self {
            Self::Int(i) => Self::Int(-i),
            Self::Nat(n) if n <= i64::MAX as u64 => Self::Int(-(n as i64)),
            Self::Nat(n) => panic!("cannot negate Nat({n}): too large for Int(i64)"),
            Self::Float(fl) => Self::Float(-fl),
            Self::Inf => Self::NegInf,
            Self::NegInf => Self::Inf,
            other => panic!("cannot negate {other}"),
        }
    }
}

impl HasLevel for ValueObj {
    fn level(&self) -> Option<usize> {
        match self {
            Self::Type(t) => t.typ().level(),
            Self::List(tps) | Self::Tuple(tps) => tps.iter().filter_map(|tp| tp.level()).min(),
            Self::UnsizedList(tp) => tp.level(),
            Self::Dict(tps) => tps
                .iter()
                .map(|(k, v)| {
                    k.level()
                        .unwrap_or(GENERIC_LEVEL)
                        .min(v.level().unwrap_or(GENERIC_LEVEL))
                })
                .min(),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => rec
                .iter()
                .map(|(_, v)| v.level().unwrap_or(GENERIC_LEVEL))
                .min(),
            Self::Subr(subr) => subr.sig_t().level(),
            Self::Set(tps) => tps.iter().filter_map(|tp| tp.level()).min(),
            mono_value_pattern!() => None,
        }
    }

    fn set_level(&self, level: usize) {
        match self {
            Self::Type(t) => t.typ().set_level(level),
            Self::Dict(tps) => {
                for (k, v) in tps.iter() {
                    k.set_level(level);
                    v.set_level(level);
                }
            }
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                for (_, v) in rec.iter() {
                    v.set_level(level);
                }
            }
            Self::List(tps) => {
                for tp in tps.iter() {
                    tp.set_level(level);
                }
            }
            Self::UnsizedList(tp) => tp.set_level(level),
            Self::Tuple(tps) => {
                for tp in tps.iter() {
                    tp.set_level(level);
                }
            }
            Self::Set(tps) => {
                for tp in tps.iter() {
                    tp.set_level(level);
                }
            }
            Self::Subr(subr) => subr.sig_t().set_level(level),
            mono_value_pattern!() => {}
        }
    }
}

impl From<i32> for ValueObj {
    fn from(item: i32) -> Self {
        if item >= 0 {
            ValueObj::Nat(item as u64)
        } else {
            ValueObj::Int(item as i64)
        }
    }
}

impl From<u64> for ValueObj {
    fn from(item: u64) -> Self {
        ValueObj::Nat(item)
    }
}

impl From<usize> for ValueObj {
    fn from(item: usize) -> Self {
        ValueObj::Nat(item as u64)
    }
}

impl From<f64> for ValueObj {
    fn from(item: f64) -> Self {
        ValueObj::Float(Float(item))
    }
}

impl From<&str> for ValueObj {
    fn from(item: &str) -> Self {
        ValueObj::Str(Str::rc(item))
    }
}

impl From<Str> for ValueObj {
    fn from(item: Str) -> Self {
        ValueObj::Str(item)
    }
}

impl From<String> for ValueObj {
    fn from(item: String) -> Self {
        ValueObj::Str(item.into())
    }
}

impl From<bool> for ValueObj {
    fn from(item: bool) -> Self {
        ValueObj::Bool(item)
    }
}

impl From<CodeObj> for ValueObj {
    fn from(item: CodeObj) -> Self {
        ValueObj::Code(Box::new(item))
    }
}

impl<V: Into<ValueObj>> From<Vec<V>> for ValueObj {
    fn from(item: Vec<V>) -> Self {
        ValueObj::List(ArcArray::from(
            &item.into_iter().map(Into::into).collect::<Vec<_>>()[..],
        ))
    }
}

impl<const N: usize, V: Into<ValueObj>> From<[V; N]> for ValueObj {
    fn from(item: [V; N]) -> Self {
        ValueObj::List(ArcArray::from(&item.map(Into::into)[..]))
    }
}

impl TryFrom<&ValueObj> for f64 {
    type Error = ();
    fn try_from(val: &ValueObj) -> Result<f64, Self::Error> {
        match val {
            ValueObj::Int(i) => Ok(*i as f64),
            ValueObj::Nat(n) => Ok(*n as f64),
            ValueObj::Ratio(n, d) => Ok(*n as f64 / *d as f64),
            ValueObj::Float(f) => Ok(**f),
            ValueObj::Inf => Ok(f64::INFINITY),
            ValueObj::NegInf => Ok(f64::NEG_INFINITY),
            ValueObj::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
            _ => Err(()),
        }
    }
}

impl TryFrom<&ValueObj> for usize {
    type Error = ();
    fn try_from(val: &ValueObj) -> Result<usize, Self::Error> {
        match val {
            ValueObj::Int(i) => usize::try_from(*i).map_err(|_| ()),
            ValueObj::Nat(n) => usize::try_from(*n).map_err(|_| ()),
            ValueObj::Float(f) => Ok(**f as usize),
            ValueObj::Bool(b) => Ok(if *b { 1 } else { 0 }),
            _ => Err(()),
        }
    }
}

impl<'a> TryFrom<&'a ValueObj> for &'a Type {
    type Error = ();
    fn try_from(val: &'a ValueObj) -> Result<Self, ()> {
        match val {
            ValueObj::Type(t) => match t {
                TypeObj::Builtin { t, .. } => Ok(t),
                TypeObj::Generated(generator) => Ok(generator.typ()),
            },
            _ => Err(()),
        }
    }
}

impl HasType for ValueObj {
    fn ref_t(&self) -> &Type {
        panic!("cannot get reference of the const")
    }
    fn ref_mut_t(&mut self) -> Option<&mut Type> {
        None
    }
    /// その要素だけの集合型を返す、クラスが欲しい場合は.classで
    #[inline]
    fn t(&self) -> Type {
        let name = FRESH_GEN.fresh_varname();
        let pred = Predicate::eq(name.clone(), TyParam::Value(self.clone()));
        refinement(name, self.class(), pred)
    }
    fn signature_t(&self) -> Option<&Type> {
        None
    }
    fn signature_mut_t(&mut self) -> Option<&mut Type> {
        None
    }
}

/// Greatest common divisor, used to keep [`ValueObj::Ratio`] in lowest terms.
fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a.max(1)
}

/// Upper bound on the length of a string built by constant folding `s * n`,
/// so that a typo like `"x" * 10_000_000_000` cannot exhaust memory at compile time.
/// Set well above any plausible literal, so real code still folds.
const STR_REPEAT_LIMIT: usize = 1 << 26;

/// `floor(l / r)`, i.e. Python's `//`. `None` if `r == 0`.
fn floor_div(l: i128, r: i128) -> Option<i128> {
    if r == 0 {
        return None;
    }
    let q = l / r;
    if l % r != 0 && (l < 0) != (r < 0) {
        Some(q - 1)
    } else {
        Some(q)
    }
}

/// `l - floor(l / r) * r`, i.e. Python's `%` (the result takes the sign of `r`).
/// `None` if `r == 0`.
fn floor_mod(l: i128, r: i128) -> Option<i128> {
    if r == 0 {
        return None;
    }
    let m = l % r;
    if m != 0 && (m < 0) != (r < 0) {
        Some(m + r)
    } else {
        Some(m)
    }
}

/// The float counterpart of [`floor_mod`]. `r == 0.0` yields `NaN`, mirroring `f64::rem`.
fn floor_mod_f64(l: f64, r: f64) -> f64 {
    let m = l % r;
    if m != 0.0 && (m < 0.0) != (r < 0.0) {
        m + r
    } else {
        m
    }
}

/// `l ** r` for integers. `None` if `r` is negative (the result would not be an
/// integer) or the result overflows `i128`.
fn int_pow(l: i128, r: i32) -> Option<i128> {
    let r = u32::try_from(r).ok()?;
    l.checked_pow(r)
}

impl ValueObj {
    pub const fn builtin_class(t: Type) -> Self {
        ValueObj::Type(TypeObj::Builtin {
            t,
            meta_t: Type::ClassType,
        })
    }

    pub const fn builtin_trait(t: Type) -> Self {
        ValueObj::Type(TypeObj::Builtin {
            t,
            meta_t: Type::TraitType,
        })
    }

    pub fn builtin_type(t: Type) -> Self {
        ValueObj::Type(TypeObj::Builtin {
            t,
            meta_t: Type::Type,
        })
    }

    pub const fn gen_t(generator: GenTypeObj) -> Self {
        ValueObj::Type(TypeObj::Generated(generator))
    }

    /// closed range (..)
    pub fn range(start: Self, end: Self) -> Self {
        Self::interval(IntervalOp::Closed, start, end)
    }

    /// The `DataClass` name a range value of `op` is represented by.
    /// These match the runtime classes defined in `lib/core/_erg_range.py`
    /// (`..` is kept as `Range` for backward compatibility).
    pub const fn interval_name(op: IntervalOp) -> &'static str {
        match op {
            IntervalOp::Closed => "Range",
            IntervalOp::LeftOpen => "LeftOpenRange",
            IntervalOp::RightOpen => "RightOpenRange",
            IntervalOp::Open => "OpenRange",
        }
    }

    /// The interval kind a `DataClass` name denotes, if it denotes a range at all.
    pub fn as_interval_op(name: &str) -> Option<IntervalOp> {
        match name {
            "Range" | "ClosedRange" => Some(IntervalOp::Closed),
            "LeftOpenRange" => Some(IntervalOp::LeftOpen),
            "RightOpenRange" => Some(IntervalOp::RightOpen),
            "OpenRange" => Some(IntervalOp::Open),
            _ => None,
        }
    }

    /// `start..end`, `start<..end`, `start..<end` or `start<..<end`
    pub fn interval(op: IntervalOp, start: Self, end: Self) -> Self {
        Self::DataClass {
            name: Self::interval_name(op).into(),
            fields: dict! {
                Field::private("start".into()) => start,
                Field::private("end".into()) => end,
                Field::private("step".into()) => Self::None,
            },
        }
    }

    pub fn tuple<V: Into<ValueObj>>(elems: Vec<V>) -> Self {
        ValueObj::Tuple(ArcArray::from(
            &elems.into_iter().map(Into::into).collect::<Vec<_>>()[..],
        ))
    }

    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Whether `self` is a numeric zero (used to reject compile-time division by zero).
    pub fn is_zero(&self) -> bool {
        match self {
            Self::Ratio(n, _) => *n == 0,
            Self::Int(i) => *i == 0,
            Self::Nat(n) => *n == 0,
            Self::Bool(b) => !*b,
            Self::Float(f) => **f == 0.0,
            _ => false,
        }
    }

    // TODO: add Complex
    pub const fn is_num(&self) -> bool {
        matches!(
            self,
            Self::Float(_)
                | Self::Ratio(..)
                | Self::Int(_)
                | Self::Nat(_)
                | Self::Bool(_)
                | Self::Inf
                | Self::NegInf
        )
    }

    pub const fn is_float(&self) -> bool {
        matches!(
            self,
            Self::Float(_) | Self::Ratio(..) | Self::Int(_) | Self::Nat(_) | Self::Bool(_)
        )
    }

    pub const fn is_int(&self) -> bool {
        matches!(self, Self::Int(_) | Self::Nat(_) | Self::Bool(_))
    }

    pub const fn is_nat(&self) -> bool {
        matches!(self, Self::Nat(_) | Self::Bool(_))
    }

    pub const fn is_bool(&self) -> bool {
        matches!(self, Self::Bool(_))
    }

    pub const fn is_true(&self) -> bool {
        matches!(self, Self::Bool(true))
    }

    pub const fn is_false(&self) -> bool {
        matches!(self, Self::Bool(false))
    }

    pub const fn is_str(&self) -> bool {
        matches!(self, Self::Str(_))
    }

    pub const fn is_type(&self) -> bool {
        matches!(self, Self::Type(_))
    }

    pub fn is_inited(&self) -> bool {
        match self {
            Self::Type(t) => t.is_inited(),
            _ => true,
        }
    }

    pub fn is_complete(&self) -> bool {
        match self {
            Self::List(elems) => elems.iter().all(Self::is_complete),
            Self::Tuple(elems) => elems.iter().all(Self::is_complete),
            Self::Set(st) => st.iter().all(Self::is_complete),
            Self::Dict(dict) => dict.iter().all(|(k, v)| k.is_complete() && v.is_complete()),
            Self::Record(rec) => rec.iter().all(|(_, v)| v.is_complete()),
            Self::DataClass { fields, .. } => fields.iter().all(|(_, v)| v.is_complete()),
            // TODO:
            Self::Type(t) => !t.typ().is_failure(),
            Self::Failure => false,
            _ => true,
        }
    }

    pub const fn is_container(&self) -> bool {
        matches!(
            self,
            Self::List(_)
                | Self::UnsizedList(_)
                | Self::Set(_)
                | Self::Dict(_)
                | Self::Tuple(_)
                | Self::Record(_)
        )
    }

    /// `[+-]?digits[.digits][e[+-]?digits]` as an exact rational.
    fn parse_ratio(src: &str) -> Option<Self> {
        let (mantissa, exp) = match src.split_once(['e', 'E']) {
            Some((m, e)) => (m, e.parse::<i32>().ok()?),
            None => (src, 0),
        };
        let (int, frac) = match mantissa.split_once('.') {
            Some((i, f)) => (i, f),
            None => (mantissa, ""),
        };
        let (neg, int) = match int.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, int.strip_prefix('+').unwrap_or(int)),
        };
        if int.is_empty() && frac.is_empty() {
            return None;
        }
        if !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let digits = format!("{int}{frac}");
        let mut num = if digits.is_empty() {
            0i128
        } else {
            digits.parse::<i128>().ok()?
        };
        // `0e+9` is 0 whatever the exponent is. Returning here also keeps the
        // scaling below from running out the exponent one digit at a time:
        // multiplying 0 by 10 never overflows, so it would never stop.
        if num == 0 {
            return Self::ratio(0, 1);
        }
        // The denominator is 10^`tens`. Cancel it against the numerator *before*
        // building it, or an exactly representable literal is lost to an overflow
        // on the way: 2.5e-38 is 1/(4*10^37), but 10^39 does not fit an i128.
        let mut tens = i64::from(u32::try_from(frac.len()).ok()?) - i64::from(exp);
        if tens < 0 {
            let scale = 10i128.checked_pow(u32::try_from(tens.unsigned_abs()).ok()?)?;
            num = num.checked_mul(scale)?;
            tens = 0;
        }
        let mut twos = tens;
        let mut fives = tens;
        while twos > 0 && num != 0 && num % 2 == 0 {
            num /= 2;
            twos -= 1;
        }
        while fives > 0 && num != 0 && num % 5 == 0 {
            num /= 5;
            fives -= 1;
        }
        let den = 2i128
            .checked_pow(u32::try_from(twos).ok()?)?
            .checked_mul(5i128.checked_pow(u32::try_from(fives).ok()?)?)?;
        Self::ratio(if neg { -num } else { num }, den)
    }

    pub fn from_str(t: Type, mut content: Str) -> Option<Self> {
        match t {
            Type::Int => content.replace('_', "").parse::<i64>().ok().map(Self::Int),
            Type::Nat => {
                let content = content
                    .trim_start_matches('-') // -0 -> 0
                    .replace('_', "");
                if content.len() <= 1 {
                    return content.parse::<u64>().ok().map(Self::Nat);
                }
                match &content[0..=1] {
                    pre @ ("0b" | "0B") => {
                        let content = content.trim_start_matches(pre);
                        u64::from_str_radix(content, 2).ok().map(Self::Nat)
                    }
                    pre @ ("0o" | "0O") => {
                        let content = content.trim_start_matches(pre);
                        u64::from_str_radix(content, 8).ok().map(Self::Nat)
                    }
                    pre @ ("0x" | "0X") => {
                        let content = content.trim_start_matches(pre);
                        u64::from_str_radix(content, 16).ok().map(Self::Nat)
                    }
                    _ => content.parse::<u64>().ok().map(Self::Nat),
                }
            }
            Type::Float => content.replace('_', "").parse::<f64>().ok().map(Self::from),
            // Decimal literals are `Fraction`s at run time, so they must be kept
            // exactly -- `0.1` is not representable as an `f64`. Literals whose
            // exact form does not fit (`6.62607015e-34` needs a 10**42
            // denominator) fall back to the lossy `Float`, as before.
            Type::Ratio => {
                let content = content.replace('_', "");
                Self::parse_ratio(&content).or_else(|| content.parse::<f64>().ok().map(Self::from))
            }
            Type::Str => {
                if &content[..] == "\"\"" {
                    Some(Self::Str(Str::from("")))
                } else {
                    if content.get(..3) == Some("\"\"\"") {
                        content = Str::rc(&content[3..]);
                    } else if content.get(..1) == Some("\"") {
                        content = Str::rc(&content[1..]);
                    }
                    if content.len() >= 3 && content.get(content.len() - 3..) == Some("\"\"\"") {
                        content = Str::rc(&content[..content.len() - 3]);
                    } else if !content.is_empty() && content.get(content.len() - 1..) == Some("\"")
                    {
                        content = Str::rc(&content[..content.len() - 1]);
                    }
                    Some(Self::Str(content))
                }
            }
            Type::Bool => Some(Self::Bool(&content[..] == "True")),
            Type::NoneType => Some(Self::None),
            Type::Ellipsis => Some(Self::Ellipsis),
            Type::NotImplementedType => Some(Self::NotImplemented),
            Type::Inf => Some(Self::Inf),
            Type::NegInf => Some(Self::NegInf),
            _ => {
                log!(err "{t} {content}");
                None
            }
        }
    }

    pub fn into_bytes(self, python_ver: PythonVersion) -> Vec<u8> {
        match self {
            // `Int` is an i64 and `Nat` a u64: anything past `i32` must go out as
            // `TYPE_LONG`, otherwise it is silently truncated (`1099511627776`
            // would load back as 0)
            Self::Int(i) => match i32::try_from(i) {
                Ok(i) => [vec![DataTypePrefix::Int32 as u8], i.to_le_bytes().to_vec()].concat(),
                Err(_) => long_into_bytes(i as i128),
            },
            Self::Nat(n) => match i32::try_from(n) {
                Ok(i) => [vec![DataTypePrefix::Int32 as u8], i.to_le_bytes().to_vec()].concat(),
                Err(_) => long_into_bytes(n as i128),
            },
            // codegen emits `Ratio` as `Fraction(n/d)`, so this lossy form is only
            // reached with `--no-std`, which already emitted decimals as floats
            Self::Ratio(n, d) => [
                vec![DataTypePrefix::BinFloat as u8],
                (n as f64 / d as f64).to_le_bytes().to_vec(),
            ]
            .concat(),
            Self::Float(f) => [
                vec![DataTypePrefix::BinFloat as u8],
                f.to_le_bytes().to_vec(),
            ]
            .concat(),
            Self::Str(s) => str_into_bytes(s, false),
            Self::Bool(true) => vec![DataTypePrefix::True as u8],
            Self::Bool(false) => vec![DataTypePrefix::False as u8],
            Self::List(elems) | Self::Tuple(elems) => tuple_into_bytes(&elems, python_ver),
            Self::None => {
                vec![DataTypePrefix::None as u8]
            }
            Self::Code(c) => c.into_bytes(python_ver),
            Self::Ellipsis => vec![DataTypePrefix::Ellipsis as u8],
            // Dict
            other => {
                panic!(
                    "{}",
                    switch_lang!(
                        "japanese" => format!("このオブジェクトはシリアライズできません: {other}"),
                        "simplified_chinese" => format!("此对象无法序列化: {other}"),
                        "traditional_chinese" => format!("此對象無法序列化: {other}"),
                        "english" => format!("this object cannot be serialized: {other}"),
                    )
                )
            }
        }
    }

    pub fn from_const_expr(expr: ConstExpr) -> Self {
        let ConstExpr::Lit(lit) = expr else { todo!() };
        let t = type_from_token_kind(lit.token.kind);
        ValueObj::from_str(t, lit.token.content).unwrap()
    }

    pub fn tuple_from_const_args(args: ConstArgs) -> Self {
        Self::Tuple(Arc::from(&Self::vec_from_const_args(args)[..]))
    }

    pub fn vec_from_const_args(args: ConstArgs) -> Vec<Self> {
        args.deconstruct()
            .0
            .into_iter()
            .map(|elem| Self::from_const_expr(elem.expr))
            .collect::<Vec<_>>()
    }

    pub fn class(&self) -> Type {
        match self {
            Self::Int(_) => Type::Int,
            Self::Nat(_) => Type::Nat,
            // NOTE: `Ratio` is *not* a subtype of `Float`, and decimal literals are
            // typed `Ratio` by `ratio_t()` in the literal path (see hir.rs). `class()`
            // deliberately stays `Float` here: interval and enum types built from
            // decimal bounds (`0.0..1.0` in the stubs) are `Float`-based, and typing
            // them `Ratio` makes them incomparable with genuine floats.
            Self::Ratio(..) => Type::Ratio,
            Self::Float(_) => Type::Float,
            Self::Str(_) => Type::Str,
            Self::Bool(_) => Type::Bool,
            Self::List(lis) => list_t(
                // REVIEW: Never?
                lis.iter()
                    .next()
                    .map(|elem| elem.class())
                    .unwrap_or(Type::Never),
                TyParam::value(lis.len()),
            ),
            Self::UnsizedList(elem) => unsized_list_t(elem.class()),
            Self::Dict(dict) => {
                let tp = dict
                    .iter()
                    .map(|(k, v)| (TyParam::t(k.class()), TyParam::t(v.class())));
                dict_t(TyParam::Dict(tp.collect()))
            }
            Self::Tuple(tup) => tuple_t(tup.iter().map(|v| v.class()).collect()),
            Self::Set(st) => set_t(inner_class(st), TyParam::value(st.len())),
            Self::Code(_) => Type::Code,
            Self::Record(rec) => {
                Type::Record(rec.iter().map(|(k, v)| (k.clone(), v.class())).collect())
            }
            // all four interval kinds share the single (polymorphic) `Range` class
            Self::DataClass { name, fields } if Self::as_interval_op(name).is_some() => {
                let elem = fields.get("start").map_or(Type::Never, |v| v.class());
                poly("Range", vec![TyParam::t(elem)])
            }
            Self::DataClass { name, .. } => Type::Mono(name.clone()),
            Self::Subr(subr) => subr.sig_t().clone(),
            Self::Type(t_obj) => match t_obj {
                TypeObj::Builtin { meta_t, .. } => meta_t.clone(),
                TypeObj::Generated(gen_t) => gen_t.meta_type(),
            },
            Self::None => Type::NoneType,
            Self::Ellipsis => Type::Ellipsis,
            Self::NotImplemented => Type::NotImplementedType,
            Self::Inf => Type::Inf,
            Self::NegInf => Type::NegInf,
            Self::Failure => Type::Failure,
        }
    }

    /// Like [`Self::t`] but refines `Ratio` instead of the value's own class.
    ///
    /// `Ratio` literals (e.g. `0.1`) are stored as [`Self::Float`] (there is no
    /// dedicated rational `ValueObj`), so their singleton type would otherwise
    /// refine `Float`. Typing them as `Ratio` lets `Ratio`'s `Add`/`Eq`/... be
    /// selected (e.g. `0.1 + 0.2 == 0.3` type-checks and stays exact at runtime).
    pub fn ratio_t(&self) -> Type {
        let name = FRESH_GEN.fresh_varname();
        let pred = Predicate::eq(name.clone(), TyParam::Value(self.clone()));
        refinement(name, Type::Ratio, pred)
    }

    pub fn as_int(&self) -> Option<i32> {
        match self {
            Self::Int(i) => i32::try_from(*i).ok(),
            Self::Nat(n) => i32::try_from(*n).ok(),
            Self::Ratio(n, 1) => i32::try_from(*n).ok(), // exact integers only
            Self::Bool(b) => Some(if *b { 1 } else { 0 }),
            Self::Float(f) if f.round() == **f => Some(**f as i32),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Int(i) => Some(*i as f64),
            Self::Nat(n) => Some(*n as f64),
            Self::Ratio(n, d) => Some(*n as f64 / *d as f64),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Self::Float(f) => Some(**f),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&Str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    /// A rational in lowest terms with a positive denominator.
    ///
    /// `None` if the denominator is zero or the reduced value does not fit,
    /// in which case it must not be folded.
    ///
    /// The denominator is stored as a `u128` but built from an `i128`, so the
    /// real ceiling is `i128::MAX`: adding `a/b` and `c/d` needs the signed
    /// products `a*d` and `c*b`, so a denominator past `i128::MAX` could be
    /// parsed and then never computed with. Widening it would move the boundary
    /// by a factor of two (`5e-39` folds, `2e-39` still does not) without
    /// removing it. Past the boundary the literal keeps its plain `Ratio` type
    /// and codegen builds it exactly from its source text; only binding it to a
    /// constant is refused (`EvalError::inexact_ratio_literal`).
    pub fn ratio(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let (num, den) = if den < 0 {
            (num.checked_neg()?, den.checked_neg()?)
        } else {
            (num, den)
        };
        let g = gcd(num.unsigned_abs(), den as u128) as i128;
        Some(Self::Ratio(num / g, (den / g) as u128))
    }

    /// `self` as an exact `num / den`, for the values that have one.
    pub fn as_ratio(&self) -> Option<(i128, i128)> {
        match self {
            Self::Ratio(n, d) => Some((*n, i128::try_from(*d).ok()?)),
            Self::Int(i) => Some((*i as i128, 1)),
            Self::Nat(n) => Some((*n as i128, 1)),
            Self::Bool(b) => Some((*b as i128, 1)),
            _ => None,
        }
    }

    /// Integral view of `self` (`Bool` counts as 0/1), used by the bitwise operators.
    fn as_i128(&self) -> Option<i128> {
        match self {
            Self::Int(i) => Some(*i as i128),
            Self::Nat(n) => Some(*n as i128),
            Self::Bool(b) => Some(*b as i128),
            _ => None,
        }
    }

    /// `None` if `i` is not representable (`Nat` is a `u64`, `Int` an `i32`).
    pub(crate) fn from_i128(i: i128) -> Option<Self> {
        if let Ok(n) = u64::try_from(i) {
            Some(Self::Nat(n))
        } else {
            i64::try_from(i).ok().map(Self::Int)
        }
    }

    /// `l << r`. `None` if the shift count is negative or the result is not representable.
    pub fn try_shl(self, other: Self) -> Option<Self> {
        let lhs = self.as_i128()?;
        let rhs = u32::try_from(other.as_i128()?).ok()?;
        // a wider shift can never fit back into `Nat`/`Int` (unless `lhs` is 0)
        if rhs >= u64::BITS {
            return if lhs == 0 { Some(Self::Nat(0)) } else { None };
        }
        // `|lhs| < 2**64` and `rhs < 64`, so this cannot overflow `i128`
        Self::from_i128(lhs.checked_mul(1i128 << rhs)?)
    }

    /// `l >> r` (arithmetic, as in Python). `None` if the shift count is negative.
    pub fn try_shr(self, other: Self) -> Option<Self> {
        let lhs = self.as_i128()?;
        let rhs = u32::try_from(other.as_i128()?).ok()?;
        let shifted = if rhs >= i128::BITS {
            if lhs < 0 { -1 } else { 0 }
        } else {
            lhs >> rhs
        };
        Self::from_i128(shifted)
    }

    /// `~x` == `-(x + 1)`.
    pub fn try_invert(self) -> Option<Self> {
        Self::from_i128(!self.as_i128()?)
    }

    pub fn try_binary(self, other: Self, op: OpKind) -> Option<Self> {
        match op {
            OpKind::Add => self.try_add(other),
            OpKind::Sub => self.try_sub(other),
            OpKind::Mul => self.try_mul(other),
            OpKind::Div => self.try_div(other),
            OpKind::Lt => self.try_lt(other),
            OpKind::Gt => self.try_gt(other),
            OpKind::Le => self.try_le(other),
            OpKind::Ge => self.try_ge(other),
            OpKind::Eq => self.try_eq(other),
            OpKind::Ne => self.try_ne(other),
            OpKind::Shl => self.try_shl(other),
            OpKind::Shr => self.try_shr(other),
            _ => None,
        }
    }

    pub fn try_cmp(&self, other: &Self) -> Option<Ordering> {
        if self == other {
            return Some(Ordering::Equal);
        }
        match (self, other) {
            (Self::NegInf, Self::Inf) => Some(Ordering::Less),
            (Self::Inf, Self::NegInf) => Some(Ordering::Greater),
            // REVIEW: 等しいとみなしてよいのか?
            (Self::Inf, Self::Inf) | (Self::NegInf, Self::NegInf) => Some(Ordering::Equal),
            (l @ Self::Ratio(..), r) | (l, r @ Self::Ratio(..))
                if l.as_ratio().is_some() && r.as_ratio().is_some() =>
            {
                let ((a, b), (c, d)) = (l.as_ratio()?, r.as_ratio()?);
                a.checked_mul(d)?.partial_cmp(&c.checked_mul(b)?)
            }
            (l, r) if l.is_num() && r.is_num() => {
                f64::try_from(l).ok()?.partial_cmp(&f64::try_from(r).ok()?)
            }
            (Self::Inf, n) | (n, Self::NegInf) if n.is_num() => Some(Ordering::Greater),
            (n, Self::Inf) | (Self::NegInf, n) if n.is_num() => Some(Ordering::Less),
            (Self::Str(l), Self::Str(r)) => Some(l.cmp(r)),
            /* (Self::PlusEpsilon(l), r) => l.try_cmp(r)
                .map(|o| if matches!(o, Ordering::Equal) { Ordering::Less } else { o }),
            (l, Self::PlusEpsilon(r)) => l.try_cmp(r)
                .map(|o| if matches!(o, Ordering::Equal) { Ordering::Greater } else { o }),
            */
            // a ratio and what is not a number; `try_eq` would ask this function again
            (Self::Ratio(..), _) | (_, Self::Ratio(..)) => None,
            (_s, _o) => {
                if let Some(ValueObj::Bool(b)) = _s.clone().try_eq(_o.clone()) {
                    if b { Some(Ordering::Equal) } else { None }
                } else {
                    None
                }
            }
        }
    }

    /// `self <op> other` as exact rationals, if both have an exact rational value
    /// and at least one of them is a [`Self::Ratio`].
    ///
    /// Decimal literals are `Fraction`s at run time, so folding them through
    /// `f64` would disagree with the emitted program (`0.1 + 0.2`).
    fn try_ratio_binop(
        &self,
        other: &Self,
        op: impl FnOnce((i128, i128), (i128, i128)) -> Option<(i128, i128)>,
    ) -> Option<Self> {
        if !matches!((self, other), (Self::Ratio(..), _) | (_, Self::Ratio(..))) {
            return None;
        }
        let (n, d) = op(self.as_ratio()?, other.as_ratio()?)?;
        Self::ratio(n, d)
    }

    /// `Bool` as the `Nat` it is: `Bool <: Nat`, and CPython agrees
    /// (`True + True == 2`). The arithmetic below is written for the numeric
    /// variants only, so a `Bool` would otherwise stop the fold.
    fn widen_bool(self) -> Self {
        match self {
            Self::Bool(b) => Self::Nat(b as u64),
            other => other,
        }
    }

    // REVIEW: allow_divergenceオプションを付けるべきか?
    pub fn try_add(self, other: Self) -> Option<Self> {
        if let Some(v) = self.try_ratio_binop(&other, |(a, b), (c, d)| {
            Some((
                a.checked_mul(d)?.checked_add(c.checked_mul(b)?)?,
                b.checked_mul(d)?,
            ))
        }) {
            return Some(v);
        }
        match (self.widen_bool(), other.widen_bool()) {
            (Self::Int(l), Self::Int(r)) => Self::from_i128(l as i128 + r as i128),
            (Self::Nat(l), Self::Nat(r)) => Self::from_i128(l as i128 + r as i128),
            (Self::Float(l), Self::Float(r)) => Some(Self::Float(l + r)),
            (Self::Int(l), Self::Nat(r)) => Self::from_i128(l as i128 + r as i128),
            (Self::Nat(l), Self::Int(r)) => Self::from_i128(l as i128 + r as i128),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l + r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(l as f64 + *r)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(l as f64 + *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l + r as f64)),
            (Self::Str(l), Self::Str(r)) => Some(Self::Str(Str::from(format!("{l}{r}")))),
            (Self::List(l), Self::List(r)) => {
                let lis = Arc::from([l, r].concat());
                Some(Self::List(lis))
            }
            (Self::Dict(l), Self::Dict(r)) => Some(Self::Dict(l.concat(r))),
            (inf @ (Self::Inf | Self::NegInf), _) | (_, inf @ (Self::Inf | Self::NegInf)) => {
                Some(inf)
            }
            _ => None,
        }
    }

    pub fn try_sub(self, other: Self) -> Option<Self> {
        if let Some(v) = self.try_ratio_binop(&other, |(a, b), (c, d)| {
            Some((
                a.checked_mul(d)?.checked_sub(c.checked_mul(b)?)?,
                b.checked_mul(d)?,
            ))
        }) {
            return Some(v);
        }
        match (self.widen_bool(), other.widen_bool()) {
            (Self::Int(l), Self::Int(r)) => Self::from_i128(l as i128 - r as i128),
            (Self::Nat(l), Self::Nat(r)) => Self::from_i128(l as i128 - r as i128),
            (Self::Float(l), Self::Float(r)) => Some(Self::Float(l - r)),
            (Self::Int(l), Self::Nat(r)) => Self::from_i128(l as i128 - r as i128),
            (Self::Nat(l), Self::Int(r)) => Self::from_i128(l as i128 - r as i128),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l - r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(l as f64 - *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l - r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(l as f64 - *r)),
            // 無限が「引く側(左)」: Inf - n = Inf, NegInf - n = NegInf
            (inf @ (Self::Inf | Self::NegInf), other)
                if other != Self::Inf && other != Self::NegInf =>
            {
                Some(inf)
            }
            // 無限が「引かれる側(右)」: n - Inf = -Inf, n - NegInf = +Inf
            (other, Self::Inf) if other != Self::Inf && other != Self::NegInf => Some(Self::NegInf),
            (other, Self::NegInf) if other != Self::Inf && other != Self::NegInf => Some(Self::Inf),
            _ => None,
        }
    }

    pub fn try_mul(self, other: Self) -> Option<Self> {
        if let Some(v) = self.try_ratio_binop(&other, |(a, b), (c, d)| {
            Some((a.checked_mul(c)?, b.checked_mul(d)?))
        }) {
            return Some(v);
        }
        match (self.widen_bool(), other.widen_bool()) {
            (Self::Int(l), Self::Int(r)) => Self::from_i128(l as i128 * r as i128),
            (Self::Nat(l), Self::Nat(r)) => Self::from_i128(l as i128 * r as i128),
            (Self::Float(l), Self::Float(r)) => Some(Self::Float(l * r)),
            (Self::Int(l), Self::Nat(r)) => Self::from_i128(l as i128 * r as i128),
            (Self::Nat(l), Self::Int(r)) => Self::from_i128(l as i128 * r as i128),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l * r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(l as f64 * *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l * r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(l as f64 * *r)),
            (Self::Str(l), Self::Nat(r))
                if l.len().saturating_mul(r as usize) <= STR_REPEAT_LIMIT =>
            {
                Some(Self::Str(Str::from(l.repeat(r as usize))))
            }
            (inf @ (Self::Inf | Self::NegInf), _) | (_, inf @ (Self::Inf | Self::NegInf)) => {
                Some(inf)
            }
            _ => None,
        }
    }

    pub fn try_div(self, other: Self) -> Option<Self> {
        // `x / 0` raises `ZeroDivisionError` at runtime, so it must not fold to `inf`
        if other.is_zero() {
            return None;
        }
        // `/` is exact at run time (the `true_div` helper keeps integer division
        // a `Fraction`), so it must not go through `f64` for exact operands
        if let (Some((a, b)), Some((c, d))) = (self.as_ratio(), other.as_ratio())
            && let Some(v) = Self::ratio(a.checked_mul(d)?, b.checked_mul(c)?)
        {
            return Some(v);
        }
        match (self.widen_bool(), other.widen_bool()) {
            (Self::Int(l), Self::Int(r)) => Some(Self::from(l as f64 / r as f64)),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::from(l as f64 / r as f64)),
            (Self::Float(l), Self::Float(r)) => Some(Self::Float(l / r)),
            (Self::Int(l), Self::Nat(r)) => Some(Self::from(l as f64 / r as f64)),
            (Self::Nat(l), Self::Int(r)) => Some(Self::from(l as f64 / r as f64)),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l / r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(l as f64 / *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l / r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(l as f64 / *r)),
            // TODO: x/±Inf = 0
            _ => None,
        }
    }

    /// `//` rounds towards -infinity (as in Python), not towards zero.
    pub fn try_floordiv(self, other: Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        // `Fraction.__floordiv__` yields an integer
        if let Some((n, d)) = self.ratio_divmod(&other) {
            let _ = d;
            return Self::from_i128(n);
        }
        match (self.widen_bool(), other.widen_bool()) {
            (Self::Int(l), Self::Int(r)) => Self::from_i128(floor_div(l as i128, r as i128)?),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::Nat(l / r)),
            (Self::Float(l), Self::Float(r)) => Some(Self::from((l / r).floor())),
            (Self::Int(l), Self::Nat(r)) => Self::from_i128(floor_div(l as i128, r as i128)?),
            (Self::Nat(l), Self::Int(r)) => Self::from_i128(floor_div(l as i128, r as i128)?),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from((*l / r as f64).floor())),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from((l as f64 / *r).floor())),
            (Self::Float(l), Self::Int(r)) => Some(Self::from((*l / r as f64).floor())),
            (Self::Int(l), Self::Float(r)) => Some(Self::from((l as f64 / *r).floor())),
            // TODO: x//±Inf = 0
            _ => None,
        }
    }

    /// `floor(self / other)` for exact operands, when either side is a [`Self::Ratio`].
    fn ratio_divmod(&self, other: &Self) -> Option<(i128, i128)> {
        if !matches!((self, other), (Self::Ratio(..), _) | (_, Self::Ratio(..))) {
            return None;
        }
        let ((a, b), (c, d)) = (self.as_ratio()?, other.as_ratio()?);
        let num = a.checked_mul(d)?;
        let den = b.checked_mul(c)?;
        Some((floor_div(num, den)?, 1))
    }

    pub fn try_pow(self, other: Self) -> Option<Self> {
        if let (Some((a, b)), Some(exp)) = (self.as_ratio(), other.as_int()) {
            // A negative exponent is exact for an integer base too (`2 ** -1` is
            // 1/2), and `int_pow` below cannot represent it.
            if matches!(self, Self::Ratio(..)) || exp < 0 {
                let e = exp.unsigned_abs();
                let (n, d) = (a.checked_pow(e)?, b.checked_pow(e)?);
                return if exp < 0 {
                    Self::ratio(d, n)
                } else {
                    Self::ratio(n, d)
                };
            }
        }
        match (self.widen_bool(), other.widen_bool()) {
            (Self::Int(l), Self::Int(r)) => {
                Self::from_i128(int_pow(l as i128, i32::try_from(r).ok()?)?)
            }
            (Self::Nat(l), Self::Nat(r)) => {
                Self::from_i128(int_pow(l as i128, i32::try_from(r).ok()?)?)
            }
            (Self::Float(l), Self::Float(r)) => Some(Self::from(l.powf(*r))),
            (Self::Int(l), Self::Nat(r)) => {
                Self::from_i128(int_pow(l as i128, i32::try_from(r).ok()?)?)
            }
            (Self::Nat(l), Self::Int(r)) => {
                Self::from_i128(int_pow(l as i128, i32::try_from(r).ok()?)?)
            }
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(l.powf(r as f64))),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from((l as f64).powf(*r))),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(l.powi(i32::try_from(r).ok()?))),
            (Self::Int(l), Self::Float(r)) => Some(Self::from((l as f64).powf(*r))),
            _ => None,
        }
    }

    /// `%` takes the sign of the divisor (as in Python), not of the dividend.
    pub fn try_mod(self, other: Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        // `self - (self // other) * other`, kept exact
        if let Some((q, _)) = self.ratio_divmod(&other) {
            let ((a, b), (c, d)) = (self.as_ratio()?, other.as_ratio()?);
            return Self::ratio(
                a.checked_mul(d)?
                    .checked_sub(q.checked_mul(c)?.checked_mul(b)?)?,
                b.checked_mul(d)?,
            );
        }
        match (self.widen_bool(), other.widen_bool()) {
            (Self::Int(l), Self::Int(r)) => Self::from_i128(floor_mod(l as i128, r as i128)?),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::Nat(l % r)),
            (Self::Float(l), Self::Float(r)) => Some(Self::from(floor_mod_f64(*l, *r))),
            (Self::Int(l), Self::Nat(r)) => Self::from_i128(floor_mod(l as i128, r as i128)?),
            (Self::Nat(l), Self::Int(r)) => Self::from_i128(floor_mod(l as i128, r as i128)?),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(floor_mod_f64(*l, r as f64))),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(floor_mod_f64(l as f64, *r))),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(floor_mod_f64(*l, r as f64))),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(floor_mod_f64(l as f64, *r))),
            _ => None,
        }
    }

    pub fn try_gt(self, other: Self) -> Option<Self> {
        if matches!(
            (&self, &other),
            (Self::Ratio(..), _) | (_, Self::Ratio(..)) | (Self::Str(_), Self::Str(_))
        ) {
            return self.try_cmp(&other).map(|ord| Self::from(ord.is_gt()));
        }
        match (self, other) {
            (Self::Int(l), Self::Int(r)) => Some(Self::from(l > r)),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::from(l > r)),
            (Self::Float(l), Self::Float(r)) => Some(Self::from(l > r)),
            (Self::Int(l), Self::Nat(r)) => Some(Self::from((l as i128) > (r as i128))),
            (Self::Nat(l), Self::Int(r)) => Some(Self::from((l as i128) > (r as i128))),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l > r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(l as f64 > *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l > r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(l as f64 > *r)),
            (Self::Inf, Self::Inf) | (Self::NegInf, Self::NegInf) => Some(Self::Bool(false)),
            (Self::Inf, Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_))
            | (Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_), Self::NegInf) => {
                Some(Self::Bool(true))
            }
            (Self::NegInf, Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_))
            | (Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_), Self::Inf) => {
                Some(Self::Bool(false))
            }
            _ => None,
        }
    }

    pub fn try_ge(self, other: Self) -> Option<Self> {
        if matches!(
            (&self, &other),
            (Self::Ratio(..), _) | (_, Self::Ratio(..)) | (Self::Str(_), Self::Str(_))
        ) {
            return self.try_cmp(&other).map(|ord| Self::from(ord.is_ge()));
        }
        match (self, other) {
            (Self::Int(l), Self::Int(r)) => Some(Self::from(l >= r)),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::from(l >= r)),
            (Self::Float(l), Self::Float(r)) => Some(Self::from(l >= r)),
            (Self::Int(l), Self::Nat(r)) => Some(Self::from((l as i128) >= (r as i128))),
            (Self::Nat(l), Self::Int(r)) => Some(Self::from((l as i128) >= (r as i128))),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l >= r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(l as f64 >= *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l >= r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(l as f64 >= *r)),
            (Self::Inf, Self::Inf) | (Self::NegInf, Self::NegInf) => Some(Self::Bool(true)),
            (Self::Inf, Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_))
            | (Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_), Self::NegInf) => {
                Some(Self::Bool(true))
            }
            (Self::NegInf, Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_))
            | (Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_), Self::Inf) => {
                Some(Self::Bool(false))
            }
            _ => None,
        }
    }

    pub fn try_lt(self, other: Self) -> Option<Self> {
        if matches!(
            (&self, &other),
            (Self::Ratio(..), _) | (_, Self::Ratio(..)) | (Self::Str(_), Self::Str(_))
        ) {
            return self.try_cmp(&other).map(|ord| Self::from(ord.is_lt()));
        }
        match (self, other) {
            (Self::Int(l), Self::Int(r)) => Some(Self::from(l < r)),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::from(l < r)),
            (Self::Float(l), Self::Float(r)) => Some(Self::from(l < r)),
            (Self::Int(l), Self::Nat(r)) => Some(Self::from((l as i128) < (r as i128))),
            (Self::Nat(l), Self::Int(r)) => Some(Self::from((l as i128) < (r as i128))),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l < r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from((l as f64) < *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l < r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from((l as f64) < *r)),
            (Self::Inf, Self::Inf) | (Self::NegInf, Self::NegInf) => Some(Self::Bool(false)),
            (Self::Inf, Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_))
            | (Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_), Self::NegInf) => {
                Some(Self::Bool(false))
            }
            (Self::NegInf, Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_))
            | (Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_), Self::Inf) => {
                Some(Self::Bool(true))
            }
            _ => None,
        }
    }

    pub fn try_le(self, other: Self) -> Option<Self> {
        if matches!(
            (&self, &other),
            (Self::Ratio(..), _) | (_, Self::Ratio(..)) | (Self::Str(_), Self::Str(_))
        ) {
            return self.try_cmp(&other).map(|ord| Self::from(ord.is_le()));
        }
        match (self, other) {
            (Self::Int(l), Self::Int(r)) => Some(Self::from(l <= r)),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::from(l <= r)),
            (Self::Float(l), Self::Float(r)) => Some(Self::from(l <= r)),
            (Self::Int(l), Self::Nat(r)) => Some(Self::from((l as i128) <= (r as i128))),
            (Self::Nat(l), Self::Int(r)) => Some(Self::from((l as i128) <= (r as i128))),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l <= r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from((l as f64) <= *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l <= r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from((l as f64) <= *r)),
            (Self::Inf, Self::Inf) | (Self::NegInf, Self::NegInf) => Some(Self::Bool(true)),
            (Self::Inf, Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_))
            | (Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_), Self::NegInf) => {
                Some(Self::Bool(false))
            }
            (Self::NegInf, Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_))
            | (Self::Nat(_) | Self::Int(_) | Self::Float(_) | Self::Bool(_), Self::Inf) => {
                Some(Self::Bool(true))
            }
            _ => None,
        }
    }

    /// Element-wise equality for a sequence. `None` as soon as one pair cannot
    /// be decided, so `[1] == [True]` -- which CPython says is true, and the
    /// arms below do not cover -- stays unfolded rather than folding to false.
    fn try_elems_eq(l: &[ValueObj], r: &[ValueObj]) -> Option<bool> {
        if l.len() != r.len() {
            return Some(false);
        }
        for (a, b) in l.iter().zip(r.iter()) {
            match a.clone().try_eq(b.clone()) {
                Some(Self::Bool(true)) => {}
                Some(Self::Bool(false)) => return Some(false),
                _ => return None,
            }
        }
        Some(true)
    }

    pub fn try_eq(self, other: Self) -> Option<Self> {
        if matches!((&self, &other), (Self::Ratio(..), _) | (_, Self::Ratio(..))) {
            return self.try_cmp(&other).map(|ord| Self::from(ord.is_eq()));
        }
        match (self, other) {
            (Self::Int(l), Self::Int(r)) => Some(Self::from(l == r)),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::from(l == r)),
            (Self::Float(l), Self::Float(r)) => Some(Self::from(l == r)),
            (Self::Int(l), Self::Nat(r)) => Some(Self::from((l as i128) == (r as i128))),
            (Self::Nat(l), Self::Int(r)) => Some(Self::from((l as i128) == (r as i128))),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l == r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(l as f64 == *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l == r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(l as f64 == *r)),
            (Self::Str(l), Self::Str(r)) => Some(Self::from(l == r)),
            (Self::Bool(l), Self::Bool(r)) => Some(Self::from(l == r)),
            (Self::Type(l), Self::Type(r)) => Some(Self::from(l == r)),
            (Self::Inf, Self::Inf) | (Self::NegInf, Self::NegInf) => Some(Self::Bool(true)),
            (Self::List(l), Self::List(r)) | (Self::Tuple(l), Self::Tuple(r)) => {
                Self::try_elems_eq(&l, &r).map(Self::from)
            }
            (Self::None, Self::None)
            | (Self::Ellipsis, Self::Ellipsis)
            | (Self::NotImplemented, Self::NotImplemented) => Some(Self::Bool(true)),
            // `Set` and `Dict` are deliberately absent: CPython hashes `1`, `1.0`
            // and `True` alike, so `{1} == {True}` is true there and this
            // representation cannot say so.
            _ => None,
        }
    }

    pub fn try_ne(self, other: Self) -> Option<Self> {
        if matches!((&self, &other), (Self::Ratio(..), _) | (_, Self::Ratio(..))) {
            return self.try_cmp(&other).map(|ord| Self::from(!ord.is_eq()));
        }
        match (self, other) {
            (Self::Int(l), Self::Int(r)) => Some(Self::from(l != r)),
            (Self::Nat(l), Self::Nat(r)) => Some(Self::from(l != r)),
            (Self::Float(l), Self::Float(r)) => Some(Self::from(l != r)),
            (Self::Int(l), Self::Nat(r)) => Some(Self::from((l as i128) != (r as i128))),
            (Self::Nat(l), Self::Int(r)) => Some(Self::from((l as i128) != (r as i128))),
            (Self::Float(l), Self::Nat(r)) => Some(Self::from(*l != r as f64)),
            (Self::Nat(l), Self::Float(r)) => Some(Self::from(l as f64 != *r)),
            (Self::Float(l), Self::Int(r)) => Some(Self::from(*l != r as f64)),
            (Self::Int(l), Self::Float(r)) => Some(Self::from(l as f64 != *r)),
            (Self::Str(l), Self::Str(r)) => Some(Self::from(l != r)),
            (Self::Bool(l), Self::Bool(r)) => Some(Self::from(l != r)),
            (Self::Type(l), Self::Type(r)) => Some(Self::from(l != r)),
            (Self::Inf, Self::Inf) | (Self::NegInf, Self::NegInf) => Some(Self::Bool(false)),
            (Self::List(l), Self::List(r)) | (Self::Tuple(l), Self::Tuple(r)) => {
                Self::try_elems_eq(&l, &r).map(|eq| Self::from(!eq))
            }
            (Self::None, Self::None)
            | (Self::Ellipsis, Self::Ellipsis)
            | (Self::NotImplemented, Self::NotImplemented) => Some(Self::Bool(false)),
            _ => None,
        }
    }

    pub fn try_or(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Bool(l), Self::Bool(r)) => Some(Self::from(l || r)),
            _ => None,
        }
    }

    pub fn try_get_attr(&self, attr: &Field) -> Option<Self> {
        match self {
            Self::Type(typ) => match typ {
                TypeObj::Builtin { t: builtin, .. } => {
                    log!(err "TODO: {builtin}{attr}");
                    None
                }
                TypeObj::Generated(generator) => match generator.typ() {
                    Type::Record(rec) => {
                        let t = rec.get(attr)?;
                        Some(ValueObj::builtin_type(t.clone()))
                    }
                    _ => None,
                },
            },
            Self::Record(rec) => {
                let v = rec.get(attr)?;
                Some(v.clone())
            }
            // an instance built at compile time (`C.new {.x = 1}`): `self.x`
            // in a method the evaluator runs
            Self::DataClass { fields, .. } => fields.get(attr).cloned(),
            // `fractions.Fraction` exposes these, and they are the reduced pair
            // this value already holds. Without them a constant `1.5.numerator`
            // reported "no attribute numerator", which reads as if the attribute
            // did not exist rather than as "not known at compile time".
            Self::Ratio(n, d) => match &attr.symbol[..] {
                "numerator" => Some(Self::Int(i64::try_from(*n).ok()?)),
                "denominator" => Some(Self::Nat(u64::try_from(*d).ok()?)),
                "real" => Some(self.clone()),
                "imag" => Some(Self::Nat(0)),
                _ => None,
            },
            Self::Int(_) | Self::Nat(_) | Self::Bool(_) => match &attr.symbol[..] {
                // an integer is a rational with denominator 1
                "numerator" => Some(Self::Int(self.as_ratio()?.0.try_into().ok()?)),
                "denominator" => Some(Self::Nat(1)),
                "real" => Some(self.clone()),
                "imag" => Some(Self::Nat(0)),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn as_type(&self, ctx: &Context) -> Option<TypeObj> {
        match self {
            Self::Type(t) => Some(t.clone()),
            other => ctx
                .convert_value_into_type(other.clone())
                .ok()
                .map(TypeObj::builtin_type),
        }
    }

    pub fn map_t(self, f: &mut impl FnMut(Type) -> Type) -> Self {
        match self {
            ValueObj::Type(obj) => ValueObj::Type(obj.mapped_t(f)),
            ValueObj::List(lis) => ValueObj::List(lis.iter().map(|v| v.clone().map_t(f)).collect()),
            ValueObj::Tuple(tup) => {
                ValueObj::Tuple(tup.iter().map(|v| v.clone().map_t(f)).collect())
            }
            ValueObj::Set(st) => ValueObj::Set(st.into_iter().map(|v| v.map_t(f)).collect()),
            ValueObj::Dict(dict) => ValueObj::Dict(
                dict.into_iter()
                    .map(|(k, v)| (k.map_t(f), v.map_t(f)))
                    .collect(),
            ),
            ValueObj::Record(rec) => {
                ValueObj::Record(rec.into_iter().map(|(k, v)| (k, v.map_t(f))).collect())
            }
            ValueObj::DataClass { name, fields } => ValueObj::DataClass {
                name,
                fields: fields.into_iter().map(|(k, v)| (k, v.map_t(f))).collect(),
            },
            ValueObj::UnsizedList(elem) => ValueObj::UnsizedList(Box::new(elem.map_t(f))),
            ValueObj::Subr(_) => self,
            mono_value_pattern!() => self,
        }
    }

    pub fn try_map_t<E>(self, f: &mut impl FnMut(Type) -> Result<Type, E>) -> Result<Self, E> {
        match self {
            ValueObj::Type(obj) => Ok(ValueObj::Type(obj.try_mapped_t(f)?)),
            ValueObj::List(lis) => Ok(ValueObj::List(
                lis.iter()
                    .map(|v| v.clone().try_map_t(f))
                    .collect::<Result<Arc<_>, _>>()?,
            )),
            ValueObj::Tuple(tup) => Ok(ValueObj::Tuple(
                tup.iter()
                    .map(|v| v.clone().try_map_t(f))
                    .collect::<Result<Arc<_>, _>>()?,
            )),
            ValueObj::Set(st) => Ok(ValueObj::Set(
                st.into_iter()
                    .map(|v| v.try_map_t(f))
                    .collect::<Result<Set<_>, _>>()?,
            )),
            ValueObj::Dict(dict) => Ok(ValueObj::Dict(
                dict.into_iter()
                    .map(|(k, v)| Ok((k.try_map_t(f)?, v.try_map_t(f)?)))
                    .collect::<Result<Dict<_, _>, _>>()?,
            )),
            ValueObj::Record(rec) => Ok(ValueObj::Record(
                rec.into_iter()
                    .map(|(k, v)| Ok((k, v.try_map_t(f)?)))
                    .collect::<Result<Dict<_, _>, _>>()?,
            )),
            ValueObj::DataClass { name, fields } => Ok(ValueObj::DataClass {
                name,
                fields: fields
                    .into_iter()
                    .map(|(k, v)| Ok((k, v.try_map_t(f)?)))
                    .collect::<Result<Dict<_, _>, _>>()?,
            }),
            ValueObj::UnsizedList(elem) => Ok(ValueObj::UnsizedList(Box::new(elem.try_map_t(f)?))),
            // TODO:
            ValueObj::Subr(_) => Ok(self),
            mono_value_pattern!() => Ok(self),
        }
    }

    pub fn map_tp(self, f: &mut impl FnMut(TyParam) -> TyParam, tvs: &SharedFrees) -> Self {
        match self {
            ValueObj::Type(obj) => ValueObj::Type(obj.mapped_tp(f, tvs)),
            ValueObj::List(lis) => {
                ValueObj::List(lis.iter().map(|v| v.clone().map_tp(f, tvs)).collect())
            }
            ValueObj::Tuple(tup) => {
                ValueObj::Tuple(tup.iter().map(|v| v.clone().map_tp(f, tvs)).collect())
            }
            ValueObj::Set(st) => ValueObj::Set(st.into_iter().map(|v| v.map_tp(f, tvs)).collect()),
            ValueObj::Dict(dict) => ValueObj::Dict(
                dict.into_iter()
                    .map(|(k, v)| (k.map_tp(f, tvs), v.map_tp(f, tvs)))
                    .collect(),
            ),
            ValueObj::Record(rec) => ValueObj::Record(
                rec.into_iter()
                    .map(|(k, v)| (k, v.map_tp(f, tvs)))
                    .collect(),
            ),
            ValueObj::DataClass { name, fields } => ValueObj::DataClass {
                name,
                fields: fields
                    .into_iter()
                    .map(|(k, v)| (k, v.map_tp(f, tvs)))
                    .collect(),
            },
            ValueObj::UnsizedList(elem) => ValueObj::UnsizedList(Box::new(elem.map_tp(f, tvs))),
            ValueObj::Subr(_) => self,
            mono_value_pattern!() => self,
        }
    }

    pub fn try_map_tp<E>(
        self,
        f: &mut impl FnMut(TyParam) -> Result<TyParam, E>,
        tvs: &SharedFrees,
    ) -> Result<Self, E> {
        match self {
            ValueObj::Type(obj) => Ok(ValueObj::Type(obj.try_mapped_tp(f, tvs)?)),
            ValueObj::List(lis) => Ok(ValueObj::List(
                lis.iter()
                    .map(|v| v.clone().try_map_tp(f, tvs))
                    .collect::<Result<Arc<_>, _>>()?,
            )),
            ValueObj::Tuple(tup) => Ok(ValueObj::Tuple(
                tup.iter()
                    .map(|v| v.clone().try_map_tp(f, tvs))
                    .collect::<Result<Arc<_>, _>>()?,
            )),
            ValueObj::Set(st) => Ok(ValueObj::Set(
                st.into_iter()
                    .map(|v| v.try_map_tp(f, tvs))
                    .collect::<Result<Set<_>, _>>()?,
            )),
            ValueObj::Dict(dict) => Ok(ValueObj::Dict(
                dict.into_iter()
                    .map(|(k, v)| Ok((k.try_map_tp(f, tvs)?, v.try_map_tp(f, tvs)?)))
                    .collect::<Result<Dict<_, _>, _>>()?,
            )),
            ValueObj::Record(rec) => Ok(ValueObj::Record(
                rec.into_iter()
                    .map(|(k, v)| Ok((k, v.try_map_tp(f, tvs)?)))
                    .collect::<Result<Dict<_, _>, _>>()?,
            )),
            ValueObj::DataClass { name, fields } => Ok(ValueObj::DataClass {
                name,
                fields: fields
                    .into_iter()
                    .map(|(k, v)| Ok((k, v.try_map_tp(f, tvs)?)))
                    .collect::<Result<Dict<_, _>, _>>()?,
            }),
            ValueObj::UnsizedList(elem) => {
                Ok(ValueObj::UnsizedList(Box::new(elem.try_map_tp(f, tvs)?)))
            }
            ValueObj::Subr(_) => Ok(self),
            mono_value_pattern!() => Ok(self),
        }
    }

    pub fn replace_t(self, target: &Type, to: &Type, tvs: &SharedFrees) -> Self {
        self.map_t(&mut |t| t._replace(target, to, tvs))
    }

    pub fn replace_tp(self, target: &TyParam, to: &TyParam, tvs: &SharedFrees) -> Self {
        self.map_t(&mut |t| t._replace_tp(target, to, tvs))
    }

    pub fn contains(&self, val: &ValueObj) -> bool {
        match self {
            ValueObj::List(lis) => lis.iter().any(|v| v.contains(val)),
            ValueObj::Tuple(tup) => tup.iter().any(|v| v.contains(val)),
            ValueObj::Set(st) => st.iter().any(|v| v.contains(val)),
            ValueObj::Dict(dict) => dict.iter().any(|(k, v)| k.contains(val) || v.contains(val)),
            ValueObj::Record(rec) => rec.iter().any(|(_, v)| v.contains(val)),
            ValueObj::DataClass { fields, .. } => fields.iter().any(|(_, v)| v.contains(val)),
            ValueObj::UnsizedList(elem) => elem.contains(val),
            ValueObj::Type(t) => t.typ().contains_value(val),
            ValueObj::Subr(_) => self == val,
            mono_value_pattern!() => self == val,
        }
    }

    pub fn contains_type(&self, target: &Type) -> bool {
        match self {
            Self::Type(t) => t.typ().contains_type(target),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().any(|t| t.contains_type(target)),
            Self::UnsizedList(elem) => elem.contains_type(target),
            Self::Set(ts) => ts.iter().any(|t| t.contains_type(target)),
            Self::Dict(ts) => ts
                .iter()
                .any(|(k, v)| k.contains_type(target) || v.contains_type(target)),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().any(|(_, tp)| tp.contains_type(target))
            }
            Self::Subr(_) => false,
            mono_value_pattern!() => false,
        }
    }

    pub fn contains_tp(&self, target: &TyParam) -> bool {
        match self {
            Self::Type(t) => t.typ().contains_tp(target),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().any(|t| t.contains_tp(target)),
            Self::UnsizedList(elem) => elem.contains_tp(target),
            Self::Set(ts) => ts.iter().any(|t| t.contains_tp(target)),
            Self::Dict(ts) => ts
                .iter()
                .any(|(k, v)| k.contains_tp(target) || v.contains_tp(target)),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().any(|(_, tp)| tp.contains_tp(target))
            }
            Self::Subr(_) => false,
            mono_value_pattern!() => false,
        }
    }

    pub fn has_type_satisfies(&self, f: impl Fn(&Type) -> bool + Copy) -> bool {
        match self {
            Self::Type(t) => f(t.typ()),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().any(|t| t.has_type_satisfies(f)),
            Self::UnsizedList(elem) => elem.has_type_satisfies(f),
            Self::Set(ts) => ts.iter().any(|t| t.has_type_satisfies(f)),
            Self::Dict(ts) => ts
                .iter()
                .any(|(k, v)| k.has_type_satisfies(f) || v.has_type_satisfies(f)),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().any(|(_, tp)| tp.has_type_satisfies(f))
            }
            Self::Subr(_) => false,
            mono_value_pattern!() => false,
        }
    }

    pub fn has_unbound_var(&self) -> bool {
        match self {
            Self::Type(t) => t.typ().has_unbound_var(),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().any(|t| t.has_unbound_var()),
            Self::UnsizedList(elem) => elem.has_unbound_var(),
            Self::Set(ts) => ts.iter().any(|t| t.has_unbound_var()),
            Self::Dict(ts) => ts
                .iter()
                .any(|(k, v)| k.has_unbound_var() || v.has_unbound_var()),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().any(|(_, tp)| tp.has_unbound_var())
            }
            Self::Subr(_) => false,
            mono_value_pattern!() => false,
        }
    }

    pub fn has_undoable_linked_var(&self) -> bool {
        match self {
            Self::Type(t) => t.typ().has_undoable_linked_var(),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().any(|t| t.has_undoable_linked_var()),
            Self::UnsizedList(elem) => elem.has_undoable_linked_var(),
            Self::Set(ts) => ts.iter().any(|t| t.has_undoable_linked_var()),
            Self::Dict(ts) => ts
                .iter()
                .any(|(k, v)| k.has_undoable_linked_var() || v.has_undoable_linked_var()),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().any(|(_, tp)| tp.has_undoable_linked_var())
            }
            Self::Subr(_) => false,
            mono_value_pattern!() => false,
        }
    }

    pub fn has_qvar(&self) -> bool {
        match self {
            Self::Type(t) => t.typ().has_qvar(),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().any(|t| t.has_qvar()),
            Self::UnsizedList(elem) => elem.has_qvar(),
            Self::Set(ts) => ts.iter().any(|t| t.has_qvar()),
            Self::Dict(ts) => ts.iter().any(|(k, v)| k.has_qvar() || v.has_qvar()),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().any(|(_, tp)| tp.has_qvar())
            }
            Self::Subr(_) => false,
            mono_value_pattern!() => false,
        }
    }

    pub fn contains_tvar(&self, target: &FreeTyVar) -> bool {
        match self {
            Self::Type(t) => t.typ().contains_tvar(target),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().any(|t| t.contains_tvar(target)),
            Self::UnsizedList(elem) => elem.contains_tvar(target),
            Self::Set(ts) => ts.iter().any(|t| t.contains_tvar(target)),
            Self::Dict(ts) => ts
                .iter()
                .any(|(k, v)| k.contains_tvar(target) || v.contains_tvar(target)),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().any(|(_, tp)| tp.contains_tvar(target))
            }
            Self::Subr(_) => false,
            mono_value_pattern!() => false,
        }
    }

    pub fn qvars(&self) -> Set<(Str, Constraint)> {
        match self {
            Self::Type(t) => t.typ().qvars(),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().flat_map(|t| t.qvars()).collect(),
            Self::UnsizedList(elem) => elem.qvars(),
            Self::Set(ts) => ts.iter().flat_map(|t| t.qvars()).collect(),
            Self::Dict(ts) => ts
                .iter()
                .flat_map(|(k, v)| k.qvars().concat(v.qvars()))
                .collect(),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().flat_map(|(_, tp)| tp.qvars()).collect()
            }
            Self::Subr(_) => Set::new(),
            mono_value_pattern!() => Set::new(),
        }
    }

    pub fn typarams(&self) -> Vec<TyParam> {
        match self {
            Self::Type(t) => t.typ().typarams(),
            _ => Vec::new(),
        }
    }

    pub fn contained_ts(&self) -> Set<Type> {
        match self {
            Self::Type(t) => t.typ().contained_ts(),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().flat_map(|t| t.contained_ts()).collect(),
            Self::UnsizedList(elem) => elem.contained_ts(),
            Self::Set(ts) => ts.iter().flat_map(|t| t.contained_ts()).collect(),
            Self::Dict(ts) => ts
                .iter()
                .flat_map(|(k, v)| k.contained_ts().concat(v.contained_ts()))
                .collect(),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().flat_map(|(_, tp)| tp.contained_ts()).collect()
            }
            Self::Subr(_) => Set::new(),
            mono_value_pattern!() => Set::new(),
        }
    }

    pub fn dereference(&mut self) {
        *self = std::mem::take(self).map_t(&mut |mut t| {
            t.dereference();
            t
        });
    }

    pub fn variables(&self) -> Set<Str> {
        match self {
            Self::Type(t) => t.typ().variables(),
            Self::List(ts) | Self::Tuple(ts) => ts.iter().flat_map(|t| t.variables()).collect(),
            Self::UnsizedList(elem) => elem.variables(),
            Self::Set(ts) => ts.iter().flat_map(|t| t.variables()).collect(),
            Self::Dict(ts) => ts
                .iter()
                .flat_map(|(k, v)| k.variables().concat(v.variables()))
                .collect(),
            Self::Record(rec) | Self::DataClass { fields: rec, .. } => {
                rec.iter().flat_map(|(_, tp)| tp.variables()).collect()
            }
            Self::Subr(_) => Set::new(),
            mono_value_pattern!() => Set::new(),
        }
    }

    pub fn qual_name(&self) -> Option<Str> {
        match self {
            Self::Type(t) => Some(t.typ().qual_name()),
            Self::Subr(subr) => Some(subr.name()),
            Self::DataClass { name, .. } => Some(name.clone()),
            _ => None,
        }
    }

    pub fn is_failure(&self) -> bool {
        match self {
            Self::Type(t) => t.typ().is_failure(),
            Self::Failure => true,
            _ => false,
        }
    }
}

pub mod value_set {
    use crate::ty::{Type, ValueObj};
    use erg_common::set::Set;

    // false -> SyntaxError
    pub fn is_homogeneous(set: &Set<ValueObj>) -> bool {
        if let Some(first) = set.iter().next() {
            let l_first = first.class();
            // `Set` iteration order is guaranteed (if not changed)
            set.iter().skip(1).all(|c| c.class() == l_first)
        } else {
            true
        }
    }

    pub fn inner_class(set: &Set<ValueObj>) -> Type {
        set.iter()
            .next()
            .map(|elem| elem.class())
            .unwrap_or(Type::Never)
    }

    pub fn max(set: &Set<ValueObj>) -> Option<ValueObj> {
        if !is_homogeneous(set) {
            return None;
        }
        // try_cmp が None(比較不能)になりうるので unwrap せず None を返す
        set.iter()
            .try_fold(None::<&ValueObj>, |acc, x| match acc {
                None => Some(Some(x)),
                Some(m) => match x.try_cmp(m)? {
                    std::cmp::Ordering::Greater => Some(Some(x)),
                    _ => Some(Some(m)),
                },
            })
            .flatten()
            .cloned()
    }

    pub fn min(set: &Set<ValueObj>) -> Option<ValueObj> {
        if !is_homogeneous(set) {
            return None;
        }
        set.iter()
            .try_fold(None::<&ValueObj>, |acc, x| match acc {
                None => Some(Some(x)),
                Some(m) => match x.try_cmp(m)? {
                    std::cmp::Ordering::Less => Some(Some(x)),
                    _ => Some(Some(m)),
                },
            })
            .flatten()
            .cloned()
    }
}
