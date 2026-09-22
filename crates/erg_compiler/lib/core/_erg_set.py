class Set(set):
    # `set.__repr__` names the class of a subclass (`Set({1})`), where `list` and
    # `dict` do not; the bytecode backend builds plain sets, so print as one.
    def __repr__(self):
        return repr(set(self))
