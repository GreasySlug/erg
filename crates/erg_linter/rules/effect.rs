//! Rules that use Erg's effect system.
//!
//! - `effect_free_proc`: a procedure (`f! x = ...`) whose body has no side
//!   effects could be a plain function (`f x = ...`). There is no direct Clippy
//!   analogue — this leverages Erg's `!`/effect distinction.
//!
//! A procedure needs its `!` for one of the two things the compiler's
//! `SideEffectChecker` refuses in a function: a **procedure call** (the callee's
//! type is procedural (`=>`), or it is a `!`-method), or **reading a mutable
//! object** that is neither a parameter nor defined in the procedure
//! (`get!() = counter` with `counter = !0`). We scan the body for both.

use erg_common::error::Location;
use erg_common::pathutil::NormalizedPathBuf;
use erg_common::traits::{Locational, Stream};

use erg_compiler::hir::{Accessor, Dict, Expr, List, Set, Signature, Tuple};
use erg_compiler::ty::HasType;
use erg_compiler::varinfo::VarInfo;

use crate::Linter;
use crate::warn::effect_free_proc;

impl Linter {
    pub(crate) fn lint_effect_free_proc(&mut self, expr: &Expr) {
        if let Expr::Def(def) = expr {
            let scope = Scope {
                module: &def.sig.ident().vi.def_loc.module,
                loc: def.loc(),
            };
            if def.sig.is_subr()
                && def.sig.is_procedural()
                && !def.body.block.iter().any(|e| has_effect(e, Some(&scope)))
            {
                // suggest the same name without the trailing `!`
                let suggested = def.sig.inspect().trim_end_matches('!').to_string();
                self.warns.push(effect_free_proc(
                    self.input(),
                    line!() as usize,
                    self.caused_by(),
                    def.sig.loc(),
                    &suggested,
                ));
            }
        }
        self.check_recursively(&Self::lint_effect_free_proc, expr);
    }
}

/// The procedure whose body is being scanned: reading a mutable object that
/// was defined out of it is an effect of it.
struct Scope<'a> {
    module: &'a Option<NormalizedPathBuf>,
    loc: Location,
}

impl Scope<'_> {
    /// Whether `vi` was defined in the procedure.
    fn defines(&self, vi: &VarInfo) -> bool {
        let pos = |ln: Option<u32>, col: Option<u32>| Some((ln?, col?));
        let def = vi.def_loc.loc;
        let inside = || {
            let begin = pos(self.loc.ln_begin(), self.loc.col_begin())?;
            let end = pos(self.loc.ln_end(), self.loc.col_end())?;
            let def_begin = pos(def.ln_begin(), def.col_begin())?;
            Some(begin <= def_begin && def_begin < end)
        };
        &vi.def_loc.module == self.module && inside().unwrap_or(false)
    }
}

/// Whether evaluating `expr` (or any sub-expression) performs a side effect,
/// i.e. calls a procedure (`=>`-typed callee or a `!`-method).
///
/// Reading a mutable variable is not counted: that is an effect of the
/// procedure that does it, not something that makes two evaluations differ.
pub(crate) fn expr_has_effect(expr: &Expr) -> bool {
    has_effect(expr, None)
}

fn has_effect(expr: &Expr, scope: Option<&Scope>) -> bool {
    if let Expr::Call(call) = expr
        && (call.obj.ref_t().is_procedure()
            || call
                .attr_name
                .as_ref()
                .is_some_and(|name| name.is_procedural()))
    {
        return true;
    }
    // recurse into children (mirrors `Linter::check_recursively`)
    match expr {
        Expr::Record(record) => record.attrs.iter().any(|attr| {
            attr.body.block.iter().any(|e| has_effect(e, scope))
                || subr_defaults_have_effect(&attr.sig, scope)
        }),
        Expr::List(List::Normal(lis)) => lis
            .elems
            .pos_args
            .iter()
            .any(|e| has_effect(&e.expr, scope)),
        Expr::List(List::WithLength(lis)) => {
            has_effect(&lis.elem, scope) || lis.len.as_deref().is_some_and(|e| has_effect(e, scope))
        }
        Expr::List(List::Comprehension(lis)) => {
            has_effect(&lis.elem, scope) || has_effect(&lis.guard, scope)
        }
        Expr::Tuple(Tuple::Normal(tup)) => tup
            .elems
            .pos_args
            .iter()
            .any(|e| has_effect(&e.expr, scope)),
        Expr::Set(Set::Normal(set)) => set
            .elems
            .pos_args
            .iter()
            .any(|e| has_effect(&e.expr, scope)),
        Expr::Set(Set::WithLength(set)) => {
            has_effect(&set.elem, scope) || has_effect(&set.len, scope)
        }
        Expr::Dict(Dict::Normal(dic)) => dic
            .kvs
            .iter()
            .any(|kv| has_effect(&kv.key, scope) || has_effect(&kv.value, scope)),
        Expr::BinOp(binop) => has_effect(&binop.lhs, scope) || has_effect(&binop.rhs, scope),
        Expr::UnaryOp(unaryop) => has_effect(&unaryop.expr, scope),
        Expr::Call(call) => {
            has_effect(&call.obj, scope) || call.args.iter().any(|e| has_effect(e, scope))
        }
        Expr::Def(def) => {
            def.body.block.iter().any(|e| has_effect(e, scope))
                || subr_defaults_have_effect(&def.sig, scope)
        }
        Expr::Lambda(lambda) => {
            lambda.body.iter().any(|e| has_effect(e, scope))
                || lambda
                    .params
                    .defaults
                    .iter()
                    .any(|p| has_effect(&p.default_val, scope))
        }
        Expr::ReDef(redef) => {
            acc_has_effect(&redef.attr, scope) || redef.block.iter().any(|e| has_effect(e, scope))
        }
        Expr::TypeAsc(tasc) => has_effect(&tasc.expr, scope),
        Expr::Accessor(acc) => acc_has_effect(acc, scope),
        Expr::Compound(exprs) => exprs.iter().any(|e| has_effect(e, scope)),
        Expr::Dummy(exprs) => exprs.iter().any(|e| has_effect(e, scope)),
        _ => false,
    }
}

fn subr_defaults_have_effect(sig: &Signature, scope: Option<&Scope>) -> bool {
    matches!(sig, Signature::Subr(subr) if subr
        .params
        .defaults
        .iter()
        .any(|p| has_effect(&p.default_val, scope)))
}

/// Mirrors what `SideEffectChecker` refuses in a function ("cannot access a
/// mutable object in a function"): without the `!`, the procedure would be one.
fn touches_outer_mut(acc: &Accessor, scope: &Scope) -> bool {
    let vi = acc.var_info();
    !vi.is_parameter()
        && acc.ref_t().contains_mut_type()
        && acc.root_obj().is_none_or(|obj| !obj.ref_t().is_ref())
        && !scope.defines(vi)
}

fn acc_has_effect(acc: &Accessor, scope: Option<&Scope>) -> bool {
    if scope.is_some_and(|scope| touches_outer_mut(acc, scope)) {
        return true;
    }
    match acc {
        Accessor::Attr(attr) => has_effect(&attr.obj, scope),
        Accessor::Ident(_) => false,
    }
}
