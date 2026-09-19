class Set(set):
    # `set.__repr__` names the class of a subclass (`Set({1})`), where `list` and
    # `dict` do not; the bytecode backend builds plain sets, so print as one.
    def __repr__(self):
        if not self:
            return "set()"
        return "{" + ", ".join(map(repr, self)) + "}"
