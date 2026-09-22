use erg_common::Str;
use erg_common::error::{Location, did_you_mean};
use erg_common::switch_lang;
use erg_common::traits::{Locational, Stream};

use crate::Parser;
use crate::ast::*;
use crate::desugar::Desugarer;
use crate::error::ParseError;
use crate::show::SourceDisplay;
use crate::token::{Token, TokenKind};

// The APIs defined below are also used by `ASTLowerer` to interpret expressions as types.
impl Parser {
    pub fn validate_const_expr(expr: Expr) -> Result<ConstExpr, ParseError> {
        match expr {
            Expr::Literal(l) => Ok(ConstExpr::Lit(l)),
            Expr::Accessor(acc) => match acc {
                Accessor::Ident(local) => Ok(ConstExpr::Accessor(ConstAccessor::Local(local))),
                Accessor::Attr(attr) => {
                    let expr = Self::validate_const_expr(*attr.obj)?;
                    Ok(ConstExpr::Accessor(ConstAccessor::Attr(
                        ConstAttribute::new(expr, attr.ident),
                    )))
                }
                other => Err(ParseError::feature_error(
                    line!() as usize,
                    other.loc(),
                    "complex const accessor",
                )),
            },
            Expr::List(list) => match list {
                List::Normal(lis) => {
                    let (elems, ..) = lis.elems.deconstruct();
                    let mut const_elems = vec![];
                    for elem in elems.into_iter() {
                        let const_expr = Self::validate_const_expr(elem.expr)?;
                        const_elems.push(ConstPosArg::new(const_expr));
                    }
                    let elems = ConstArgs::pos_only(const_elems, None);
                    let const_lis = ConstNormalList::new(lis.l_sqbr, lis.r_sqbr, elems, None);
                    Ok(ConstExpr::List(ConstList::Normal(const_lis)))
                }
                List::WithLength(lis) => {
                    let elem = Self::validate_const_expr(lis.elem.expr)?;
                    let len = Self::validate_const_expr(*lis.len)?;
                    let const_lis = ConstListWithLength::new(lis.l_sqbr, lis.r_sqbr, elem, len);
                    Ok(ConstExpr::List(ConstList::WithLength(const_lis)))
                }
                other => Err(ParseError::feature_error(
                    line!() as usize,
                    other.loc(),
                    "const list comprehension",
                )),
            },
            Expr::Set(set) => match set {
                Set::Normal(set) => {
                    let (elems, ..) = set.elems.deconstruct();
                    let mut const_elems = vec![];
                    for elem in elems.into_iter() {
                        let const_expr = Self::validate_const_expr(elem.expr)?;
                        const_elems.push(ConstPosArg::new(const_expr));
                    }
                    let elems = ConstArgs::pos_only(const_elems, None);
                    let const_set = ConstNormalSet::new(set.l_brace, set.r_brace, elems);
                    Ok(ConstExpr::Set(ConstSet::Normal(const_set)))
                }
                Set::Comprehension(set) => {
                    let elem = set
                        .layout
                        .map(|ex| Self::validate_const_expr(*ex))
                        .transpose()?;
                    let mut generators = vec![];
                    for (name, generator) in set.generators.into_iter() {
                        let pred = Self::validate_const_expr(generator)?;
                        generators.push((name, pred));
                    }
                    let guard = set
                        .guard
                        .map(|ex| Self::validate_const_expr(*ex))
                        .transpose()?;
                    let const_set_comp = ConstSetComprehension::new(
                        set.l_brace,
                        set.r_brace,
                        elem,
                        generators,
                        guard,
                    );
                    Ok(ConstExpr::Set(ConstSet::Comprehension(const_set_comp)))
                }
                // a set comprehension is only ever a refinement in a constant
                // position, so the two share one node there
                Set::Refinement(set) => {
                    let typ = Self::validate_const_expr(*set.typ)?;
                    let pred = Self::validate_const_expr(*set.pred)?;
                    let const_set_comp = ConstSetComprehension::new(
                        set.l_brace,
                        set.r_brace,
                        None,
                        vec![(set.var, typ)],
                        Some(pred),
                    );
                    Ok(ConstExpr::Set(ConstSet::Comprehension(const_set_comp)))
                }
                other => Err(ParseError::feature_error(
                    line!() as usize,
                    other.loc(),
                    "const set with length",
                )),
            },
            Expr::Dict(dict) => match dict {
                Dict::Normal(dict) => {
                    let mut const_kvs = vec![];
                    for kv in dict.kvs.into_iter() {
                        let key = Self::validate_const_expr(kv.key)?;
                        let value = Self::validate_const_expr(kv.value)?;
                        const_kvs.push(ConstKeyValue::new(key, value));
                    }
                    let const_dict = ConstDict::new(dict.l_brace, dict.r_brace, const_kvs);
                    Ok(ConstExpr::Dict(const_dict))
                }
                other => Err(ParseError::feature_error(
                    line!() as usize,
                    other.loc(),
                    "const dict comprehension",
                )),
            },
            Expr::Tuple(tuple) => match tuple {
                Tuple::Normal(tup) => {
                    let (elems, _, _, _, paren) = tup.elems.deconstruct();
                    let mut const_elems = vec![];
                    for elem in elems.into_iter() {
                        let const_expr = Self::validate_const_expr(elem.expr)?;
                        const_elems.push(ConstPosArg::new(const_expr));
                    }
                    let elems = ConstArgs::pos_only(const_elems, paren);
                    let const_tup = ConstTuple::new(elems);
                    Ok(ConstExpr::Tuple(const_tup))
                }
                other => Err(ParseError::feature_error(
                    line!() as usize,
                    other.loc(),
                    "const tuple comprehension",
                )),
            },
            Expr::BinOp(bin) => {
                let mut args = bin.args.into_iter();
                let lhs = Self::validate_const_expr(*args.next().unwrap())?;
                let rhs = Self::validate_const_expr(*args.next().unwrap())?;
                Ok(ConstExpr::BinOp(ConstBinOp::new(bin.op, lhs, rhs)))
            }
            Expr::UnaryOp(unary) => {
                let mut args = unary.args.into_iter();
                let arg = Self::validate_const_expr(*args.next().unwrap())?;
                Ok(ConstExpr::UnaryOp(ConstUnaryOp::new(unary.op, arg)))
            }
            Expr::Call(call) => {
                let obj = Self::validate_const_expr(*call.obj)?;
                /*let ConstExpr::Accessor(acc) = obj else {
                    return Err(ParseError::feature_error(
                        line!() as usize,
                        obj.loc(),
                        "complex const function call",
                    ));
                };*/
                let attr_name = call.attr_name;
                let (pos_args, _, _, _, paren) = call.args.deconstruct();
                let mut const_pos_args = vec![];
                for elem in pos_args.into_iter() {
                    let const_expr = Self::validate_const_expr(elem.expr)?;
                    const_pos_args.push(ConstPosArg::new(const_expr));
                }
                let args = ConstArgs::pos_only(const_pos_args, paren);
                Ok(ConstExpr::App(ConstApp::new(obj, attr_name, args)))
            }
            Expr::Def(def) => Self::validate_const_def(def).map(ConstExpr::Def),
            Expr::Lambda(lambda) => {
                let body = Self::validate_const_block(lambda.body)?;
                let lambda = ConstLambda::new(lambda.sig, lambda.op, body, lambda.id);
                Ok(ConstExpr::Lambda(lambda))
            }
            Expr::Record(rec) => {
                let rec = match rec {
                    Record::Normal(rec) => rec,
                    Record::Mixed(mixed) => Desugarer::desugar_shortened_record_inner(mixed),
                };
                let mut const_fields = vec![];
                for attr in rec.attrs.into_iter() {
                    const_fields.push(Self::validate_const_def(attr)?);
                }
                Ok(ConstExpr::Record(ConstRecord::new(
                    rec.l_brace,
                    rec.r_brace,
                    const_fields,
                )))
            }
            Expr::TypeAscription(tasc) => {
                let expr = Self::validate_const_expr(*tasc.expr)?;
                Ok(ConstExpr::TypeAsc(ConstTypeAsc::new(expr, tasc.t_spec)))
            }
            other => Err(ParseError::syntax_error(
                line!() as usize,
                other.loc(),
                switch_lang!(
                    "japanese" => "この式はコンパイル時計算できないため、型引数には使用できません",
                    "simplified_chinese" => "此表达式在编译时不可计算，因此不能用作类型参数",
                    "traditional_chinese" => "此表達式在編譯時不可計算，因此不能用作類型參數",
                    "english" => "this expression is not computable at the compile-time, so cannot used as a type-argument",
                ),
                None,
            )),
        }
    }

    pub fn validate_const_block(block: Block) -> Result<ConstBlock, ParseError> {
        let mut const_block = vec![];
        for expr in block.into_iter() {
            let const_expr = Self::validate_const_expr(expr)?;
            const_block.push(const_expr);
        }
        Ok(ConstBlock::new(const_block))
    }

    fn validate_const_def(def: Def) -> Result<ConstDef, ParseError> {
        let block = Self::validate_const_block(def.body.block)?;
        let body = ConstDefBody::new(def.body.op, block, def.body.id);
        let Some(ident) = def.sig.ident() else {
            let err = ParseError::feature_error(line!() as usize, def.sig.loc(), "def pattern");
            return Err(err);
        };
        let ident = ident.clone();
        // A subroutine's parameters belong to its definition. Keeping only the
        // identifier turned `F(X) = ...` into `F = ...`, so a definition inside
        // a const function's body was evaluated with its parameters unbound.
        let subr_sig = match def.sig {
            Signature::Subr(subr) => Some(subr),
            Signature::Var(_) => None,
        };
        Ok(ConstDef::new(ident, body, subr_sig))
    }

    fn accessor_to_type_spec(accessor: Accessor) -> Result<TypeSpec, ParseError> {
        let t_spec = match accessor {
            Accessor::Ident(ident) => TypeSpec::mono(ident),
            Accessor::TypeApp(tapp) => {
                let spec = Self::expr_to_type_spec(*tapp.obj)?;
                TypeSpec::type_app(spec, tapp.type_args)
            }
            Accessor::Attr(attr) => {
                let namespace = *attr.obj;
                let predecl = PreDeclTypeSpec::attr(namespace, attr.ident);
                TypeSpec::PreDeclTy(predecl)
            }
            other => {
                let err = ParseError::simple_syntax_error(line!() as usize, other.loc());
                return Err(err);
            }
        };
        Ok(t_spec)
    }

    fn args_to_const_args(args: Args) -> Result<ConstArgs, ParseError> {
        let (_pos_args, _var_args, _kw_args, _kw_var, paren) = args.deconstruct();
        let mut pos_args = vec![];
        for arg in _pos_args.into_iter() {
            let const_expr = Self::validate_const_expr(arg.expr)?;
            pos_args.push(ConstPosArg::new(const_expr));
        }
        let var_args = if let Some(var_args) = _var_args {
            let const_var_args = Self::validate_const_expr(var_args.expr)?;
            Some(ConstPosArg::new(const_var_args))
        } else {
            None
        };
        let mut kw_args = vec![];
        for arg in _kw_args.into_iter() {
            let const_expr = Self::validate_const_expr(arg.expr)?;
            kw_args.push(ConstKwArg::new(arg.keyword, const_expr));
        }
        let kw_var = if let Some(kw_var) = _kw_var {
            let const_kw_var = Self::validate_const_expr(kw_var.expr)?;
            Some(ConstPosArg::new(const_kw_var))
        } else {
            None
        };
        Ok(ConstArgs::new(pos_args, var_args, kw_args, kw_var, paren))
    }

    fn acc_to_const_acc(accessor: Accessor) -> Result<ConstAccessor, ParseError> {
        match accessor {
            Accessor::Ident(ident) => Ok(ConstAccessor::Local(ident)),
            Accessor::Attr(attr) => {
                let obj = Self::validate_const_expr(*attr.obj)?;
                Ok(ConstAccessor::Attr(ConstAttribute::new(obj, attr.ident)))
            }
            other => {
                let err = ParseError::simple_syntax_error(line!() as usize, other.loc());
                Err(err)
            }
        }
    }

    pub(crate) fn call_to_predecl_type_spec(call: Call) -> Result<PreDeclTypeSpec, ParseError> {
        match *call.obj {
            Expr::Accessor(acc) => {
                let acc = Self::acc_to_const_acc(acc)?;
                let acc = if let Some(attr) = call.attr_name {
                    ConstAccessor::attr(ConstExpr::Accessor(acc), attr)
                } else {
                    acc
                };
                let args = Self::args_to_const_args(call.args)?;
                Ok(PreDeclTypeSpec::poly(acc, args))
            }
            other => {
                let err = ParseError::simple_syntax_error(line!() as usize, other.loc());
                Err(err)
            }
        }
    }

    /// Convert a parameter pattern (+ optional type spec) to a `ParamTySpec`,
    /// or `None` for an unsupported pattern. Shared by the non-default / var-args /
    /// kw-var-args arms of `lambda_to_subr_type_spec`, which each turn `None` into
    /// their own diagnostic (a `feature_error` vs. a `todo!`).
    fn param_pat_to_ty_spec(
        pat: ParamPattern,
        t_spec: Option<TypeSpecWithOp>,
    ) -> Option<ParamTySpec> {
        match (pat, t_spec) {
            (ParamPattern::VarName(name), Some(t_spec_with_op)) => Some(ParamTySpec::new(
                Some(name.into_token()),
                t_spec_with_op.t_spec,
            )),
            (ParamPattern::VarName(name), None) => Some(ParamTySpec::anonymous(TypeSpec::mono(
                Identifier::private_from_varname(name),
            ))),
            (ParamPattern::Discard(_), Some(t_spec_with_op)) => {
                Some(ParamTySpec::anonymous(t_spec_with_op.t_spec))
            }
            _ => None,
        }
    }

    fn lambda_to_subr_type_spec(mut lambda: Lambda) -> Result<SubrTypeSpec, ParseError> {
        let bounds = lambda.sig.bounds;
        let lparen = lambda.sig.params.parens.map(|(l, _)| l);
        let mut non_defaults = vec![];
        for param in lambda.sig.params.non_defaults.into_iter() {
            let loc = param.loc();
            let param = Self::param_pat_to_ty_spec(param.pat, param.t_spec)
                .ok_or_else(|| ParseError::feature_error(line!() as usize, loc, "param pattern"))?;
            non_defaults.push(param);
        }
        let var_params = lambda.sig.params.var_params.map(|var_args| {
            Self::param_pat_to_ty_spec(var_args.pat, var_args.t_spec)
                .unwrap_or_else(|| todo!("unsupported var-args parameter pattern"))
        });
        let mut defaults = vec![];
        for param in lambda.sig.params.defaults.into_iter() {
            let param = match (param.sig.pat, param.sig.t_spec) {
                (ParamPattern::VarName(name), Some(t_spec_with_op)) => {
                    let param_spec =
                        ParamTySpec::new(Some(name.into_token()), t_spec_with_op.t_spec);
                    let default_spec = Self::expr_to_type_spec(param.default_val)?;
                    DefaultParamTySpec::new(param_spec, default_spec)
                }
                (ParamPattern::VarName(name), None) => {
                    let default_spec = Self::expr_to_type_spec(param.default_val)?;
                    let param_spec =
                        ParamTySpec::new(Some(name.into_token()), default_spec.clone());
                    DefaultParamTySpec::new(param_spec, default_spec)
                }
                (param, _t_spec) => {
                    let err =
                        ParseError::feature_error(line!() as usize, param.loc(), "param pattern");
                    return Err(err);
                }
            };
            defaults.push(param);
        }
        let kw_var_params = lambda.sig.params.kw_var_params.map(|kw_var_args| {
            Self::param_pat_to_ty_spec(kw_var_args.pat, kw_var_args.t_spec)
                .unwrap_or_else(|| todo!("unsupported kw-var-args parameter pattern"))
        });
        let return_t = Self::expr_to_type_spec(lambda.body.remove(0))?;
        Ok(SubrTypeSpec::new(
            bounds,
            lparen,
            non_defaults,
            var_params,
            defaults,
            kw_var_params,
            lambda.op,
            return_t,
        ))
    }

    fn list_to_list_type_spec(list: List) -> Result<ListTypeSpec, ParseError> {
        match list {
            // a list type is `[T; N]`; what was written tells what was meant:
            // `[1, 2]` is an enum type (`{1, 2}`), `[Int, 2]` a length (`[Int; 2]`),
            // `[Int]` a list of unknown length (`[Int; _]`), `[Int, Str]` a tuple
            List::Normal(lis) => {
                let loc = lis.loc();
                let elems = lis.elems.pos_args();
                let is_lit = |arg: &PosArg| matches!(arg.expr, Expr::Literal(_));
                let is_nat = |arg: &PosArg| matches!(&arg.expr, Expr::Literal(lit) if lit.is(TokenKind::NatLit));
                let join = |elems: &[PosArg]| {
                    elems
                        .iter()
                        .map(|arg| arg.expr.to_source())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let suggestion = match elems {
                    [] => None,
                    elems if elems.iter().all(is_lit) => Some(format!("{{{}}}", join(elems))),
                    [ty, len] if !is_lit(ty) && is_nat(len) => Some(format!(
                        "[{}; {}]",
                        ty.expr.to_source(),
                        len.expr.to_source()
                    )),
                    [ty] if !is_lit(ty) => Some(format!("[{}; _]", ty.expr.to_source())),
                    elems if !elems.iter().any(is_lit) => Some(format!("({})", join(elems))),
                    _ => None,
                };
                let mut err = ParseError::expect_type_specified(line!() as usize, loc);
                if let Some(suggestion) = suggestion {
                    err.set_hint(did_you_mean(suggestion));
                }
                Err(err)
            }
            List::WithLength(lis) => {
                let t_spec = Self::expr_to_type_spec(lis.elem.expr)?;
                let len = Self::validate_const_expr(*lis.len)?;
                Ok(ListTypeSpec::new(
                    t_spec,
                    len,
                    Some((lis.l_sqbr, lis.r_sqbr)),
                ))
            }
            List::Comprehension(lis) => {
                // TODO: add hint
                let err = ParseError::simple_syntax_error(line!() as usize, lis.loc());
                Err(err)
            }
        }
    }

    fn set_to_set_type_spec(set: Set) -> Result<TypeSpec, ParseError> {
        match set {
            Set::Normal(set) => {
                let mut elem_ts = vec![];
                let (elems, .., paren) = set.elems.deconstruct();
                for elem in elems.into_iter() {
                    let const_expr = Self::validate_const_expr(elem.expr)?;
                    elem_ts.push(ConstPosArg::new(const_expr));
                }
                Ok(TypeSpec::Enum(ConstArgs::pos_only(elem_ts, paren)))
            }
            Set::WithLength(set) => {
                let t_spec = Self::expr_to_type_spec(set.elem.expr)?;
                let len = Self::validate_const_expr(*set.len)?;
                Ok(TypeSpec::SetWithLen(SetWithLenTypeSpec::new(t_spec, len)))
            }
            Set::Comprehension(set) => {
                let loc = set.loc();
                if let (None, Some(guard), 1) = (set.layout, set.guard, set.generators.len()) {
                    let (ident, expr) = set.generators.into_iter().next().unwrap();
                    let typ = Self::expr_to_type_spec(expr)?;
                    let pred = Self::validate_const_expr(*guard)?;
                    let refine = RefinementTypeSpec::new(ident.name.into_token(), typ, pred);
                    Ok(TypeSpec::Refinement(refine))
                } else {
                    Err(ParseError::simple_syntax_error(line!() as usize, loc))
                }
            }
            Set::Refinement(set) => {
                let typ = Self::expr_to_type_spec(*set.typ)?;
                let pred = Self::validate_const_expr(*set.pred)?;
                let refine = RefinementTypeSpec::new(set.var.name.into_token(), typ, pred);
                Ok(TypeSpec::Refinement(refine))
            }
        }
    }

    fn dict_to_dict_type_spec(dict: Dict) -> Result<DictTypeSpec, ParseError> {
        let (l, r) = dict.braces();
        let braces = Location::concat(l, r);
        let kvs = match dict {
            Dict::Normal(dic) => {
                // a type is a constant, so `{x: Int}` with a lowercase key is a
                // record type written with `:` instead of `=`
                let is_var = |expr: &Expr| matches!(expr, Expr::Accessor(Accessor::Ident(ident)) if !ident.is_const());
                if dic.kvs.iter().any(|kv| is_var(&kv.key)) {
                    let attrs = dic
                        .kvs
                        .iter()
                        .map(|kv| format!("{} = {}", kv.key.to_source(), kv.value.to_source()))
                        .collect::<Vec<_>>()
                        .join("; ");
                    let mut err = ParseError::expect_type_specified(line!() as usize, braces);
                    err.set_hint(did_you_mean(format!("{{{attrs}}}")));
                    return Err(err);
                }
                let mut kvs = vec![];
                for kv in dic.kvs.into_iter() {
                    let key = Self::expr_to_type_spec(kv.key)?;
                    let value = Self::expr_to_type_spec(kv.value)?;
                    kvs.push((key, value));
                }
                Ok(kvs)
            }
            other => {
                let err = ParseError::simple_syntax_error(line!() as usize, other.loc());
                Err(err)
            }
        }?;
        Ok(DictTypeSpec::new(Some(braces), kvs))
    }

    fn record_to_record_type_spec(record: Record) -> Result<RecordTypeSpec, ParseError> {
        let (l, r) = record.braces();
        let braces = Location::concat(l, r);
        let attrs = match record {
            Record::Normal(rec) => rec
                .attrs
                .into_iter()
                .map(|mut def| {
                    let Some(ident) = def.sig.ident() else {
                        let err = ParseError::feature_error(
                            line!() as usize,
                            def.sig.loc(),
                            "def pattern",
                        );
                        return Err(err);
                    };
                    // TODO: check block.len() == 1
                    let value = Self::expr_to_type_spec(def.body.block.pop().unwrap())?;
                    Ok((ident.clone(), value))
                })
                .collect::<Result<Vec<_>, ParseError>>(),
            Record::Mixed(rec) => rec
                .attrs
                .into_iter()
                .map(|attr_or_ident| match attr_or_ident {
                    RecordAttrOrIdent::Attr(mut def) => {
                        let Some(ident) = def.sig.ident() else {
                            let err = ParseError::feature_error(
                                line!() as usize,
                                def.sig.loc(),
                                "def pattern",
                            );
                            return Err(err);
                        };
                        // TODO: check block.len() == 1
                        let value = Self::expr_to_type_spec(def.body.block.pop().unwrap())?;
                        Ok((ident.clone(), value))
                    }
                    RecordAttrOrIdent::Ident(_ident) => {
                        todo!("TypeSpec for shortened record is not implemented.")
                    }
                })
                .collect::<Result<Vec<_>, ParseError>>(),
        }?;
        Ok(RecordTypeSpec::new(Some(braces), attrs))
    }

    fn tuple_to_tuple_type_spec(tuple: Tuple) -> Result<TupleTypeSpec, ParseError> {
        match tuple {
            Tuple::Normal(tup) => {
                let mut tup_spec = vec![];
                let (elems, .., parens) = tup.elems.deconstruct();
                for elem in elems.into_iter() {
                    let value = Self::expr_to_type_spec(elem.expr)?;
                    tup_spec.push(value);
                }
                Ok(TupleTypeSpec::new(parens, tup_spec))
            }
            Tuple::Comprehension(comp) => {
                // TODO: add hint
                let err = ParseError::simple_syntax_error(line!() as usize, comp.loc());
                Err(err)
            }
        }
    }

    /// The call a postfix `!` stands for: the `!` is moved onto the name of the
    /// type, so `[T; N]!` is `List!(T, N)`, `{T; N}!` is `Set!(T, N)` and
    /// `{K: V}!` is `Dict!({K: V})`, which is what the checker knows.
    ///
    /// One expression, so the two readers agree: `mutable_type_spec` reads it as
    /// a type, and the lowerer lowers it where a type is expected. Building a
    /// type object there instead would give the backends a value they cannot emit.
    ///
    /// A record or a refinement type has no mutable version of its own: its
    /// element type does (`{x = Int!}`), and that is suggested. A mutable enum
    /// type (`{0, 1}!`) has no representation yet.
    pub fn mutable_type_call(op: Token, operand: Expr) -> Result<Call, ParseError> {
        let loc = Location::concat(&operand, &op);
        let call = move |name: &'static str, args: Vec<Expr>| {
            // The name spans the whole expression, not the trailing `!`: a call
            // is located by concatenating its object and its arguments, and the
            // arguments come from the operand, which is *before* the `!`.
            let ident = Identifier::private_with_loc(Str::ever(name), loc);
            let obj = Expr::Accessor(Accessor::Ident(ident));
            let args = Args::pos_only(args.into_iter().map(PosArg::new).collect(), None);
            Call::new(obj, None, args)
        };
        match operand {
            Expr::List(List::WithLength(lis)) => Ok(call("List!", vec![lis.elem.expr, *lis.len])),
            Expr::Set(Set::WithLength(set)) => Ok(call("Set!", vec![set.elem.expr, *set.len])),
            Expr::Dict(dict @ Dict::Normal(_)) => Ok(call("Dict!", vec![Expr::Dict(dict)])),
            Expr::Set(Set::Normal(_)) => Err(ParseError::feature_error(
                line!() as usize,
                loc,
                "mutable enum types",
            )),
            Expr::Record(rec) => {
                let mut err = ParseError::expect_type_specified(line!() as usize, loc);
                if let Ok(rec) = Self::record_to_record_type_spec(rec)
                    && let Some((name, ty)) = rec.attrs.first()
                {
                    let rest = if rec.attrs.len() > 1 { "; ..." } else { "" };
                    let suggestion =
                        format!("{{{} = {}!{rest}}}", name.to_source(), ty.to_source());
                    err.set_hint(did_you_mean(suggestion));
                }
                Err(err)
            }
            Expr::Set(Set::Refinement(set)) => {
                let mut err = ParseError::expect_type_specified(line!() as usize, loc);
                err.set_hint(did_you_mean(format!(
                    "{{{}: {}! | {}}}",
                    set.var.to_source(),
                    set.typ.to_source(),
                    set.pred.to_source()
                )));
                Err(err)
            }
            _ => Err(ParseError::expect_type_specified(line!() as usize, loc)),
        }
    }

    /// `mutable_type_call`, read as a type.
    fn mutable_type_spec(op: Token, operand: Expr) -> Result<TypeSpec, ParseError> {
        let call = Self::mutable_type_call(op, operand)?;
        Ok(TypeSpec::PreDeclTy(Self::call_to_predecl_type_spec(call)?))
    }

    pub fn expr_to_type_spec(rhs: Expr) -> Result<TypeSpec, ParseError> {
        match rhs {
            Expr::Accessor(acc) => Self::accessor_to_type_spec(acc),
            Expr::Call(call) => {
                let predecl = Self::call_to_predecl_type_spec(call)?;
                Ok(TypeSpec::PreDeclTy(predecl))
            }
            Expr::Lambda(lambda) => {
                let lambda = Self::lambda_to_subr_type_spec(lambda)?;
                Ok(TypeSpec::Subr(lambda))
            }
            Expr::List(list) => {
                let list = Self::list_to_list_type_spec(list)?;
                Ok(TypeSpec::List(list))
            }
            Expr::Set(set) => {
                let set = Self::set_to_set_type_spec(set)?;
                Ok(set)
            }
            Expr::Dict(dict) => {
                let dict = Self::dict_to_dict_type_spec(dict)?;
                Ok(TypeSpec::Dict(dict))
            }
            Expr::Record(rec) => {
                let rec = Self::record_to_record_type_spec(rec)?;
                Ok(TypeSpec::Record(rec))
            }
            Expr::Tuple(tup) => {
                let tup = Self::tuple_to_tuple_type_spec(tup)?;
                Ok(TypeSpec::Tuple(tup))
            }
            Expr::BinOp(bin) => {
                if bin.op.kind.is_range_op() {
                    let op = bin.op;
                    let mut args = bin.args.into_iter();
                    let lhs = Self::validate_const_expr(*args.next().unwrap())?;
                    let rhs = Self::validate_const_expr(*args.next().unwrap())?;
                    Ok(TypeSpec::interval(op, lhs, rhs))
                } else if matches!(bin.op.kind, TokenKind::AndOp | TokenKind::OrOp) {
                    let is_and = bin.op.kind == TokenKind::AndOp;
                    let loc = bin.loc();
                    let mut args = bin.args.into_iter();
                    let (lhs, rhs) = (*args.next().unwrap(), *args.next().unwrap());
                    // `1 or 2`: the type whose values are 1 and 2 is `{1, 2}`
                    if let (Expr::Literal(l), Expr::Literal(r)) = (&lhs, &rhs) {
                        let mut err = ParseError::expect_type_specified(line!() as usize, loc);
                        err.set_hint(did_you_mean(format!(
                            "{{{}, {}}}",
                            l.to_source(),
                            r.to_source()
                        )));
                        return Err(err);
                    }
                    let lhs = Self::expr_to_type_spec(lhs)?;
                    let rhs = Self::expr_to_type_spec(rhs)?;
                    if is_and {
                        Ok(TypeSpec::and(lhs, rhs))
                    } else {
                        Ok(TypeSpec::or(lhs, rhs))
                    }
                } else {
                    let err = ParseError::expect_type_specified(line!() as usize, bin.loc());
                    Err(err)
                }
            }
            // `[Int; N]!`: the mutable version of a composite type
            Expr::UnaryOp(unary) if unary.op.is(TokenKind::PostfixMutate) => {
                let (op, operand) = unary.deconstruct();
                Self::mutable_type_spec(op, operand)
            }
            Expr::Literal(lit) => {
                let mut err = ParseError::expect_type_specified(line!() as usize, lit.loc());
                if lit.is(TokenKind::NoneLit) {
                    err.set_hint(did_you_mean("NoneType"));
                } else {
                    // `x: 1`: the type whose only value is 1 is `{1}`
                    err.set_hint(did_you_mean(format!("{{{}}}", lit.to_source())));
                }
                Err(err)
            }
            other => {
                let err = ParseError::expect_type_specified(line!() as usize, other.loc());
                Err(err)
            }
        }
    }
}
