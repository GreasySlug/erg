from _erg_control import then__
from _erg_result import Error
from _erg_type import MutType


class Int(int):
    def try_new(i):  # -> Result[Nat]
        if isinstance(i, int):
            return Int(i)
        else:
            return Error("not an integer")

    def bit_count(self):
        if hasattr(int, "bit_count"):
            return int.bit_count(self)
        else:
            return bin(self).count("1")

    def succ(self):
        return Int(self + 1)

    def pred(self):
        return Int(self - 1)

    def mutate(self):
        return IntMut(self)

    def __add__(self, other):
        return then__(int.__add__(self, other), Int)

    def __sub__(self, other):
        return then__(int.__sub__(self, other), Int)

    def __mul__(self, other):
        return then__(int.__mul__(self, other), Int)

    def __div__(self, other):
        return then__(int.__div__(self, other), Int)

    def __floordiv__(self, other):
        return then__(int.__floordiv__(self, other), Int)

    def __pow__(self, other):
        return then__(int.__pow__(self, other), Int)

    def __rpow__(self, other):
        return then__(int.__pow__(other, self), Int)

    def __pos__(self):
        return self

    def __neg__(self):
        return then__(int.__neg__(self), Int)


def _unwrap(other):
    return other.value if isinstance(other, MutType) else other


def _cell(value):
    """What an operation of an `Int!` gives: a cell, as those of a `Float!` do."""
    if isinstance(value, int):
        return IntMut(value)
    if isinstance(value, float):
        from _erg_float import FloatMut

        return FloatMut(value)
    # `i * 1/3`: a `Ratio`, or whatever the other operand made of it
    return value


class IntMut(MutType):  # inherits Int
    value: Int

    # the cell that holds a result; `NatMut` keeps a `Nat!` where the result is one
    _cell = staticmethod(_cell)

    def __init__(self, i):
        self.value = Int(i)

    def __int__(self):
        return self.value.__int__()

    # `range(i)`, `l[i]`, `"a" * i`: what Python takes an integer by
    def __index__(self):
        return self.value.__int__()

    def __float__(self):
        return self.value.__float__()

    def __repr__(self):
        return self.value.__repr__()

    def __hash__(self):
        return self.value.__hash__()

    def __eq__(self, other):
        return self.value == _unwrap(other)

    def __ne__(self, other):
        return self.value != _unwrap(other)

    def __le__(self, other):
        return self.value <= _unwrap(other)

    def __ge__(self, other):
        return self.value >= _unwrap(other)

    def __lt__(self, other):
        return self.value < _unwrap(other)

    def __gt__(self, other):
        return self.value > _unwrap(other)

    # The arithmetic is done on an `int` and not on the `Int`/`Nat`: `Nat.__add__`
    # makes a `Nat` of the sum, and `!5 + (-10)` is none.
    def __add__(self, other):
        return self._cell(int(self.value) + _unwrap(other))

    def __sub__(self, other):
        return self._cell(int(self.value) - _unwrap(other))

    def __mul__(self, other):
        return self._cell(int(self.value) * _unwrap(other))

    def __floordiv__(self, other):
        return self._cell(int(self.value) // _unwrap(other))

    # a `Float!`: `IntMut(5 / 2)` was 2
    def __truediv__(self, other):
        return self._cell(int(self.value) / _unwrap(other))

    def __mod__(self, other):
        return self._cell(int(self.value) % _unwrap(other))

    def __pow__(self, other):
        return self._cell(int(self.value) ** _unwrap(other))

    # Reflected forms, so `100 - i` works and not just `i - 100`: Python looks
    # these up on the type, so `MutType.__getattr__` cannot stand in for them.
    def __radd__(self, other):
        return self._cell(_unwrap(other) + int(self.value))

    def __rsub__(self, other):
        return self._cell(_unwrap(other) - int(self.value))

    def __rmul__(self, other):
        return self._cell(_unwrap(other) * int(self.value))

    def __rfloordiv__(self, other):
        return self._cell(_unwrap(other) // int(self.value))

    def __rtruediv__(self, other):
        return self._cell(_unwrap(other) / int(self.value))

    def __rmod__(self, other):
        return self._cell(_unwrap(other) % int(self.value))

    def __rpow__(self, other):
        return self._cell(_unwrap(other) ** int(self.value))

    def __pos__(self):
        return self

    def __neg__(self):
        return IntMut(-self.value)

    def __abs__(self):
        return self._cell(abs(int(self.value)))

    def update(self, f):
        self.value = Int(f(self.value))

    def inc(self, i=1):
        self.value = Int(self.value + i)

    def dec(self, i=1):
        self.value = Int(self.value - i)

    def succ(self):
        return self.value.succ()

    def pred(self):
        return self.value.pred()

    def copy(self):
        return IntMut(self.value)
