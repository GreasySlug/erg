x = 1
y = None
z = "z"


class Point:
    x = 3

    def norm(self):
        return self.x


def g(x=1.5):
    return x


def pos(x=1, /):
    return x


def strings(a="),", b="b"):
    return a + b


def multi(a, b=2):
    return (a, b)


def opt(x):
    return x


def quoted(x):
    return Point()


def kw(a, *, k=0):
    return a + k


def star(*args, **kwargs):
    return list(args)


def over(x):
    return x


async def later():
    return 1


def point():
    return Point()


def keyword(do):
    return do
