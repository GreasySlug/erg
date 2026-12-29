class Set(set):
    # `set.__repr__` names the class of a subclass (`Set({1})`), where `list` and
    # `dict` do not; a set is printed the way Python prints a plain one.
    def __repr__(self):
        return repr(set(self))

    def update(self, f):
        # In place, like `List.update`: an alias of the set has to see the new
        # elements, and rebinding `self` would leave the caller's set untouched.
        # This hides `set.update` (the union), which Erg does not name `update!`;
        # `Set!`'s `update!` is the one of `Immutizable`, as `List!`'s is.
        new = f(Set(self))
        self.clear()
        super().update(new)

    def set(self, value):
        # `.set! x` is `.update! _ -> x`
        self.update(lambda _old: value)

    # `s.strict_map! f`, in place for the same reason
    def strict_map__erg_proc__(self, f):
        new = [f(elem) for elem in self]
        self.clear()
        super().update(new)
