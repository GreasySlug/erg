# Pipeline operator

Pipeline operators are used like this:

```python
f(x: Int) = x + 1
g(x: Int) = x * 2
h(x: Int, y: Int) = x * y

x = 3
y = 4
assert f(g(x)) == (x |> g() |> f())
assert f(h(x, y)) == (x |> h(y) |> f())
```

In other words, the order `Callable(object)` can be changed to `object |> Callable()`.
The pipeline operator can also be used on methods. For methods, `object.method(args)` changes to `object |>.method(args)`.
It looks like just more `|>`, but since the bond strength is low, you may be able to reduce the amount of `()`.

```python
-1..1 |>.iter() |>.to_list() |> print!() # [-1, 0, 1]

1+1*2 |>.times! do! print!("a", end := "") # aaa

evens = 1..100 |>.iter() |>.filter(i -> i % 2 == 0) |>.to_list()
# When implemented without the pipeline operator,
_evens = (1..100).iter().filter(i -> i % 2 == 0).to_list()
# or
__evens = (1..100) \
    .iter() \
    .filter(i -> i % 2 == 0) \
    .to_list()
assert evens == _evens and evens == __evens
```

<p align='center'>
    <a href='./32_error_handling.md'>Previous</a> | <a href='./34_integration_with_Python.md'>Next</a>
</p>
