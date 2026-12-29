use erg_common::Str;
use erg_common::log;
use erg_common::traits::Stream;

use erg_parser::ast::{self, ParamPattern, VarName, VisModifierSpec};
use erg_parser::token::{Token, TokenKind};

use crate::hir::{
    Accessor, Args, BinOp, Block, Call, ClassDef, Def, Dict, Expr, GuardClause, HIR, Identifier,
    KwArg, Lambda, List, Literal, MutConversion, Params, PatchDef, PosArg, ReDef, Set, Signature,
    Tuple, TypeAscription,
};
use crate::ty::constructors::{func0, func2};
use crate::ty::typaram::TyParam;
use crate::ty::value::{GenTypeObj, ValueObj};
use crate::ty::{HasType, ParamTy, SubrType, Type};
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

/// `c + 1` as the call of the implementation that the type checker took,
/// `c.__add__Nat__(1)`, if the class has several (`BinOp::overload`).
///
/// Python would have to choose by the value, which may be of a smaller type than the one that
/// was checked: `x: Int` can hold a `Nat`, but `c + x` is what `Add(Int)` says.
fn call_overload(bin: &mut BinOp) -> Option<Expr> {
    let name = bin.overload.take()?;
    let mut method = Identifier::public(&name);
    method.vi.t = bin.info.t.clone();
    method.vi.py_name = Some(name);
    let lhs = std::mem::take(bin.lhs.as_mut());
    let rhs = std::mem::take(bin.rhs.as_mut());
    Some(lhs.method_call_expr(method, Args::single(PosArg::new(rhs))))
}

/// Defines the operators that a class implements for several types under their own names.
///
/// ```python
/// class C:
///     def __add__Nat__(self, other): ...
///     def __add__Int__(self, other): ...
///     def __add__(self, other):
///         return self.__add__Nat__(other) if other in Nat else self.__add__Int__(other)
/// ```
///
/// This is for where the type checker does not know the class (`x + 1` with `x: T`), and for
/// Python. In a subclass, what no implementation of its own accepts is the superclass's.
fn define_overloaded_operators(class: &mut ClassDef) {
    let mut overloads: Vec<(Str, Vec<Def>)> = vec![];
    for def in class.methods_list.iter().flat_map(|m| m.defs.iter()) {
        let Expr::Def(def) = def else { continue };
        let ident = def.sig.ident();
        let is_overload = ident.vi.py_name.as_ref().is_some_and(|py_name| {
            ident.inspect().ends_with("__")
                && py_name.len() > ident.inspect().len()
                && py_name.starts_with(&ident.inspect()[..])
        });
        if !is_overload {
            continue;
        }
        match overloads.iter_mut().find(|(n, _)| n == ident.inspect()) {
            Some((_, defs)) => defs.push(def.clone()),
            None => overloads.push((ident.inspect().clone(), vec![def.clone()])),
        }
    }
    let sup = match class.obj.as_ref() {
        GenTypeObj::Subclass(sub) => class
            .require_or_sup
            .as_deref()
            .filter(|expr| expr.is_acc())
            .cloned()
            .or_else(|| Expr::try_from_type(sub.sup.typ().derefine()).ok()),
        _ => None,
    };
    for (name, defs) in overloads {
        if let Some(def) = overloaded_operator(&name, defs, sup.clone())
            && let Some(methods) = class.methods_list.last_mut()
        {
            methods.defs.push(Expr::Def(def));
        }
    }
}

fn overloaded_operator(name: &Str, defs: Vec<Def>, sup: Option<Expr>) -> Option<Def> {
    let mut operator = defs.first()?.clone();
    let Signature::Subr(sig) = &mut operator.sig else {
        return None;
    };
    sig.ident.vi.py_name = None;
    sig.decorators = Default::default();
    sig.return_t_spec = None;
    let mut args = vec![];
    for (param, name) in sig.params.non_defaults.iter_mut().zip(["self", "other"]) {
        let name = VarName::from_static(name);
        param.raw.pat = ParamPattern::VarName(name.clone());
        param.raw.t_spec = None;
        param.t_spec_as_expr = None;
        if args.len() == 1 {
            // the types of the implementations differ: nothing is to be converted to one
            param.vi.t = Type::Obj;
        }
        let raw = ast::Identifier::new(VisModifierSpec::Private, name);
        let ident = Identifier::new(raw, None, param.vi.clone());
        args.push(Expr::Accessor(Accessor::Ident(ident)));
    }
    let [this, other] = <[Expr; 2]>::try_from(args).ok()?;
    let mut value = sup.map(|sup| {
        let args = vec![PosArg::new(this.clone()), PosArg::new(other.clone())];
        sup.attr_expr(Identifier::public(name))
            .call_expr(Args::pos_only(args, None))
    });
    // the first one that accepts the value, as the type checker takes the first
    for def in defs.into_iter().rev() {
        let Signature::Subr(sig) = def.sig else {
            continue;
        };
        let call = this.clone().method_call_expr(
            Identifier::public(sig.ident.vi.py_name.as_ref()?),
            Args::single(PosArg::new(other.clone())),
        );
        let t_spec = sig.params.non_defaults.into_iter().nth(1)?.t_spec_as_expr;
        value = Some(match (t_spec, value) {
            (Some(t_spec), Some(rest)) => {
                let op = Token::dummy(TokenKind::ContainsOp, "contains");
                let info = VarInfo {
                    t: func2(Type::Type, Type::Obj, Type::Bool),
                    ..VarInfo::default()
                };
                let cond = Expr::BinOp(BinOp::new(op, t_spec, other.clone(), info));
                if_else(cond, call, rest)
            }
            (_, _) => call,
        });
    }
    operator.body.block = Block::new(vec![value?]);
    Some(operator)
}

fn if_else(cond: Expr, then: Expr, else_: Expr) -> Expr {
    let branch = |expr: Expr| {
        let op = Token::dummy(TokenKind::FuncArrow, "->");
        let t = func0(Type::Obj);
        let body = Block::new(vec![expr]);
        let lambda = Lambda::new(0, Params::empty(), op, None, vec![], body, t);
        PosArg::new(Expr::Lambda(lambda))
    };
    let args = vec![PosArg::new(cond), branch(then), branch(else_)];
    let if_ = Expr::Accessor(Accessor::Ident(Identifier::private("if")));
    if_.call_expr(Args::pos_only(args, None))
}

/// `/` is `__div__` in Erg and `__truediv__` in Python.
fn rename_div(ident: &mut Identifier) {
    if &ident.inspect()[..] == "__div__"
        && ident
            .vi
            .py_name
            .as_ref()
            .is_none_or(|name| &name[..] == "__div__")
    {
        ident.vi.py_name = Some(Str::ever("__truediv__"));
    }
}

/// Registers the members of a glue patch, `P = Patch Str, Impl := Reverse`, at run time.
///
/// ```python
/// @glue_patch__("<module>::Reverse", "rev", Str)
/// def P_rev(self): ...
/// ```
///
/// Where the class of a value is known, `x.rev()` is `P_rev(x)`. Where only the trait is,
/// `read_through_patches` finds the function by the value.
fn register_glue_patch(patch: &mut PatchDef) {
    let Some(glue) = patch.glue.take() else {
        return;
    };
    let bases = patch_bases(Some(patch.base.as_ref()), &glue.sub_type);
    for def in patch.methods.iter_mut() {
        let Expr::Def(def) = def else {
            continue;
        };
        let ident = def.sig.ident();
        let mut args = vec![
            str_arg(&glue.sup_trait.qual_name()),
            str_arg(ident.inspect()),
        ];
        args.extend(bases.iter().cloned().map(PosArg::new));
        let register = runtime_name("glue_patch__").call_expr(Args::pos_only(args, None));
        if let Signature::Subr(sig) = &mut def.sig {
            sig.decorators.insert(register);
        } else if let Some(value) = def.body.block.last_mut() {
            let member = std::mem::take(value);
            *value = register.call_expr(Args::single(PosArg::new(member)));
        }
    }
}

/// The classes to tell the base of a patch by at run time
fn patch_bases(base: Option<&Expr>, t: &Type) -> Vec<Expr> {
    let class = base.filter(|base| base.is_acc() && !base.ref_t().is_poly_meta_type());
    match (t, class) {
        (Type::Or(ts), _) => ts.iter().flat_map(|t| patch_bases(base, t)).collect(),
        (_, Some(class)) => vec![class.clone()],
        // the elements tell a patch for `[Int; _]` from one for `[Str; _]`
        (Type::Poly { name, params }, _) if matches!(&name[..], "List" | "Set") => {
            let elems = match params.first() {
                Some(TyParam::Type(elem)) if !elem.has_qvar() => patch_bases(None, elem),
                _ => vec![],
            };
            let class = runtime_name(name);
            if elems.is_empty() {
                return vec![class];
            }
            let of = |elem| {
                let args = vec![PosArg::new(class.clone()), PosArg::new(elem)];
                runtime_name("collection_of__").call_expr(Args::pos_only(args, None))
            };
            elems.into_iter().map(of).collect()
        }
        (t, None) => Expr::try_from_type(t.derefine()).into_iter().collect(),
    }
}

fn runtime_name(name: &str) -> Expr {
    Expr::Accessor(Accessor::Ident(Identifier::public(name)))
}

fn str_arg(s: &str) -> PosArg {
    let token = Token::new_fake(TokenKind::StrLit, format!("\"{s}\""), 0, 0, 0);
    PosArg::new(Expr::Literal(Literal::new(
        ValueObj::Str(Str::rc(s)),
        token,
    )))
}

/// `x.rev` as `glued__(x, "<module>::Reverse", "rev").rev` if `rev` is a member that a trait
/// declares: the class of `x` may have it from a glue patch.
fn read_through_patches(obj: &mut Expr, member: &Identifier) {
    // Python's names for the members of the builtin traits are found in the class
    if !member.vi.ctx.is_trait() || member.vi.kind.is_builtin() || member.vi.py_name.is_some() {
        return;
    }
    let receiver = std::mem::take(obj);
    let args = vec![
        PosArg::new(receiver),
        str_arg(member.vi.def_namespace()),
        str_arg(member.inspect()),
    ];
    *obj = runtime_name("glued__").call_expr(Args::pos_only(args, None));
}

/// The `_` in a type to test a value by (`x in [Int; _]`, `match x: (y: List(Int, _)) -> ...`)
/// is no variable: it accepts any length, or any type. `None` stands for it at run time.
fn open_lengths(typ: &mut Expr) {
    let is_open = |expr: &Expr| matches!(expr, Expr::Accessor(Accessor::Ident(ident)) if &ident.inspect()[..] == "_");
    let open_args = |args: &mut Args| {
        for arg in args.pos_args.iter_mut() {
            open_lengths(&mut arg.expr);
        }
        for arg in args.kw_args.iter_mut() {
            open_lengths(&mut arg.expr);
        }
    };
    match typ {
        _ if is_open(typ) => *typ = none_literal(),
        Expr::List(List::WithLength(list)) => {
            open_lengths(&mut list.elem);
            if list.len.as_deref().is_some_and(is_open) {
                list.len = None;
            }
        }
        // a set of types is a type itself, so the length has to be told apart
        Expr::Set(Set::WithLength(set)) => {
            open_lengths(&mut set.elem);
            open_lengths(&mut set.len);
            let args = [set.elem.as_mut(), set.len.as_mut()]
                .map(|arg| PosArg::new(std::mem::take(arg)))
                .to_vec();
            *typ = runtime_name("set_type__").call_expr(Args::pos_only(args, None));
        }
        Expr::List(List::Normal(list)) => open_args(&mut list.elems),
        Expr::Tuple(Tuple::Normal(tuple)) => open_args(&mut tuple.elems),
        Expr::Set(Set::Normal(set)) => open_args(&mut set.elems),
        Expr::Dict(Dict::Normal(dict)) => {
            for kv in dict.kvs.iter_mut() {
                open_lengths(&mut kv.key);
                open_lengths(&mut kv.value);
            }
        }
        Expr::Call(call) => open_args(&mut call.args),
        Expr::BinOp(bin) => {
            open_lengths(&mut bin.lhs);
            open_lengths(&mut bin.rhs);
        }
        _ => {}
    }
}

fn none_literal() -> Expr {
    let token = Token::new_fake(TokenKind::NoneLit, "None", 0, 0, 0);
    Expr::Literal(Literal::new(ValueObj::None, token))
}

/// `n as Int! or NoneType` as `convert_mut__(n, cell_as__(IntMut))`. What is an `Int!` for
/// sure is left to the backends (`hir::mutable_cast_class`).
fn convert_cast(tasc: &mut TypeAscription) {
    let spec_t = &tasc.spec.spec_t;
    if !tasc.spec.kind().is_force_cast() || spec_t.builtin_mut_class_py_name().is_some() {
        return;
    }
    let Some(conversion) = MutConversion::new(spec_t, tasc.expr.ref_t()) else {
        return;
    };
    let value = std::mem::take(tasc.expr.as_mut());
    let args = vec![
        PosArg::new(value),
        PosArg::new(conversion_expr(&conversion)),
    ];
    *tasc.expr = runtime_name("convert_mut__").call_expr(Args::pos_only(args, None));
}

fn conversion_expr(conversion: &MutConversion) -> Expr {
    let or_none = |conversion: Option<&MutConversion>| match conversion {
        Some(conversion) => conversion_expr(conversion),
        None => none_literal(),
    };
    // the parameters that can be passed by name
    let mut kw_args = vec![];
    let (name, args) = match conversion {
        MutConversion::Cell(classes) => (
            "cell_as__",
            classes.iter().map(|class| runtime_name(class)).collect(),
        ),
        MutConversion::Func { params, return_ } => {
            let mut args = vec![or_none(return_.as_deref())];
            args.extend(params.iter().map(|(_, param)| or_none(param.as_ref())));
            for (name, param) in params {
                if let Some((name, param)) = name.as_ref().zip(param.as_ref()) {
                    let keyword = Token::new_fake(TokenKind::Symbol, name.clone(), 0, 0, 0);
                    kw_args.push(KwArg::new(keyword, conversion_expr(param)));
                }
            }
            ("func_as__", args)
        }
    };
    let args = args.into_iter().map(PosArg::new).collect();
    runtime_name(name).call_expr(Args::new(args, None, kw_args, None, None))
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
        if let Some(attr_name) = &mut call.attr_name {
            rename_div(attr_name);
        }
        self.expr(&mut call.obj);
        if let Some(attr_name) = &call.attr_name {
            read_through_patches(&mut call.obj, attr_name);
        }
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
            Accessor::Attr(attr) => {
                rename_div(&mut attr.ident);
                self.expr(&mut attr.obj);
                read_through_patches(&mut attr.obj, &attr.ident);
            }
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
                if bin.op.is(TokenKind::ContainsOp) {
                    open_lengths(&mut bin.lhs);
                }
                self.expr(&mut bin.lhs);
                self.expr(&mut bin.rhs);
                if let Some(call) = call_overload(bin) {
                    *expr = call;
                }
            }
            Expr::UnaryOp(unary) => self.expr(&mut unary.expr),
            Expr::Call(call) => self.call(call),
            Expr::Lambda(lambda) => self.subr(&mut lambda.params, &mut lambda.body, false),
            Expr::Def(def) => self.def(def),
            Expr::ClassDef(class) => {
                define_overloaded_operators(class);
                for def in class.all_methods_mut() {
                    if let Expr::Def(def) = def {
                        rename_div(def.sig.ident_mut());
                    }
                }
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
                register_glue_patch(patch);
            }
            Expr::ReDef(redef) => {
                self.acc(&mut redef.attr);
                self.block(redef.block.iter_mut());
            }
            Expr::TypeAsc(tasc) => {
                self.expr(&mut tasc.expr);
                convert_cast(tasc);
            }
            Expr::Code(block) | Expr::Compound(block) => self.block(block.iter_mut()),
            Expr::Dummy(dummy) => self.block(dummy.iter_mut()),
        }
    }
}
