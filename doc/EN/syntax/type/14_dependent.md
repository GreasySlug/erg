# dependent type

Dependent types are a feature that can be said to be the biggest feature of Erg.
A dependent type is a type that takes a value as an argument. Ordinary polymorphic types can take only types as arguments, but dependent types relax that restriction.

A typical dependent type is `[T; N]` (`List(T, N)`).
This type is determined not only by the content type `T` but also by the number of contents `N`. `N` contains an object of type `Nat`.

```python
a1 = [1, 2, 3]
a2 = [4, 5, 6, 7]
assert a1 in List(Nat, 3)
assert a2 in List(Nat, 4)
assert a1 + a2 in List(Nat, 7)
```

If the type arguments of the arguments passed to a function are related to the return type, write:

```python
concat|T: Type, M: Nat, N: Nat|(l: [T; M], r: [T; N]): [T; M + N] = l + r

_: [Int; 5] = concat [1, 2, 3], [4, 5]
```

```python,compile_fail
concat|T: Type, M: Nat, N: Nat|(l: [T; M], r: [T; N]): [T; M + N] = l + r

concat([1, 2, 3], [4, 5])[5] # IndexError: index 5 is out of range
```

When defining a dependent type, all type arguments must be constants.

You can define your own dependent types too. The type arguments are declared in `||`, and methods can be defined for particular type arguments.
In the following example, only a stopped `VM` can be started, and only a running one can be stopped.

```python
VM|State: {"stopped", "running"}| = Class {.id = Nat}
VM("stopped").
    start(self): VM("running") = VM.new {.id = self.id}
VM("running").
    stop(self): VM("stopped") = VM.new {.id = self.id}

vm: VM("stopped") = VM.new {.id = 1}
running = vm.start()
stopped = running.stop()
```

```python,compile_fail
VM|State: {"stopped", "running"}| = Class {.id = Nat}
VM("stopped").
    start(self): VM("running") = VM.new {.id = self.id}
VM("running").
    stop(self): VM("stopped") = VM.new {.id = self.id}

vm: VM("stopped") = VM.new {.id = 1}
vm.stop() # TypeError: expected: VM("running"), but found: VM("stopped")
```

Dependent types themselves exist in existing languages, but Erg has the feature of defining procedural methods on dependent types.
The type arguments of mutable dependent types can be transitioned by method application. The length of `List!` is such an argument.

```python
v = ![1, 2]
v.push! 3
_: List!(Int, 3) = v
```

In a definition of your own, the transition is specified with `~>`.

> __Note__: `~>` and `Phantom` are not implemented yet.

```python,checker_ignore
# The Phantom type has an attribute called Phantom whose value is the same as the type argument
T X: Int = Class(Impl := Phantom X)
T(X).
    x self = self::Phantom

assert T(1).x() == 1

# Note that `Id` is an immutable type and cannot be transitioned
VM!(State: {"stopped", "running"}! := _, Id: Nat := _) = Class(..., Impl := Phantom! State)
VM!().
    # Variables that do not change can be omitted by passing `_`.
    start! ref! self("stopped" ~> "running") =
        self.initialize_something!()
        self::set_phantom!("running")

# You can also cut out by type argument (only in the module where it's defined)
VM!.new() = VM!(!"stopped", 1).new()
VM!("running" ~> "stopped").
    stop! ref! self =
        self.close_something!()
        self::set_phantom!("stopped")

vm = VM!.new()
vm.start!()
vm.stop!()
vm.stop!() # TypeError: VM!(!"stopped", 1) doesn't have .stop!()
# hint: VM!(!"running", 1) has .stop!()
```

You can also embed or inherit existing types to create polymorphic types.

```python
MyList|T| = Inherit List(T)

MyStruct|T| = Class {.items = List(T)}
MyStruct(T).
    first self = self.items[0]

s = MyStruct.new {.items = [1, 2, 3]}
assert s.first() == 1
```

> __Note__: Using a type argument that is not a type, such as `N: Nat`, in the base type is not implemented yet.

```python,checker_ignore
MyList|T, N: Nat| = Inherit [T; N]

# The type of self: Self(T, N) changes in conjunction with .array
MyStruct!|T, N: Nat| = Class {.array = [T; N]!}
```

<p align='center'>
    <a href='./13_algebraic.md'>Previous</a> | <a href='./15_quantified.md'>Next</a>
</p>
