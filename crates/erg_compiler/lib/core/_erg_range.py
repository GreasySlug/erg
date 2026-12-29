from _erg_nat import Nat
from _erg_str import Str
from _erg_type import _unwrap_mut as _unwrap

# from collections.abc import Iterable, Sequence, Iterator, Container


# `"a".."e"` is counted and indexed by the code points
def _ord(x):
    x = _unwrap(x)
    return ord(x) if isinstance(x, str) else x


def _bound_repr(x):
    x = _unwrap(x)
    if isinstance(x, str):
        return '"' + x.replace("\\", "\\\\").replace('"', '\\"') + '"'
    return repr(x)


class Range:
    # what the subclasses are: whether `start` and `end` belong to the range
    _includes_start = True
    _includes_end = True
    _op = ".."

    def __init__(self, start, end):
        self.start = start
        self.end = end

    def __contains__(self, item):
        if self._includes_start:
            if not self.start <= item:
                return False
        elif not self.start < item:
            return False
        if self._includes_end:
            return item <= self.end
        else:
            return item < self.end

    def __repr__(self):
        return f"{_bound_repr(self.start)}{self._op}{_bound_repr(self.end)}"

    def __eq__(self, other):
        return (
            type(self) is type(other)
            and self.start == other.start
            and self.end == other.end
        )

    def __ne__(self, other):
        return not self.__eq__(other)

    def __hash__(self):
        return hash((type(self).__name__, _unwrap(self.start), _unwrap(self.end)))

    # the first and the last element, as integers (code points for `Str`).
    # The range is empty if the last is less than the first.
    def _first(self):
        return _ord(self.start) + (0 if self._includes_start else 1)

    def _last(self):
        return _ord(self.end) - (0 if self._includes_end else 1)

    # `[start, stop)`, as Python's slices are
    @classmethod
    def from_slice(cls, slice):
        start = slice.start - (0 if cls._includes_start else 1)
        end = slice.stop - (1 if cls._includes_end else 0)
        return cls(start, end)

    def into_slice(self):
        return slice(self._first(), self._last() + 1)

    def __getitem__(self, item):
        length = len(self)
        index = item.__index__()
        if index < 0:
            index += length
        if not 0 <= index < length:
            raise IndexError("Index out of range")
        res = self._first() + index
        if isinstance(_unwrap(self.start), str):
            return type(_unwrap(self.start))(chr(res))
        return res

    def __len__(self):
        # len(1..4) == 4, len(1..<4) == 3, len(1<..4) == 3, len(1<..<4) == 2,
        # and an empty range (`5..1`, `1<..<2`) has no elements, not -3 or -1
        return max(0, int(self._last() - self._first() + 1))

    def __iter__(self):
        return RangeIterator(rng=self)


# Sequence.register(Range)
# Container.register(Range)
# Iterable.register(Range)


# represents `start<..end`
class LeftOpenRange(Range):
    _includes_start = False
    _op = "<.."


# represents `start..<end`
class RightOpenRange(Range):
    _includes_end = False
    _op = "..<"


# represents `start<..<end`
class OpenRange(Range):
    _includes_start = False
    _includes_end = False
    _op = "<..<"


# represents `start..end`
class ClosedRange(Range):
    pass


class RangeIterator:
    def __init__(self, rng):
        self.rng = rng
        self.needle = self.rng.start
        if issubclass(Nat, type(self.rng.start)):
            if self.needle not in self.rng:
                self.needle += 1
        elif issubclass(Str, type(self.rng.start)):
            if self.needle not in self.rng:
                self.needle = Str(chr(ord(self.needle) + 1))
        else:
            if self.needle not in self.rng:
                self.needle = self.needle.succ()

    def __iter__(self):
        return self

    def __next__(self):
        if issubclass(Nat, type(self.rng.start)):
            if self.needle in self.rng:
                result = self.needle
                self.needle += 1
                return result
        elif issubclass(Str, type(self.rng.start)):
            if self.needle in self.rng:
                result = self.needle
                self.needle = Str(chr(ord(self.needle) + 1))
                return result
        else:
            if self.needle in self.rng:
                result = self.needle
                self.needle = self.needle.succ()
                return result
        raise StopIteration


# Iterator.register(RangeIterator)
