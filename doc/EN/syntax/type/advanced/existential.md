# Existential type

If there is a for-all type corresponding to ∀, it is natural to assume that there is an existential type corresponding to ∃.
Existential types are not difficult. You already know the existential type, just not consciously aware of it as such.

```python
f x: Show = log x

f 1
f "a"
```

The trait `Show` above is used as the existential type.
In contrast, `X` below is a type variable, and the type of `f` is a for-all type.

```python
f|X <: Show|(x: X): X = x

assert f(1) + 1 == 2
```

In fact, the existential type can be replaced by a for-all type. So why is there such a thing as an existential type?
First of all, as we saw above, existential types do not involve type variables, which simplifies type specification.
Also, the elements of a collection can be of different types, as long as each of them satisfies the trait.

```python
show_all(arr: [Show; _]) = [str x | x <- arr]

assert show_all([1, "a", None]) == ["1", "a", "None"]
```

However, as you can see, the existential type forgets or expands the original type, so if you do not want to expand the return type, you must use the for-all type.
Conversely, types that are only taken as arguments and are not relevant to the return value may be written as existential types.

```python
# id(1): I want it to be Int
id|T|(x: T): T = x
assert id(1) + 1 == 2
# |S <: Show|(s: S) -> () is redundant
show(s: Show) = log s
```

```python,compile_fail
as_show(s: Show): Show = s

as_show(1) + 1 # TypeError: cannot add `Show` and `Int`
```

By the way, a class is not called an existential type. A class is not called an existential type, because its elemental objects are predefined.
Existential type means any type that satisfies a certain trait, and it is not the place to know what type is actually assigned.
