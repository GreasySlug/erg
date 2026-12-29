# Marker Trait

Marker traits are traits without required attributes. That is, you can Impl without implementing any method.
It seems meaningless without the required attribute, but since the information that it belongs to the trait is registered, you can use the patch method or get special treatment by the compiler.

```python
# a trait that requires nothing
Printable = Trait {=}

Document = Class {.text = Str}
DocumentIsPrintable = Patch Document, Impl := Printable

print_out!(x: Printable) = print! "printing..."

print_out! Document.new {.text = "abc"}
```

```python,compile_fail
Printable = Trait {=}

print_out!(x: Printable) = print! "printing..."

print_out! 1 # TypeError: expected: Printable, but found: Nat
```

All marker traits are to be subsumed by the `Marker` trait, and `Light` is to be provided as standard as a kind of marker trait.
Marker traits can also be excluded in a subclass with the `Excluding` argument.

> __Note__: `Marker`, `Light` and `Excluding` are not implemented yet.

```python,checker_ignore
Light = Subsume Marker

Person = Class {.name = Str; .age = Nat} and Light

M = Subsume Marker
MarkedInt = Inherit Int, Impl := M

i = MarkedInt.new(2)
assert i + 1 == 3
assert i in M

NInt = Inherit MarkedInt, Impl := N, Excluding := M
```