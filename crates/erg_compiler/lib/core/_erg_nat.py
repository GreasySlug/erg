from _erg_control import then__
from _erg_int import (
    Int,
    IntMut,  # don't unify with the above line
)
from _erg_result import Error
from _erg_type import MutType, _unwrap_mut


def _nat_or_int(value):
    return Nat(value) if value >= 0 else value


class Nat(Int):
    def __init__(self, i):
        if int(i) < 0:
            raise ValueError(f"Nat can't be negative: {i}")

    def try_new(i):  # -> Result[Nat]
        value = _unwrap_mut(i)
        if not isinstance(value, int):
            return Error("not an integer")
        elif value >= 0:
            return Nat(value)
        else:
            return Error(f"Nat can't be negative: {i}")

    def times(self, f):
        for _ in range(self):
            f()

    def saturating_sub(self, other):
        if self > other:
            return self - other
        else:
            return 0

    def mutate(self):
        return NatMut(self)

    # `Nat + Int` is an `Int`: `1 + (-4)` used to raise, as a `Nat` was made of it
    def __add__(self, other):
        return then__(super().__add__(other), _nat_or_int)

    def __mul__(self, other):
        return then__(super().__mul__(other), _nat_or_int)

    def __pos__(self):
        return self


class NatMut(IntMut):  # and Nat
    value: Nat

    def __init__(self, n: Nat):
        # a `Bool!` that is moved into a `Nat!`
        if isinstance(n, MutType):
            n = Nat(_unwrap_mut(n))
        if int(n) < 0:
            raise ValueError(f"Nat can't be negative: {n}")
        # `n` may be an `int` (`NatMut(3)` in Python), which has no `succ` or `times`
        self.value = n if isinstance(n, Nat) else Nat(n)

    # The operators are those of `IntMut`. What they give is a `Nat!` where it can
    # be one (`2 + n`, `n * n`), and an `Int!` where it is negative (`2 - n`).
    @staticmethod
    def _cell(value):
        if isinstance(value, int) and value >= 0:
            return NatMut(Nat(value))
        return IntMut._cell(value)

    def __repr__(self):
        return self.value.__repr__()

    def __hash__(self):
        return self.value.__hash__()

    def update(self, f):
        self.value = Nat(f(self.value))

    # those of `IntMut` would leave an `Int`, and a negative one at that
    def inc(self, i=1):
        self.update(lambda old: old + i)

    def dec(self, i=1):
        self.update(lambda old: old - i)

    def try_new(i):  # -> Result[Nat]
        if i >= 0:
            return NatMut(i)
        else:
            return Error("Nat can't be negative")

    def times(self, f):
        for _ in range(self.value):
            f()

    def copy(self):
        return NatMut(self.value)
