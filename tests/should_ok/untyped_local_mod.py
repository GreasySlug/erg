def a(x):
    return x


def b(x: int = ...) -> int:
    return x


NAME = "n"


class K:
    def __init__(self, v):
        self.v = v

    def get(self):
        return self.v

    def add(self, x, y=0):
        return self.v + x + y


def mk():
    return []
