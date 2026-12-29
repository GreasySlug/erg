# Built-in functions

## if

`if` is a function that changes processing depending on a condition.

```python
random = import "random"

cond = random.choice! [True, False]
result: Option Int = if cond, do:
    log "True was chosen"
    1
print! result # None (or 1)
```

`random.choice!` returns a random element of a list. If it is `True`, `log "True was chosen"` is executed and `result` is `1`. Otherwise `result` is `None`.
You can also specify what to do if the condition is false; the second do block is called the else block.

```python
random = import "random"

cond = random.choice! [True, False]
result: Nat = if cond:
    do:
        log "True was chosen"
        1
    do:
        log "False was chosen"
        0
print! result # 1 (or 0)
```

If the process is a single line, you can omit indentation.

```python
random = import "random"

cond = random.choice! [True, False]
result = if cond:
    do 1
    do 0
```

## for!

You can use the procedure `for!` to write a repeating process.
There is no `break`. To leave the loop early, return from the enclosing subroutine with `<name>::return`.

```python
find!(ss: Iterable(Str), pat: Str): Option Str =
    for! ss, s =>
        if! pat in s, do!:
            find!::return s
    None

assert find!(["abc", "bcd"], "cd") == "bcd"
```

> __Note__: A function version of `for!`, `for`, is not implemented yet. In a function, use methods of iterators such as `.map` and `.filter`.

<p align='center'>
    <a href='./04_function.md'>Previous</a> | <a href='./06_operator.md'>Next</a>
</p>
