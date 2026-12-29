"""Finds the methods that glue patches (`P = Patch C, Impl := T`) give to classes.

Where the class of a value is known, a method of a patch is the call of a function. Where
only the trait is known (`x: T` with `T <: Reverse`), the value decides, here.
"""

from fractions import Fraction
from functools import partial
from numbers import Rational

from _erg_contains_operator import contains_operator
from _erg_type import MutType

# name -> [(base, trait, member)]
_glue_patches = {}


def _lacks(cls, name) -> bool:
    return all(vars(c).get(name) is None for c in cls.__mro__ if c is not object)


def _install_operator(base, name, member):
    """Python looks for an operator in the class, so that is where it has to be.

    What the class already has is left alone: other code depends on `Str.__add__`.
    """
    if name == "__div__":
        name = "__truediv__"
    if not (name.startswith("__") and name.endswith("__")):
        return
    if not isinstance(base, type) or not _lacks(base, name):
        return
    try:
        setattr(base, name, member)
        # as if it were defined in the class
        if name == "__eq__" and _lacks(base, "__hash__"):
            base.__hash__ = None
    except TypeError:
        # a class that is not written in Python
        pass


def glue_patch__(trait, name, *bases):
    """Decorates a member of a glue patch that implements `trait` for `bases`."""

    def register(member):
        for base in bases:
            _glue_patches.setdefault(name, []).append((base, trait, member))
            _install_operator(base, name, member)
        return member

    return register


class _CollectionOf:
    def __init__(self, cls, elem):
        self.cls = cls
        self.elem = elem


def bound__(func, obj):
    """`"ab".twice` of a patch as a value: `func` is a function, not a method of `obj`."""
    return partial(func, obj)


def collection_of__(cls, elem):
    """The base of a patch for `[Int; _]`, which is not for `[Str; _]`."""
    return _CollectionOf(cls, elem)


def _is_a(obj, base) -> bool:
    if isinstance(base, _CollectionOf):
        return _is_a(obj, base.cls) and all(_is_a(elem, base.elem) for elem in obj)
    # `Int <: Ratio` in Erg; Python's classes are not related
    if isinstance(base, type) and issubclass(base, Fraction):
        return isinstance(obj, Rational)
    # `List` without its parameters is not a type that `in` accepts
    if isinstance(base, type) and hasattr(base, "generic_try_new"):
        return isinstance(obj, (base, base.__base__))
    return contains_operator(base, obj)


def _distance(obj, base, name):
    """How far the base of a patch is from the class of the value; None if unrelated."""
    mro = type(obj).__mro__
    if isinstance(base, type) and base in mro:
        distance = mro.index(base)
        # a subclass has an implementation of its own
        if any(name in vars(cls) for cls in mro[:distance]):
            return None
        return (0, distance)
    if not _is_a(obj, base):
        return None
    # a plain `str` where the patch is for `Str`: the most derived class is the closest
    return (1, -len(base.__mro__) if isinstance(base, type) else -len(mro))


class _Glued:
    """Has one attribute, whatever it is called."""

    __slots__ = ("member",)

    def __init__(self, member):
        self.member = member

    def __getattribute__(self, _name):
        return object.__getattribute__(self, "member")


def _find(obj, trait, name):
    """The member that the patch closest to the value provides, in a tuple"""
    best = None
    for base, impl, member in _glue_patches.get(name, ()):
        distance = _distance(obj, base, name.replace("!", "__erg_proc__"))
        if distance is None:
            continue
        # a patch may implement a subtrait of the one the member is declared in
        rank = (impl != trait, distance)
        # the later one of two for the same class: a module replaces what it imports
        if best is None or rank <= best[0]:
            best = (rank, (member,))
    if best is None:
        return None
    return best[1]


def glued__(obj, trait, name):
    """What to read the member `name` of `trait` from: `obj`, unless a patch provides it."""
    found = _find(obj, trait, name)
    if found is None and isinstance(obj, MutType):
        # `Int! <: Int`
        found = _find(obj.value, trait, name)
    if found is None:
        return obj
    member = found[0]
    # a function is a method. Not bound with `__get__`, which does not bind `None`
    return _Glued(partial(member, obj) if hasattr(type(member), "__get__") else member)
