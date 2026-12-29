//! `@since("3.13")` / `@until("3.12")`: the versions of Python a declaration of a
//! `.d.er` file is about. See `docs/version-availability-design.md`.
use std::cmp::Ordering;

use erg_common::dict::Dict;
use erg_common::error::Location;
use erg_common::python_util::VersionRange;
use erg_common::traits::{Locational, Stream};
use erg_common::{Str, switch_lang};

use erg_parser::ast::{self, AscriptionKind, VarName};
use erg_parser::build_ast::ASTBuildable;
use erg_parser::token::TokenKind;

use crate::context::Context;
use crate::error::{FailableOption, LowerError, LowerErrors, LowerWarning};
use crate::hir;
use crate::lower::GenericASTLowerer;
use crate::ty::Type;
use crate::ty::value::ValueObj;
use crate::varinfo::{AbsLocation, VarInfo};

/// What a chunk declares: a variable of the module, or an attribute of `receiver`.
pub(crate) struct Declared {
    receiver: Option<ast::Expr>,
    name: VarName,
}

impl Declared {
    /// `None` for what introduces no name, such as `C <: D`.
    pub(crate) fn of(chunk: &ast::Expr) -> Option<Self> {
        let (receiver, ident) = match chunk {
            ast::Expr::Def(def) => (None, def.sig.ident()?),
            ast::Expr::TypeAscription(tasc)
                if matches!(tasc.kind(), AscriptionKind::TypeOf | AscriptionKind::AsCast) =>
            {
                match tasc.expr.as_ref() {
                    ast::Expr::Accessor(ast::Accessor::Ident(ident)) => (None, ident),
                    ast::Expr::Accessor(ast::Accessor::Attr(attr)) => {
                        (Some(attr.obj.as_ref().clone()), &attr.ident)
                    }
                    // `.C(T): ClassType`
                    ast::Expr::Call(call) => match call.obj.as_ref() {
                        ast::Expr::Accessor(ast::Accessor::Ident(ident)) => (None, ident),
                        _ => return None,
                    },
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(Self {
            receiver,
            name: ident.name.clone(),
        })
    }

    fn key(&self) -> (Option<Str>, Str) {
        let receiver = self.receiver.as_ref().map(|obj| Str::from(obj.to_string()));
        (receiver, self.name.inspect().clone())
    }
}

impl<A: ASTBuildable> GenericASTLowerer<A> {
    /// Takes the annotations off the declarations. Of several declarations of one name,
    /// only the one for the target version is kept (the last if there is none, so that
    /// a use can still be reported).
    ///
    /// The errors are returned: those of the pre-declaration are thrown away.
    #[allow(clippy::type_complexity)]
    pub(crate) fn select_by_version(
        &self,
        module: ast::Module,
    ) -> (Vec<(ast::Expr, Option<VersionRange>)>, LowerErrors) {
        let mut errs = LowerErrors::empty();
        let mut chunks = Vec::with_capacity(module.len());
        for mut chunk in module.into_iter() {
            let decos = take_decorators(&mut chunk);
            let range = if decos.is_empty() {
                None
            } else if Declared::of(&chunk).is_none() {
                errs.push(self.annotation_error(chunk.loc(), not_a_declaration()));
                None
            } else {
                self.read_range(&decos).map_err(|err| errs.push(err)).ok()
            };
            chunks.push((chunk, range));
        }
        // the target version is asked for only if something depends on it
        if chunks.iter().all(|(_, range)| range.is_none()) {
            return (chunks, errs);
        }
        let mut groups: Dict<_, Vec<usize>> = Dict::new();
        for (i, (chunk, _)) in chunks.iter().enumerate() {
            if let Some(declared) = Declared::of(chunk) {
                groups.entry(declared.key()).or_default().push(i);
            }
        }
        let target = self.cfg.python_version();
        let mut dropped = vec![false; chunks.len()];
        for ((_, name), group) in groups {
            if group.len() < 2 || group.iter().all(|&i| chunks[i].1.is_none()) {
                continue;
            }
            let range = |i: usize| chunks[i].1.unwrap_or_default();
            for (nth, &i) in group.iter().enumerate() {
                if group[..nth].iter().any(|&j| range(i).overlaps(&range(j))) {
                    errs.push(LowerError::reassign_error(
                        self.cfg.input.clone(),
                        line!() as usize,
                        chunks[i].0.loc(),
                        self.module.context.caused_by(),
                        &name,
                    ));
                }
            }
            let selected = target
                .and_then(|target| group.iter().find(|&&i| range(i).contains(&target)))
                .or(group.last());
            for i in group.iter() {
                dropped[*i] = Some(i) != selected;
            }
        }
        let chunks = chunks
            .into_iter()
            .zip(dropped)
            .filter_map(|(chunk, dropped)| (!dropped).then_some(chunk))
            .collect();
        (chunks, errs)
    }

    fn read_range(&self, decos: &[ast::Expr]) -> Result<VersionRange, LowerError> {
        let mut range = VersionRange::default();
        for deco in decos {
            let err = || self.annotation_error(deco.loc(), invalid_annotation());
            let (name, version) = since_or_until(deco).ok_or_else(err)?;
            let bound = match name {
                "since" => &mut range.since,
                _ => &mut range.until,
            };
            if bound.replace(version).is_some() {
                return Err(err());
            }
        }
        if range.is_empty() {
            return Err(self.annotation_error(decos[0].loc(), empty_range()));
        }
        Ok(range)
    }

    fn annotation_error(&self, loc: Location, msg: String) -> LowerError {
        LowerError::syntax_error(
            self.cfg.input.clone(),
            line!() as usize,
            loc,
            self.module.context.caused_by(),
            msg,
            None,
        )
    }

    /// Notes `range` on what has just been declared.
    pub(crate) fn set_availability(&mut self, declared: Declared, range: VersionRange) {
        let context = &mut self.module.context;
        let def_loc = context.absolutize(declared.name.loc());
        let ctx: &mut Context = if let Some(receiver) = &declared.receiver {
            let namespace = context.name.clone();
            match context.get_mut_singular_ctx_and_t(receiver, &namespace) {
                Ok(ctx) => ctx,
                Err(_) => return,
            }
        } else {
            context
        };
        if let Some(vi) = ctx.get_mut_current_scope_var(&declared.name) {
            vi.availability = Some(range);
        }
        // a copy, for receivers whose class is not known
        if let Some(pairs) = self
            .module
            .context
            .method_to_classes
            .get_mut(declared.name.inspect())
        {
            for pair in pairs.iter_mut() {
                if pair.method_info.def_loc == def_loc {
                    pair.method_info.availability = Some(range);
                }
            }
        }
    }

    /// Warns if `ident`, resolved to `vi`, does not exist in the target version.
    pub(crate) fn check_availability(&mut self, ident: &ast::Identifier, vi: &VarInfo) {
        let Some(range) = vi.availability else {
            return;
        };
        if self.unreachable_depth > 0 {
            return;
        }
        // a declaration may well mention another of the same versions
        if self.cfg.input.path().to_string_lossy().ends_with(".d.er") {
            return;
        }
        let Some(target) = self.cfg.python_version() else {
            return;
        };
        if range.contains(&target) {
            return;
        }
        let warn = LowerWarning::unavailable_warning(
            self.cfg.input.clone(),
            line!() as usize,
            ident.loc(),
            self.module.context.caused_by(),
            ident.inspect(),
            range,
            target,
        );
        self.warns.push(warn);
    }

    /// Lowers what is run only under a condition. `is_run` is false if the condition
    /// cannot hold in the target version: what is missing there is not used then.
    pub(crate) fn lower_branch(
        &mut self,
        expr: ast::Expr,
        expect: Option<&Type>,
        is_run: bool,
    ) -> FailableOption<hir::Expr> {
        self.unreachable_depth += usize::from(!is_run);
        let res = self.lower_expr(expr, expect);
        self.unreachable_depth -= usize::from(!is_run);
        res
    }

    /// Whether `cond` holds in the target version. `None` if the version does not decide it.
    pub(crate) fn version_condition(&self, cond: &hir::Expr) -> Option<bool> {
        match cond {
            hir::Expr::BinOp(bin) => {
                let decided = match bin.op.kind {
                    TokenKind::AndOp => false,
                    TokenKind::OrOp => true,
                    _ => return self.version_comparison(bin),
                };
                let lhs = self.version_condition(&bin.lhs);
                let rhs = self.version_condition(&bin.rhs);
                if lhs == Some(decided) || rhs == Some(decided) {
                    Some(decided)
                } else {
                    lhs.and(rhs)
                }
            }
            hir::Expr::Call(call)
                if call.attr_name.is_none()
                    && call.args.len() == 1
                    && call.obj.var_info().is_some_and(|vi| vi.kind.is_builtin())
                    && call
                        .obj
                        .last_name()
                        .is_some_and(|name| &name.inspect()[..] == "not") =>
            {
                Some(!self.version_condition(&call.args.pos_args.first()?.expr)?)
            }
            _ => None,
        }
    }

    fn version_comparison(&self, bin: &hir::BinOp) -> Option<bool> {
        let ord = match VersionPart::of(&bin.lhs) {
            Some(part) => self.compare_version(part, &bin.rhs)?,
            None => self
                .compare_version(VersionPart::of(&bin.rhs)?, &bin.lhs)?
                .reverse(),
        };
        match bin.op.kind {
            TokenKind::DblEq => Some(ord.is_eq()),
            TokenKind::NotEq => Some(ord.is_ne()),
            TokenKind::Less => Some(ord.is_lt()),
            TokenKind::LessEq => Some(ord.is_le()),
            TokenKind::Gre => Some(ord.is_gt()),
            TokenKind::GreEq => Some(ord.is_ge()),
            _ => None,
        }
    }

    /// Compares (a part of) the target version with a constant.
    /// `None` if it depends on more than the minor version (`(3, 13, 1)`).
    fn compare_version(&self, part: VersionPart, constant: &hir::Expr) -> Option<Ordering> {
        let target = self.cfg.python_version()?;
        let version = [u64::from(target.major), u64::from(target.minor?)];
        match part {
            VersionPart::Whole => {
                let hir::Expr::Tuple(hir::Tuple::Normal(tuple)) = constant else {
                    return None;
                };
                let elems = &tuple.elems.pos_args;
                let numbers = elems
                    .iter()
                    .take(version.len())
                    .map(|elem| literal_number(&elem.expr))
                    .collect::<Option<Vec<_>>>()?;
                match version[..numbers.len()].cmp(&numbers[..]) {
                    // `version_info` has 5 elements: (3, 13, 0, ...) > (3, 13)
                    Ordering::Equal if elems.len() <= version.len() => Some(Ordering::Greater),
                    Ordering::Equal => None,
                    ord => Some(ord),
                }
            }
            VersionPart::Major => Some(version[0].cmp(&literal_number(constant)?)),
            VersionPart::Minor => Some(version[1].cmp(&literal_number(constant)?)),
        }
    }

    /// `@since` and the like are for declarations: `x: Int` of an `.er` file takes no decorator.
    pub(crate) fn deny_decorated_ascription(&mut self, tasc: &ast::TypeAscription) {
        if let Some(deco) = tasc.decorators.iter().next() {
            let err = self.annotation_error(deco.expr().loc(), only_in_d_er());
            self.errs.push(err);
        }
    }
}

/// What a condition can ask about the version. (Not the micro version: programs run on
/// others than the one compiled with.)
enum VersionPart {
    /// `sys.version_info`
    Whole,
    /// `sys.version_info.major`, `sys.version_info[0]`
    Major,
    /// `sys.version_info.minor`, `sys.version_info[1]`
    Minor,
}

impl VersionPart {
    fn of(expr: &hir::Expr) -> Option<Self> {
        match expr {
            expr if is_version_info(expr) => Some(Self::Whole),
            hir::Expr::Accessor(hir::Accessor::Attr(attr)) if is_version_info(&attr.obj) => {
                match &attr.ident.inspect()[..] {
                    "major" => Some(Self::Major),
                    "minor" => Some(Self::Minor),
                    _ => None,
                }
            }
            hir::Expr::Call(call)
                if call
                    .attr_name
                    .as_ref()
                    .is_some_and(|attr| &attr.inspect()[..] == "__getitem__")
                    && is_version_info(&call.obj) =>
            {
                match literal_number(&call.args.pos_args.first()?.expr)? {
                    0 => Some(Self::Major),
                    1 => Some(Self::Minor),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// `sys.version_info`, or a variable that is it (`{version_info;} = pyimport "sys"`)
fn is_version_info(expr: &hir::Expr) -> bool {
    let in_sys = |name: &str, loc: &AbsLocation| {
        name == "version_info"
            && loc
                .module
                .as_ref()
                .is_some_and(|module| module.ends_with("pystd/sys.d.er"))
    };
    let hir::Expr::Accessor(acc) = expr else {
        return false;
    };
    let vi = acc.var_info();
    in_sys(acc.last_name().inspect(), &vi.def_loc)
        || vi
            .alias_of
            .as_ref()
            .is_some_and(|alias| in_sys(&alias.name, &alias.loc))
}

fn literal_number(expr: &hir::Expr) -> Option<u64> {
    let hir::Expr::Literal(lit) = expr else {
        return None;
    };
    match lit.value {
        ValueObj::Nat(n) => Some(n),
        ValueObj::Int(n) => u64::try_from(n).ok(),
        _ => None,
    }
}

/// Decorators of `x: T` are kept in the ascription; those of `x = y` the parser has
/// already turned into calls around `y`.
fn take_decorators(chunk: &mut ast::Expr) -> Vec<ast::Expr> {
    match chunk {
        ast::Expr::TypeAscription(tasc) => tasc
            .decorators
            .take_all()
            .into_iter()
            .map(|deco| deco.into_expr())
            .collect(),
        ast::Expr::Def(def) => {
            let mut decos = vec![];
            while let Some(ast::Expr::Call(call)) = def.body.block.last() {
                if !is_annotation(&call.obj) || call.args.pos_args.len() != 1 {
                    break;
                }
                let Some(ast::Expr::Call(mut call)) = def.body.block.pop() else {
                    unreachable!()
                };
                def.body.block.push(call.args.pos_args.remove(0).expr);
                decos.push(*call.obj);
            }
            decos
        }
        _ => vec![],
    }
}

/// Whether `deco` is `since(...)` or `until(...)`
fn is_annotation(deco: &ast::Expr) -> bool {
    let ast::Expr::Call(call) = deco else {
        return false;
    };
    call.attr_name.is_none()
        && call
            .obj
            .get_name()
            .is_some_and(|name| matches!(&name[..], "since" | "until"))
}

fn since_or_until(deco: &ast::Expr) -> Option<(&str, (u8, u8))> {
    let ast::Expr::Call(call) = deco else {
        return None;
    };
    if !is_annotation(deco) || call.args.len() != 1 {
        return None;
    }
    let ast::Expr::Literal(lit) = &call.args.pos_args.first()?.expr else {
        return None;
    };
    if !lit.is(TokenKind::StrLit) {
        return None;
    }
    let version = VersionRange::parse_bound(lit.token.content.trim_matches('"'))?;
    let name = if &call.obj.get_name()?[..] == "since" {
        "since"
    } else {
        "until"
    };
    Some((name, version))
}

fn invalid_annotation() -> String {
    switch_lang!(
        "japanese" => "宣言に付けられるのは`@since(\"3.x\")`と`@until(\"3.x\")`を1つずつだけです",
        "simplified_chinese" => "声明只能带有`@since(\"3.x\")`和`@until(\"3.x\")`各一个",
        "traditional_chinese" => "聲明只能帶有`@since(\"3.x\")`和`@until(\"3.x\")`各一個",
        "english" => "a declaration takes only `@since(\"3.x\")` and `@until(\"3.x\")`, each once",
    )
    .to_string()
}

fn empty_range() -> String {
    switch_lang!(
        "japanese" => "この範囲に入るPythonのバージョンはありません",
        "simplified_chinese" => "没有Python版本在此范围内",
        "traditional_chinese" => "沒有Python版本在此範圍內",
        "english" => "no version of Python is in this range",
    )
    .to_string()
}

fn not_a_declaration() -> String {
    switch_lang!(
        "japanese" => "`@since`と`@until`は名前の宣言に付けてください",
        "simplified_chinese" => "`@since`和`@until`只能用于名称的声明",
        "traditional_chinese" => "`@since`和`@until`只能用於名稱的聲明",
        "english" => "`@since` and `@until` belong to the declaration of a name",
    )
    .to_string()
}

fn only_in_d_er() -> String {
    switch_lang!(
        "japanese" => "型宣言にデコレータを付けられるのはd.erファイル内だけです",
        "simplified_chinese" => "只有在d.er文件中类型声明才能带有装饰器",
        "traditional_chinese" => "只有在d.er文件中型別聲明才能帶有裝飾器",
        "english" => "only in d.er files a type declaration can have decorators",
    )
    .to_string()
}
