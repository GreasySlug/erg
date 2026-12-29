# Phantom class

Phantom types are marker traits that exist only to provide annotations to the compiler.
As a usage of phantom types, let's look at a type argument that is not used in the definition of the type.

```python
Length|Unit: {"m", "ft"}| = Class {.value = Ratio}

add|U: {"m", "ft"}|(x: Length(U), y: Length(U)): Length(U) =
    Length.new {.value = x.value + y.value}

a: Length("m") = Length.new {.value = 1.5}
b: Length("m") = Length.new {.value = 2.5}
assert add(a, b).value == 4.0
```

No attribute of `Length` holds `Unit`, so it does not exist at run time. Yet the compiler distinguishes lengths of different units.

```python,compile_fail
Length|Unit: {"m", "ft"}| = Class {.value = Ratio}

add|U: {"m", "ft"}|(x: Length(U), y: Length(U)): Length(U) =
    Length.new {.value = x.value + y.value}

a: Length("m") = Length.new {.value = 1.5}
c: Length("ft") = Length.new {.value = 2.5}
add a, c # TypeError: expected: Length("m"), but found: Length("ft")
```

However, a type variable whose kind is `Type` cannot be inferred if nothing uses it.

```python,compile_fail
Nil|T: Type| = Class()

n: Nil(Int) = Nil.new() # TypeError: cannot uniquely determine the type parameter of the invariant type
```

In such a case, whatever the `T` type is, it must be consumed on the right-hand side. A type of size zero, such as a list of length zero, is convenient because it has little runtime overhead.

```python
Nil|T: Type| = Class {.phantom = [T; 0]}

nil|T: Type|(t: {T}): Nil(T) = Nil.new {.phantom = []}

f(_: Nil(Int)) = "Nil(Int)"
assert f(nil Int) == "Nil(Int)"
```

But it's a little tricky to understand the intent, and it can't be used except when the type argument is a type.

In such a case, a phantom type is just what you need. A phantom type is a generalized type of size 0.

> __Note__: `Phantom` is not implemented yet.

```python,checker_ignore
Nil T = Class(Impl := Phantom T)

nil = Nil(Int).new()
assert nil.__size__ == 0
```

`Phantom` holds the type `T`. But in fact the size of the `Phantom T` type is 0 and does not hold an object of type `T`.

Also, `Phantom` can consume arbitrary type arguments in addition to its type. In the following example, `Phantom` holds a type argument called `State`, which is a subtype object of `Str`.
Again, `State` is a fake type variable that does not appear in the object's entity.

```python,checker_ignore
VM!(State: {"stopped", "running"}!) = Class(..., Impl := Phantom! State)
VM!("stopped").
    start! ref! self("stopped" ~> "running") =
        self.do_something!()
        self::set_phantom!("running")
```

The `State` is updated via the `update_phantom!` or `set_phantom!` methods.
This is the method provided by the standard patch for `Phantom!` (the variable version of `Phantom`), and its usage is the same as the variable `update!` and `set!`.
