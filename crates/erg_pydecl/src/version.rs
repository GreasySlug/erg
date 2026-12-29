//! `if sys.version_info >= (3, 13):`: in which versions of Python a definition exists.
use std::cmp::Ordering;
use std::collections::HashMap;

use rustpython_parser::ast;

/// A set of versions of Python 3: bit `n` is 3.n.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Versions(u64);

impl Versions {
    pub(crate) const ALL: Self = Self(u64::MAX);
    const NONE: Self = Self(0);
    const LAST: u32 = u64::BITS - 1;

    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub(crate) fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The consecutive parts, oldest first: what one `@since` and one `@until` can express.
    pub(crate) fn runs(self) -> Vec<Self> {
        let mut rest = self.0;
        let mut runs = vec![];
        while rest != 0 {
            let start = rest.trailing_zeros();
            let len = (rest >> start).trailing_ones();
            let run = (u64::MAX >> (u64::BITS - len)) << start;
            runs.push(Self(run));
            rest &= !run;
        }
        runs
    }

    /// The annotations of a declaration for `self` (one run), each line ending in
    /// `"\n" + indent`. Nothing if that is all of `scope`, where the declaration is.
    pub(crate) fn annotation(self, scope: Self, indent: &str) -> String {
        let mut res = String::new();
        if self == scope || self.is_empty() {
            return res;
        }
        let since = self.0.trailing_zeros();
        let until = Self::LAST - self.0.leading_zeros();
        if since > 0 {
            res.push_str(&format!("@since(\"3.{since}\")\n{indent}"));
        }
        if until < Self::LAST {
            res.push_str(&format!("@until(\"3.{until}\")\n{indent}"));
        }
        res
    }
}

/// For which versions each name is declared already. The first definition wins, but
/// only for the versions it is about.
#[derive(Default)]
pub(crate) struct Declared(HashMap<String, Versions>);

impl Declared {
    /// Those of `versions` for which `name` is still to be declared
    pub(crate) fn rest(&self, name: &str, versions: Versions) -> Versions {
        let declared = self.0.get(name).copied().unwrap_or(Versions::NONE);
        versions.without(declared)
    }

    pub(crate) fn insert(&mut self, name: &str, versions: Versions) {
        let declared = self.0.entry(name.to_string()).or_insert(Versions::NONE);
        *declared = declared.or(versions);
    }
}

/// The versions where a condition may hold, and those where it may not. They overlap
/// where the version does not decide it (`sys.platform == "win32"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Condition {
    pub(crate) holds: Versions,
    pub(crate) fails: Versions,
}

impl Condition {
    const UNKNOWN: Self = Self {
        holds: Versions::ALL,
        fails: Versions::ALL,
    };

    pub(crate) fn of(expr: &ast::Expr) -> Self {
        match expr {
            ast::Expr::BoolOp(b) => {
                let conds = b.values.iter().map(Self::of);
                let and = |l: Self, r: Self| Self {
                    holds: l.holds.and(r.holds),
                    fails: l.fails.or(r.fails),
                };
                match b.op {
                    ast::BoolOp::And => conds.reduce(and),
                    ast::BoolOp::Or => conds.map(Self::not).reduce(and).map(Self::not),
                }
                .unwrap_or(Self::UNKNOWN)
            }
            ast::Expr::UnaryOp(u) if matches!(u.op, ast::UnaryOp::Not) => {
                Self::of(&u.operand).not()
            }
            // `a <= b < c` is not worth reading
            ast::Expr::Compare(c) if c.ops.len() == 1 => {
                Self::of_comparison(&c.left, c.ops[0], &c.comparators[0])
            }
            _ => Self::UNKNOWN,
        }
    }

    fn not(self) -> Self {
        Self {
            holds: self.fails,
            fails: self.holds,
        }
    }

    fn of_comparison(left: &ast::Expr, op: ast::CmpOp, right: &ast::Expr) -> Self {
        let (subject, constant, flipped) = if let Some(subject) = Subject::of(left) {
            (subject, right, false)
        } else if let Some(subject) = Subject::of(right) {
            (subject, left, true)
        } else {
            return Self::UNKNOWN;
        };
        let Some(constant) = subject.read_constant(constant) else {
            return Self::UNKNOWN;
        };
        let mut cond = Self {
            holds: Versions::NONE,
            fails: Versions::NONE,
        };
        for minor in 0..=Versions::LAST {
            let bit = Versions(1 << minor);
            let result = subject.compare(minor, &constant).and_then(|ord| {
                let ord = if flipped { ord.reverse() } else { ord };
                match op {
                    ast::CmpOp::Eq => Some(ord.is_eq()),
                    ast::CmpOp::NotEq => Some(ord.is_ne()),
                    ast::CmpOp::Lt => Some(ord.is_lt()),
                    ast::CmpOp::LtE => Some(ord.is_le()),
                    ast::CmpOp::Gt => Some(ord.is_gt()),
                    ast::CmpOp::GtE => Some(ord.is_ge()),
                    _ => None,
                }
            });
            if result != Some(false) {
                cond.holds = cond.holds.or(bit);
            }
            if result != Some(true) {
                cond.fails = cond.fails.or(bit);
            }
        }
        cond
    }
}

/// What is compared: a part of `sys.version_info`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Subject {
    /// `sys.version_info`
    Whole,
    /// `sys.version_info[:n]`, `n` being 1 or 2
    Prefix(usize),
    /// `sys.version_info[0]`, `sys.version_info.major`
    Major,
    /// `sys.version_info[1]`, `sys.version_info.minor`
    Minor,
}

impl Subject {
    fn of(expr: &ast::Expr) -> Option<Self> {
        match expr {
            expr if is_version_info(expr) => Some(Self::Whole),
            ast::Expr::Attribute(attr) if is_version_info(&attr.value) => {
                match attr.attr.as_str() {
                    "major" => Some(Self::Major),
                    "minor" => Some(Self::Minor),
                    _ => None,
                }
            }
            ast::Expr::Subscript(sub) if is_version_info(&sub.value) => match sub.slice.as_ref() {
                ast::Expr::Slice(slice) if slice.lower.is_none() && slice.step.is_none() => {
                    match int(slice.upper.as_deref()?)? {
                        n @ (1 | 2) => Some(Self::Prefix(n as usize)),
                        _ => None,
                    }
                }
                index => match int(index)? {
                    0 => Some(Self::Major),
                    1 => Some(Self::Minor),
                    _ => None,
                },
            },
            _ => None,
        }
    }

    fn read_constant(self, expr: &ast::Expr) -> Option<Vec<u32>> {
        match (self, expr) {
            (Self::Whole | Self::Prefix(_), ast::Expr::Tuple(tuple)) => {
                tuple.elts.iter().map(int).collect()
            }
            (Self::Major | Self::Minor, expr) => Some(vec![int(expr)?]),
            _ => None,
        }
    }

    /// `None` if it depends on more than the minor version (`(3, 13, 1)`)
    fn compare(self, minor: u32, constant: &[u32]) -> Option<Ordering> {
        let version = [3, minor];
        match self {
            Self::Major => Some(3.cmp(&constant[0])),
            Self::Minor => Some(minor.cmp(&constant[0])),
            Self::Prefix(n) => Some(version[..n].cmp(constant)),
            Self::Whole => {
                let len = constant.len().min(2);
                match version[..len].cmp(&constant[..len]) {
                    // `version_info` has 5 elements: (3, 13, 0, ...) > (3, 13)
                    Ordering::Equal if constant.len() <= 2 => Some(Ordering::Greater),
                    Ordering::Equal => None,
                    ord => Some(ord),
                }
            }
        }
    }
}

/// `sys.version_info`, or `version_info` imported from `sys`
fn is_version_info(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Name(name) => name.id.as_str() == "version_info",
        ast::Expr::Attribute(attr) => {
            attr.attr.as_str() == "version_info" && matches!(*attr.value, ast::Expr::Name(_))
        }
        _ => false,
    }
}

fn int(expr: &ast::Expr) -> Option<u32> {
    match expr {
        ast::Expr::Constant(c) => match &c.value {
            ast::Constant::Int(i) => i.to_string().parse().ok(),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustpython_parser::Parse;

    /// the annotations of the `if` and of the `else` branch, on one line
    fn branches(cond: &str) -> (String, String) {
        let cond = Condition::of(&ast::Expr::parse(cond, "<test>").unwrap());
        let show = |versions: Versions| {
            if versions.is_empty() {
                return "never".to_string();
            }
            let runs = versions.runs().into_iter();
            runs.map(|run| run.annotation(Versions::ALL, "").trim().replace('\n', " "))
                .collect::<Vec<_>>()
                .join(" / ")
        };
        (show(cond.holds), show(cond.fails))
    }

    #[track_caller]
    fn assert_branches(cond: &str, holds: &str, fails: &str) {
        assert_eq!(branches(cond), (holds.into(), fails.into()), "{cond}");
    }

    #[test]
    fn comparisons() {
        let (since, until) = ("@since(\"3.13\")", "@until(\"3.12\")");
        for cond in [
            "sys.version_info >= (3, 13)",
            "(3, 13) <= sys.version_info",
            "version_info > (3, 13)",
            "sys.version_info[:2] >= (3, 13)",
            "sys.version_info[1] >= 13",
            "sys.version_info.minor > 12",
            "not sys.version_info < (3, 13)",
        ] {
            assert_branches(cond, since, until);
        }
        assert_branches("sys.version_info < (3, 13)", until, since);
        assert_branches("sys.version_info >= (3,)", "", "never");
        assert_branches("sys.version_info[0] == 2", "never", "");
        assert_branches(
            "sys.version_info[:2] == (3, 12)",
            "@since(\"3.12\") @until(\"3.12\")",
            "@until(\"3.11\") / @since(\"3.13\")",
        );
    }

    #[test]
    fn combinations() {
        assert_branches(
            "sys.version_info >= (3, 11) and sys.version_info < (3, 13)",
            "@since(\"3.11\") @until(\"3.12\")",
            "@until(\"3.10\") / @since(\"3.13\")",
        );
        assert_branches(
            "sys.version_info < (3, 11) or sys.version_info >= (3, 13)",
            "@until(\"3.10\") / @since(\"3.13\")",
            "@since(\"3.11\") @until(\"3.12\")",
        );
    }

    #[test]
    fn undecided() {
        assert_branches("sys.platform == \"win32\"", "", "");
        // on another platform the `else` branch is taken, whatever the version
        assert_branches(
            "sys.platform == \"win32\" and sys.version_info >= (3, 13)",
            "@since(\"3.13\")",
            "",
        );
        // 3.13.0 or 3.13.1?
        assert_branches(
            "sys.version_info >= (3, 13, 1)",
            "@since(\"3.13\")",
            "@until(\"3.13\")",
        );
    }
}
