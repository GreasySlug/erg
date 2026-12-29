def if__(cond, then, else_=lambda: None):
    if cond:
        return then()
    else:
        return else_()


# A loop body that needs a frame of its own is a function. A `?` or `return` in it
# leaves the function the loop is written in, so it hands the value out through
# the loop, wrapped in this.
class early_exit__:
    def __init__(self, value):
        self.value = value


def early_value__(exit_):
    return exit_.value


def for__(iterable, body):
    for i in iterable:
        res = body(i)
        if type(res) is early_exit__:
            return res


def while__(cond_block, body):
    while True:
        cond = cond_block()
        if type(cond) is early_exit__:
            return cond
        if not cond:
            return None
        res = body()
        if type(res) is early_exit__:
            return res


def with__(obj, body):
    with obj as o:
        return body(o)


def discard__(obj):
    pass


def assert__(test, msg=None):
    assert test, msg


def then__(x, f):
    if x is None or x is NotImplemented:
        return x
    else:
        return f(x)
