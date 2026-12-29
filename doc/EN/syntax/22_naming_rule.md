# Naming convention

If you want to use a variable as a constant expression, make sure it starts with a capital letter. Two or more letters may be lowercase.

```python
i: Option Type = Int
match i:
    (t: Type) -> log "type"
    None -> log "None"
```

Objects with side effects always end with `!`. Procedures and procedural methods, and mutable types.
However, the `Proc` type itself is not mutable.

```python
p! = print!
p! "proc"
f = x -> x + 1 # a function does not need `!`

Counter! = Class {.n = Int!}
```

```python,compile_fail
p = print! # HasEffect: cannot assign a procedure to a normal variable
```

If you want to expose an attribute to the outside world, define it with `.` at the beginning. If you don't put `.` at the beginning, it will be private. To avoid confusion, they cannot coexist within the same scope.

```python,compile_fail
.x = 1
x = 2 # AssignError: variable x cannot be assigned more than once
```

## Literal Identifiers

The above rule can be circumvented by enclosing the string in single quotes (''). However, in this case, even if the value is a constant expression, it is not considered a constant.
A character string enclosed in single quotes like this is called a literal identifier.
This is used when calling APIs (FFI) of other languages such as Python. For example, a declaration file (`.d.er`) can give a name with `!` to a Python function that has side effects.

```python,checker_ignore
# foo.d.er
.bar! = 'bar': (x: Int) => NoneType
```

```python,checker_ignore
foo = pyimport "foo"
foo.bar! 1
```

Identifiers that are also valid in Erg do not need to be enclosed in ''.

Furthermore, literal identifiers can contain both symbols and spaces, so strings that cannot normally be used as identifiers can be used as identifiers.

```python
'∂/∂t' y = y + 1

'test 1: pass x to y'() =
    assert '∂/∂t'(1) == 2
'test 1: pass x to y'()
```

<p align='center'>
    <a href='./21_visibility.md'>Previous</a> | <a href='./23_lambda.md'>Next</a>
</p>
