//! Source-form rendering of AST nodes, for messages that quote code.
//!
//! `Display` on the AST is the dump (`::Int`, `` `+`(::x, 1) ``); a hint that
//! suggests `[Int; 2]` or `{I: Int! | I > 0}` has to show the code as the user
//! would write it. Only what a hint may quote is rendered in full; the rest
//! falls back to the dump.

use crate::ast::*;
use crate::token::TokenCategory;

pub trait SourceDisplay {
    fn to_source(&self) -> String;
}

fn join<'a, T: SourceDisplay + 'a>(items: impl IntoIterator<Item = &'a T>, sep: &str) -> String {
    items
        .into_iter()
        .map(|item| item.to_source())
        .collect::<Vec<_>>()
        .join(sep)
}

impl SourceDisplay for Identifier {
    fn to_source(&self) -> String {
        match self.vis {
            VisModifierSpec::Public(_) => format!(".{}", self.inspect()),
            VisModifierSpec::ExplicitPrivate(_) => format!("::{}", self.inspect()),
            _ => self.inspect().to_string(),
        }
    }
}

impl SourceDisplay for Literal {
    fn to_source(&self) -> String {
        self.token.content.to_string()
    }
}

impl SourceDisplay for Args {
    fn to_source(&self) -> String {
        let mut parts = self
            .pos_args
            .iter()
            .map(|arg| arg.expr.to_source())
            .collect::<Vec<_>>();
        if let Some(var) = &self.var_args {
            parts.push(format!("*{}", var.expr.to_source()));
        }
        parts.extend(
            self.kw_args
                .iter()
                .map(|kw| format!("{} := {}", kw.keyword.content, kw.expr.to_source())),
        );
        if let Some(kw_var) = &self.kw_var_args {
            parts.push(format!("**{}", kw_var.expr.to_source()));
        }
        parts.join(", ")
    }
}

/// An operand: a binary operation is parenthesized so that the precedence
/// the tree records stays visible.
fn operand(expr: &Expr) -> String {
    if matches!(expr, Expr::BinOp(_)) {
        format!("({})", expr.to_source())
    } else {
        expr.to_source()
    }
}

impl SourceDisplay for Expr {
    fn to_source(&self) -> String {
        match self {
            Expr::Literal(lit) => lit.to_source(),
            Expr::Accessor(acc) => acc.to_source(),
            Expr::BinOp(bin) => format!(
                "{} {} {}",
                operand(&bin.args[0]),
                bin.op.content,
                operand(&bin.args[1])
            ),
            Expr::UnaryOp(unary) if unary.op.category_is(TokenCategory::PostfixOp) => {
                format!("{}{}", operand(&unary.args[0]), unary.op.content)
            }
            Expr::UnaryOp(unary) => format!("{}{}", unary.op.content, operand(&unary.args[0])),
            Expr::Call(call) => {
                let attr = call
                    .attr_name
                    .as_ref()
                    .map(|attr| attr.to_source())
                    .unwrap_or_default();
                format!("{}{attr}({})", operand(&call.obj), call.args.to_source())
            }
            Expr::List(List::Normal(lis)) => format!("[{}]", lis.elems.to_source()),
            // `[T; N]` and `{T; N}` are the shapes a postfix `!` is written on,
            // so the hint about one has to render them as their source.
            Expr::List(List::WithLength(lis)) => {
                format!("[{}; {}]", lis.elem.expr.to_source(), lis.len.to_source())
            }
            Expr::Set(Set::WithLength(set)) => {
                format!("{{{}; {}}}", set.elem.expr.to_source(), set.len.to_source())
            }
            Expr::Tuple(Tuple::Normal(tup)) => format!("({})", tup.elems.to_source()),
            Expr::Set(Set::Normal(set)) => format!("{{{}}}", set.elems.to_source()),
            Expr::Dict(Dict::Normal(dict)) => {
                let kvs = dict
                    .kvs
                    .iter()
                    .map(|kv| format!("{}: {}", kv.key.to_source(), kv.value.to_source()))
                    .collect::<Vec<_>>();
                format!("{{{}}}", kvs.join(", "))
            }
            Expr::TypeAscription(tasc) => format!(
                "{}{} {}",
                tasc.expr.to_source(),
                tasc.t_spec.op.content,
                tasc.t_spec.t_spec.to_source()
            ),
            other => other.to_string(),
        }
    }
}

impl SourceDisplay for Accessor {
    fn to_source(&self) -> String {
        match self {
            Accessor::Ident(ident) => ident.to_source(),
            Accessor::Attr(attr) => format!("{}{}", operand(&attr.obj), attr.ident.to_source()),
            Accessor::TupleAttr(attr) => {
                format!("{}.{}", operand(&attr.obj), attr.index.to_source())
            }
            Accessor::Subscr(subscr) => {
                format!("{}[{}]", operand(&subscr.obj), subscr.index.to_source())
            }
            other => other.to_string(),
        }
    }
}

impl SourceDisplay for ConstArgs {
    fn to_source(&self) -> String {
        let mut parts = self
            .pos_args
            .iter()
            .map(|arg| arg.expr.to_source())
            .collect::<Vec<_>>();
        if let Some(var) = &self.var_args {
            parts.push(format!("*{}", var.expr.to_source()));
        }
        parts.extend(
            self.kw_args
                .iter()
                .map(|kw| format!("{} := {}", kw.keyword.content, kw.expr.to_source())),
        );
        if let Some(kw_var) = &self.kw_var {
            parts.push(format!("**{}", kw_var.expr.to_source()));
        }
        parts.join(", ")
    }
}

fn const_operand(expr: &ConstExpr) -> String {
    if matches!(expr, ConstExpr::BinOp(_)) {
        format!("({})", expr.to_source())
    } else {
        expr.to_source()
    }
}

impl SourceDisplay for ConstExpr {
    fn to_source(&self) -> String {
        match self {
            ConstExpr::Lit(lit) => lit.to_source(),
            ConstExpr::Accessor(acc) => acc.to_source(),
            ConstExpr::BinOp(bin) => format!(
                "{} {} {}",
                const_operand(&bin.lhs),
                bin.op.content,
                const_operand(&bin.rhs)
            ),
            ConstExpr::UnaryOp(unary) => {
                format!("{}{}", unary.op.content, const_operand(&unary.expr))
            }
            ConstExpr::App(app) => {
                let attr = app
                    .attr_name
                    .as_ref()
                    .map(|attr| attr.to_source())
                    .unwrap_or_default();
                format!(
                    "{}{attr}({})",
                    const_operand(&app.obj),
                    app.args.to_source()
                )
            }
            ConstExpr::List(ConstList::Normal(lis)) => format!("[{}]", lis.elems.to_source()),
            ConstExpr::List(ConstList::WithLength(lis)) => {
                format!("[{}; {}]", lis.elem.to_source(), lis.length.to_source())
            }
            ConstExpr::Set(ConstSet::Normal(set)) => format!("{{{}}}", set.elems.to_source()),
            ConstExpr::Tuple(tup) => format!("({})", tup.elems.to_source()),
            ConstExpr::Dict(dict) => {
                let kvs = dict
                    .kvs
                    .iter()
                    .map(|kv| format!("{}: {}", kv.key.to_source(), kv.value.to_source()))
                    .collect::<Vec<_>>();
                format!("{{{}}}", kvs.join(", "))
            }
            other => other.to_string(),
        }
    }
}

impl SourceDisplay for ConstAccessor {
    fn to_source(&self) -> String {
        match self {
            ConstAccessor::Local(ident) => ident.to_source(),
            ConstAccessor::Attr(attr) => {
                format!("{}{}", const_operand(&attr.obj), attr.name.to_source())
            }
            other => other.to_string(),
        }
    }
}

impl SourceDisplay for TypeSpec {
    fn to_source(&self) -> String {
        match self {
            TypeSpec::Infer(token) => token.content.to_string(),
            TypeSpec::PreDeclTy(predecl) => predecl.to_source(),
            TypeSpec::List(lis) => format!("[{}; {}]", lis.ty.to_source(), lis.len.to_source()),
            TypeSpec::SetWithLen(set) => {
                format!("{{{}; {}}}", set.ty.to_source(), set.len.to_source())
            }
            TypeSpec::Tuple(tup) => format!("({})", join(tup.tys.iter(), ", ")),
            TypeSpec::Dict(dict) => {
                let kvs = dict
                    .kvs
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.to_source(), v.to_source()))
                    .collect::<Vec<_>>();
                format!("{{{}}}", kvs.join(", "))
            }
            TypeSpec::Record(rec) => {
                let attrs = rec
                    .attrs
                    .iter()
                    .map(|(k, v)| format!("{} = {}", k.to_source(), v.to_source()))
                    .collect::<Vec<_>>();
                format!("{{{}}}", attrs.join("; "))
            }
            TypeSpec::And(lhs, rhs) => format!("{} and {}", lhs.to_source(), rhs.to_source()),
            TypeSpec::Or(lhs, rhs) => format!("{} or {}", lhs.to_source(), rhs.to_source()),
            TypeSpec::Not(ty) => format!("not {}", ty.to_source()),
            TypeSpec::Enum(args) => format!("{{{}}}", args.to_source()),
            TypeSpec::Interval { op, lhs, rhs } => {
                format!("{}{}{}", lhs.to_source(), op.content, rhs.to_source())
            }
            TypeSpec::Refinement(refine) => format!(
                "{{{}: {} | {}}}",
                refine.var.content,
                refine.typ.to_source(),
                refine.pred.to_source()
            ),
            other => other.to_string(),
        }
    }
}

impl SourceDisplay for PreDeclTypeSpec {
    fn to_source(&self) -> String {
        match self {
            PreDeclTypeSpec::Mono(ident) => ident.to_source(),
            PreDeclTypeSpec::Poly(poly) => {
                format!("{}({})", poly.acc.to_source(), poly.args.to_source())
            }
            PreDeclTypeSpec::Attr { namespace, t } => {
                format!("{}{}", operand(namespace), t.to_source())
            }
            other => other.to_string(),
        }
    }
}
