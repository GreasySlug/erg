# The prelude every generated program is built on: what it imports are
# re-exports, there for the code below it to use by name, not uses of this
# module's own.
# ruff: noqa: F401

from numbers import Rational

from _erg_bool import Bool, BoolMut
from _erg_bytes import Bytes
from _erg_contains_operator import contains_operator
from _erg_dict import Dict
from _erg_float import Float, FloatMut
from _erg_int import Int, IntMut
from _erg_iterable import (
    iterable_all,
    iterable_any,
    iterable_chain,
    iterable_filter,
    iterable_find,
    iterable_map,
    iterable_nth,
    iterable_position,
    iterable_reduce,
    iterable_skip,
)
from _erg_list import List, UnsizedList
from _erg_mutate_operator import mutate_operator
from _erg_nat import Nat, NatMut
from _erg_range import (
    ClosedRange,
    LeftOpenRange,
    OpenRange,
    Range,
    RangeIterator,
    RightOpenRange,
)
from _erg_ratio import Ratio, RatioMut
from _erg_result import (
    Either,
    Error,
    ErrorFrame,
    Option,
    OptionMut,
    Result,
    is_err,
    is_ok,
    panic_err,
    push_err_frame,
    result_unwrap,
    result_unwrap_or,
    result_unwrap_or_exec,
)
from _erg_set import Set
from _erg_str import Str, StrMut
from _erg_type import Cell, StructuralType, is_ge, is_gt, is_le, is_lt, is_subtype
from _erg_type import MutType as _MutType

Record = tuple


class Never:
    pass


from typing import Generic, TypeVar

Ty = TypeVar("Ty")
M = TypeVar("M", bound=int)
L = TypeVar("L", bound=int)
T = TypeVar("T", bound=int)
I = TypeVar("I", bound=int)
Θ = TypeVar("Θ", bound=int)
N = TypeVar("N", bound=int)
J = TypeVar("J", bound=int)


class Dimension(Generic[Ty, M, L, T, I, Θ, N, J]):
    val: float

    def __init__(self, val: float):
        self.val = val

    def __float__(self):
        return float(self.val)

    def __int__(self):
        return int(self.val)

    def __str__(self):
        return f"Dimension({self.val})"

    def __add__(self, other):
        return Dimension(self.val + other)

    def __radd__(self, other):
        return Dimension(other + self.val)

    def __sub__(self, other):
        return Dimension(self.val - other)

    def __rsub__(self, other):
        return Dimension(other - self.val)

    def __mul__(self, other):
        return Dimension(self.val * other)

    def __rmul__(self, other):
        return Dimension(other * self.val)

    def __truediv__(self, other):
        return Dimension(self.val / other)

    def __floordiv__(self, other):
        return Dimension(self.val // other)

    def __rtruediv__(self, other):
        return Dimension(other / self.val)

    def __rfloordiv__(self, other):
        return Dimension(other // self.val)

    def __eq__(self, other):
        return self.val == other.val

    def __ne__(self, other):
        return self.val != other.val

    def __lt__(self, other):
        return self.val < other.val

    def __le__(self, other):
        return self.val <= other.val

    def __gt__(self, other):
        return self.val > other.val

    def __ge__(self, other):
        return self.val >= other.val

    def value(self):
        return self.val

    def type_check(self, t: type) -> bool:
        return t.__name__ == "Dimension"


def pow__(base, exp):
    # `base ** exp` for Erg's `Ratio`. A negative exponent is exact -- `2 ** -1`
    # is 1/2, not the float 0.5 -- which is what the `**` operator emits too, so
    # `pow(2, -1)` and `2 ** -1` agree. Everything else keeps Python's `**`.
    if isinstance(exp, int) and exp < 0 and not isinstance(base, (float, complex)):
        return Ratio(base) ** exp
    return base**exp


def true_div(a, b):
    # Exact division for Erg's `Ratio`. Used when the operand types are not known
    # at compile time (e.g. a generic `f x = x / 2`): integers divide to an exact
    # `Ratio` (`1 / 3` stays `1/3`), while `Float`/`Complex` and a class that
    # implements `Div` keep their own `/`.
    from _erg_type import MutType

    if isinstance(a, MutType):
        a = a.value
    if isinstance(a, Rational) and not isinstance(b, (float, complex)):
        return Ratio(a) / b
    return a / b
