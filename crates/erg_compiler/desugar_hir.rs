use erg_common::Str;
use erg_common::log;
use erg_common::traits::Stream;

use crate::hir::{
    Accessor, Args, Block, Call, Def, Dict, Expr, GuardClause, HIR, List, Params, PosArg, ReDef,
    Set, Signature, Tuple,
};
use crate::ty::{ParamTy, SubrType};
use crate::varinfo::VarInfo;

/// Desugares HIR to make it more like Python semantics.
pub struct HIRDesugarer {}

impl HIRDesugarer {
    pub fn desugar(hir: HIR) -> HIR {
        log!(info "HIR desugaring process has started.");
        let mut hir = Self::desugar_class_member(hir);
        BlockParamRenamer::default().block(hir.module.iter_mut());
        log!(info "HIR desugaring process has completed.");
        hir
    }

    /// ```erg
    /// C = Class ...
    /// C.
    ///     _Self = C
    ///     a = C.x
    ///     x = 1
    ///     m(self) = ...
    /// ```
    /// ↓
    /// ```python
    /// class C:
    ///     def m(self): ...
    /// C._Self = C
    /// C.a = C.x
    /// C.x = 1
    /// ```
    fn desugar_class_member(mut hir: HIR) -> HIR {
        for chunk in hir.module.iter_mut() {
            Self::desugar_class_member_expr(chunk);
        }
        hir
    }

    fn desugar_class_member_expr(chunk: &mut Expr) {
        match chunk {
            Expr::ClassDef(class_def) => {
                let class = Expr::Accessor(Accessor::Ident(class_def.sig.ident().clone()));
                let mut static_members = vec![];
                for methods_ in class_def.methods_list.iter_mut() {
                    let block = std::mem::take(&mut methods_.defs);
                    let (methods, statics): (Vec<_>, Vec<_>) = block
                        .into_iter()
                        .partition(|attr| matches!(attr, Expr::Def(def) if def.sig.is_subr()));
                    methods_.defs.extend(methods);
                    static_members.extend(statics.into_iter().map(|expr| match expr {
                        Expr::Def(def) => {
                            let acc = class.clone().attr(def.sig.into_ident());
                            let redef = ReDef::new(acc, def.body.block);
                            Expr::ReDef(redef)
                        }
                        _ => expr,
                    }));
                }
                if !static_members.is_empty() {
                    *chunk = Expr::Compound(Block::new(
                        [vec![std::mem::take(chunk)], static_members].concat(),
                    ));
                }
            }
            Expr::Code(block) | Expr::Compound(block) => {
                for expr in block.iter_mut() {
                    Self::desugar_class_member_expr(expr);
                }
            }
            Expr::Def(def) => {
                for chunk in def.body.block.iter_mut() {
                    Self::desugar_class_member_expr(chunk);
                }
            }
            // `HIRLinker` binds the modules and embed as the argument for the `exec` function call
            Expr::Call(call) => {
                call.args.pos_args.iter_mut().for_each(|arg| {
                    Self::desugar_class_member_expr(&mut arg.expr);
                });
            }
            _ => {}
        };
    }
}

/// Passes the keyword arguments of a builtin by position where they can be.
///
/// The names of the parameters are Erg's. Python's function calls them something else or,
/// mostly, takes them by position only: `abs(n := -3)` cannot be `abs(n=-3)`. The arguments
/// are put (and evaluated) in the order of the parameters, up to one that is not given.
fn pass_builtin_args_by_position(call: &mut Call) {
    let args = &call.args;
    if args.kw_args.is_empty() || args.var_args.is_some() || args.kw_var.is_some() {
        return;
    }
    let callee = match (&call.attr_name, call.obj.as_ref()) {
        (Some(attr), _) => attr,
        (None, Expr::Accessor(Accessor::Ident(ident))) => ident,
        (None, Expr::Accessor(Accessor::Attr(attr))) => &attr.ident,
        _ => return,
    };
    if !callee.vi.kind.is_builtin() {
        return;
    }
    let Ok(subr) = <&SubrType>::try_from(&callee.vi.t) else {
        return;
    };
    // what comes after `*args` can only be passed by name
    if subr.var_params.is_some() {
        return;
    }
    // Python takes these by name only (`key`, `default`)
    let defaults = match &callee.inspect()[..] {
        "max" | "min" | "sort" | "sort!" => &[],
        _ => &subr.default_params[..],
    };
    let is_self = |param: &&ParamTy| param.name().is_some_and(|name| &name[..] == "self");
    let params = subr
        .non_default_params
        .iter()
        .skip_while(is_self)
        .chain(defaults)
        .map(|param| param.name().cloned())
        .collect::<Vec<_>>();
    for name in params.into_iter().skip(call.args.pos_args.len()) {
        let kw_args = &mut call.args.kw_args;
        let Some(i) = kw_args
            .iter()
            .position(|arg| Some(&arg.keyword.content) == name.as_ref())
        else {
            return;
        };
        let arg = kw_args.remove(i);
        call.args.pos_args.push(PosArg::new(arg.expr));
    }
}

/// Gives each parameter of a control block a Python name of its own.
///
/// The body of a `for!` or a `with!` and the arms of a `match` are written into the
/// function around them, where their parameters are locals like any other. A parameter
/// is a variable of the block, though: under its own name it would overwrite a
/// parameter of the function that has the same one, and hide what else is called that
/// (`match n: (len: Int) -> ...`) from the rest of the function.
#[derive(Default)]
struct BlockParamRenamer {
    /// The parameters in scope, the innermost last, with the name given to those of a
    /// control block
    scope: Vec<(Str, Option<Str>)>,
    fresh_n: usize,
}

impl BlockParamRenamer {
    fn block<'e>(&mut self, chunks: impl IntoIterator<Item = &'e mut Expr>) {
        for chunk in chunks {
            self.expr(chunk);
        }
    }

    fn rename(&self, name: &Str, vi: &mut VarInfo) {
        // a variable that hides the parameter is not one itself
        if !vi.is_parameter() {
            return;
        }
        if let Some((_, Some(new))) = self.scope.iter().rev().find(|(n, _)| n == name) {
            vi.py_name = Some(new.clone());
        }
    }

    fn fresh_name(&mut self, name: &str) -> Str {
        let mut fresh = name
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect::<String>();
        fresh.push_str(&format!("_{}__", self.fresh_n));
        self.fresh_n += 1;
        Str::from(fresh)
    }

    fn subr(&mut self, params: &mut Params, body: &mut Block, is_control: bool) {
        // evaluated outside
        for default in params.defaults.iter_mut() {
            self.expr(&mut default.default_val);
        }
        let outer = self.scope.len();
        let sigs = params
            .non_defaults
            .iter_mut()
            .chain(params.defaults.iter_mut().map(|param| &mut param.sig))
            .chain(params.var_params.as_deref_mut())
            .chain(params.kw_var_params.as_deref_mut());
        for sig in sigs {
            let Some(name) = sig.inspect().filter(|name| &name[..] != "_").cloned() else {
                continue;
            };
            let new = is_control.then(|| self.fresh_name(&name));
            if new.is_some() {
                sig.vi.py_name = new.clone();
            }
            self.scope.push((name, new));
        }
        for guard in params.guards.iter_mut() {
            match guard {
                GuardClause::Condition(cond) => self.expr(cond),
                GuardClause::Bind(def) => self.def(def),
            }
        }
        self.block(body.iter_mut());
        self.scope.truncate(outer);
    }

    fn def(&mut self, def: &mut Def) {
        match &mut def.sig {
            Signature::Subr(sig) => {
                sig.decorators = std::mem::take(&mut sig.decorators)
                    .into_iter()
                    .map(|mut deco| {
                        self.expr(&mut deco);
                        deco
                    })
                    .collect();
                self.subr(&mut sig.params, &mut def.body.block, false);
            }
            _ => self.block(def.body.block.iter_mut()),
        }
    }

    fn args(&mut self, args: &mut Args) {
        let pos_args = args.pos_args.iter_mut();
        for arg in pos_args.chain(args.var_args.as_deref_mut()) {
            self.expr(&mut arg.expr);
        }
        for arg in args.kw_args.iter_mut() {
            self.expr(&mut arg.expr);
        }
        if let Some(arg) = args.kw_var.as_deref_mut() {
            self.expr(&mut arg.expr);
        }
    }

    fn call(&mut self, call: &mut Call) {
        pass_builtin_args_by_position(call);
        self.expr(&mut call.obj);
        let is_control = call.attr_name.is_none()
            && matches!(
                call.obj.local_name(),
                Some("for" | "for!" | "match" | "match!" | "with!")
            );
        if !is_control {
            return self.args(&mut call.args);
        }
        for arg in call.args.pos_args.iter_mut() {
            match &mut arg.expr {
                Expr::Lambda(block) => self.subr(&mut block.params, &mut block.body, true),
                other => self.expr(other),
            }
        }
    }

    fn acc(&mut self, acc: &mut Accessor) {
        match acc {
            Accessor::Ident(ident) => {
                let name = ident.inspect().clone();
                self.rename(&name, &mut ident.vi);
            }
            Accessor::Attr(attr) => self.expr(&mut attr.obj),
        }
    }

    fn expr(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Literal(_) | Expr::Import(_) => {}
            Expr::Accessor(acc) => self.acc(acc),
            Expr::List(List::Normal(list)) => self.args(&mut list.elems),
            Expr::List(List::WithLength(list)) => {
                self.expr(&mut list.elem);
                if let Some(len) = list.len.as_deref_mut() {
                    self.expr(len);
                }
            }
            Expr::List(List::Comprehension(list)) => {
                self.expr(&mut list.elem);
                self.expr(&mut list.guard);
            }
            Expr::Tuple(Tuple::Normal(tuple)) => self.args(&mut tuple.elems),
            Expr::Set(Set::Normal(set)) => self.args(&mut set.elems),
            Expr::Set(Set::WithLength(set)) => {
                self.expr(&mut set.elem);
                self.expr(&mut set.len);
            }
            Expr::Dict(Dict::Normal(dict)) => {
                for kv in dict.kvs.iter_mut() {
                    self.expr(&mut kv.key);
                    self.expr(&mut kv.value);
                }
            }
            Expr::Dict(Dict::Comprehension(dict)) => {
                self.expr(&mut dict.key);
                self.expr(&mut dict.value);
                self.expr(&mut dict.guard);
            }
            Expr::Record(record) => {
                for attr in record.attrs.iter_mut() {
                    self.def(attr);
                }
            }
            Expr::BinOp(bin) => {
                self.expr(&mut bin.lhs);
                self.expr(&mut bin.rhs);
            }
            Expr::UnaryOp(unary) => self.expr(&mut unary.expr),
            Expr::Call(call) => self.call(call),
            Expr::Lambda(lambda) => self.subr(&mut lambda.params, &mut lambda.body, false),
            Expr::Def(def) => self.def(def),
            Expr::ClassDef(class) => {
                if let Some(sup) = class.require_or_sup.as_deref_mut() {
                    self.expr(sup);
                }
                for methods in class.methods_list.iter_mut() {
                    self.block(methods.defs.iter_mut());
                }
            }
            Expr::PatchDef(patch) => {
                self.expr(&mut patch.base);
                self.block(patch.methods.iter_mut());
            }
            Expr::ReDef(redef) => {
                self.acc(&mut redef.attr);
                self.block(redef.block.iter_mut());
            }
            Expr::TypeAsc(tasc) => self.expr(&mut tasc.expr),
            Expr::Code(block) | Expr::Compound(block) => self.block(block.iter_mut()),
            Expr::Dummy(dummy) => self.block(dummy.iter_mut()),
        }
    }
}
