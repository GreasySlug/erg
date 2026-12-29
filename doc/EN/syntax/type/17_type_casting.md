# Cast

## Upcasting

Because Python is a language that uses duck typing, there is no concept of casting. There is no need to upcast, and there is essentially no downcasting.
However, Erg is statically typed, so there are times when casting must be done.
A simple example is `1 + 2.0`: the operation `+`(Int, Ratio) is defined because `Int <: Ratio`, so 1 is upcast to an instance of Ratio.

~~The Erg extended bytecode adds type information to BINARY_ADD, in which case the type information is Ratio-Ratio. In this case, the BINARY_ADD instruction does the casting of Int, so no special instruction specifying the cast is inserted. So, for example, even if you override a method in a child class, if you specify the parent as the type, type coercion is performed and the method is executed in the parent's method (name modification is performed at compile time to refer to the parent's method). The compiler only performs type coercion validation and name modification. The runtime does not cast objects (currently. Cast instructions may be implemented for execution optimization).~~

An upcast does not change the object. If a method is overridden in a child class, the method of the child class is called, even if the parent class is specified as the type.

```python
@Inheritable
Parent = Class()
Parent.
    greet! self = print! "Hello from Parent"

Child = Inherit Parent
Child.
    # Override requires Override decorator
    @Override
    greet! self = print! "Hello from Child"

greet! p: Parent = p.greet!()

greet! Parent.new() # "Hello from Parent"
greet! Child.new() # "Hello from Child"
```

This behavior does not create an incompatibility with Python. In the first place, Python does not specify the type of a variable, so that all variables are typed as type variables, so to speak. The same behavior is achieved if you do not specify a type in Erg.

```python
@Inheritable
Parent = Class()
Parent.
    greet! self = print! "Hello from Parent"

Child = Inherit Parent
Child.
    @Override
    greet! self = print! "Hello from Child"

greet! some = some.greet!()

greet! Parent.new() # "Hello from Parent"
greet! Child.new() # "Hello from Child"
```

An upcast also takes place when an object is assigned to a variable of a larger type.

```python
assert 1 == 1.0

r: Ratio = 1
assert r == 1.0
```

`.from` and `.into` are to be automatically implemented for types that are inherited from each other.

> __Note__: This is not implemented yet.

```python,checker_ignore
assert Ratio.from(1) == 1.0
assert 1.into(Ratio) == 1.0
```

## Forced upcasting

In many cases, upcasting of objects is automatic, depending on the function or operator that is called.
However, there are cases when you want to force upcasting. In that case, you can use `as`.

```python
n = 1
n.times! do!:
    print! "Hello"

i = n as Int
```

```python,compile_fail
n = 1
i = n as Int
i.times! do!: # TypeError: expected: Nat, but found: Int
    print! "Hello"
```

```python,compile_fail
n = 1
s = n as Str # TypeError: expected: Str, but found: Nat
```

You cannot cast to unrelated types or subtypes with ``as``.

## Forced casting

You can use `typing.cast` to force casting. This can convert the target to any type.
In Python, `typing.cast` does nothing at runtime, but in Erg the conversion will be performed by the constructor if object's type is built-in[<sup id="f1">1</sup>](#1).
For non-built-in types, the safety is not guaranteed at all.

```python
typing = pyimport "typing"

s = typing.cast Str, 1

assert s == "1"
print! s + "a" # 1a
```

```python,checker_ignore
typing = pyimport "typing"

C = Class { .x = Int }

c = typing.cast C, 1
print! c.x # run-time AttributeError: 'Nat' object has no attribute 'x'
```

## Downcasting

Since downcasting is generally unsafe and the conversion method is non-trivial, a function named `try_from`, which returns a `Result`, is used instead.

```python
IntTryFromFloat = Patch Int
IntTryFromFloat.
    try_from f: Float =
        if f.is_integer():
            do: int f
            do: Error "conversion failed"

assert IntTryFromFloat.try_from(2.0f64) in Int
assert IntTryFromFloat.try_from(2.5f64) in Error
```

---

<span id="1" style="font-size:x-small"><sup>1</sup> This conversion is a byproduct of the current implementation and will be removed in the future. [↩](#f1) </span>

<p align='center'>
    <a href='./16_subtyping.md'>Previous</a> | <a href='./18_mut.md'>Next</a>
</p>
