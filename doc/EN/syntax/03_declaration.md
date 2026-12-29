# Declaration

Declaration is the syntax for specifying the type of variable to be used.
Declarations can be made anywhere in the code, but declarations alone do not refer to the variables. They must be initialized.
After the assignment, the declaration can be checked to ensure that the type is compatible with the object to which it is assigned.

```python
i: Int
# Can be declared at the same time as the assignment, like i: Int = 2
i = 2
i: Num
i: Nat
i: -2..2
i: {2}
```

Declaration after assignment is similar to type checking by `assert`, but has the feature that it is checked at compile time.
Type checking by `assert` at runtime can be checked for "may be type Foo", but type checking by `:` at compile time is strict: if the type is not determined to be "type Foo", it will not pass the check and an error will occur.

```python
random = import "random"

i = random.randint!(-1, 10)
if! i in Nat, do!: # this may be true
    print! "i is a Nat"
i: Int # this will pass
```

```python,compile_fail
random = import "random"

i = random.randint!(-1, 10)
i: Nat # TypeError: this will not pass (-1 is not an element of Nat)
```

Functions can be declared in 2 different ways.

```python
f: (x: Int, y: Int) -> Int
f x, y = x + y

g: (Int, Int) -> Int
g x, y = x + y
```

In the first way the argument names are declared explicitly. If you want to give the arguments arbitrary names, you can declare them in the second way. In that case, only the name and its type will be seen by type checking.
A type error will result if the types are different at definition time.

```python,compile_fail
T = Trait {
    .f = (self: Self, x: Int, y: Int) -> Int
}

C = Class()
C|<: T|.
    # TypeError: `.f` must be type of `(self: C, x: Int, y: Int) -> Int`, not `(self: C, x: Int, y: Str) -> Int`
    f(self, x: Int, y: Str): Int = x + len(y)
```

> __Note__: Argument names that differ from those of the declaration are not reported yet.

<p align='center'>
    <a href='./02_name.md'>Previous</a> | <a href='./04_function.md'>Next</a>
</p>
