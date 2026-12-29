# Generalized Algebraic Data Types (GADTs)

Erg can create Generalized Algebraic Data Types (GADTs) by giving classes type arguments that describe their state.

First, let's define an ordinary algebraic data type by classifying an Or type.

```python
Nil = Class()
Cons = Class {.head = Int; .rest = IntList}
IntList = Class Nil or Cons
IntList.
    nil() = IntList.new Nil.new()
    cons head: Int, rest: IntList = IntList.new Cons.new {.head = head; .rest = rest}
    head(self): Int = match self::base:
        (c: Cons) -> c.head
        (_: Nil) -> panic "empty list"
{nil; cons} = IntList

print! cons(1, cons(2, nil())).head() # 1
```

> __Note__: A class that is both recursive and polymorphic, such as `List T` with `rest = List T`, is not implemented yet.

This is a naive implementation and doesn't show the true value of GADTs.
For example, the `.head` method above will panic if the list is empty (`nil().head()`), but this check can be done at compile time.

```python
MyList|T, State: {"Empty", "Nonempty"}| = Class {.elems = List(T)}

nil|T|(): MyList(T, "Empty") = MyList.new {.elems = []}
cons|T, S: {"Empty", "Nonempty"}|(head: T, rest: MyList(T, S)): MyList(T, "Nonempty") =
    MyList.new {.elems = [head] + rest.elems}

# only a list that is known to be nonempty has `.head`
MyList(T, "Nonempty").
    head(self): T = self.elems[0]

print! cons(1, cons(2, nil())).head() # 1
```

```python,compile_fail
MyList|T, State: {"Empty", "Nonempty"}| = Class {.elems = List(T)}
MyList(T, "Nonempty").
    head(self): T = self.elems[0]

nil: MyList(Int, "Empty") = MyList.new {.elems = []}
nil.head() # TypeError: expected: MyList(_, "Nonempty"), but found: MyList(_, "Empty")
```

The reason we define `nil|T|()` as a function is that we don't need to specify the type when using it. It is inferred from the list to which `cons` adds an element.

An example of GADTs that is often explained on the street is a list that can judge whether the contents are empty or not by type as above.
Erg can be further refined to define a list with length.

> __Note__: This is not implemented yet: an expression such as `N+1` or `N >= 1` cannot be an argument of a user-defined type. The built-in `[T; N]` has its length in its type.

```python,checker_ignore
MyList|T, N: Nat| = Class {.elems = List(T)}

nil|T|(): MyList(T, 0) = MyList.new {.elems = []}
cons|T, N: Nat|(head: T, rest: MyList(T, N)): MyList(T, N+1) =
    MyList.new {.elems = [head] + rest.elems}

MyList(T, N | N >= 1).
    head(self): T = self.elems[0]
MyList(T, N | N >= 2).
    pair(self): (T, T) = self.elems[0], self.elems[1]

print! cons(1, cons(2, nil())).pair() # (1, 2)
print! cons(1, nil()).pair() # TypeError
print! cons(1, nil()).head() # 1
print! nil().head() # TypeError
```
