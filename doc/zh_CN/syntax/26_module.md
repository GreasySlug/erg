# 模块

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/syntax/26_module.md%26commit_hash%3D829b0d11b652354c580038e8fb8036da62fe1d4a)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/syntax/26_module.md&commit_hash=829b0d11b652354c580038e8fb8036da62fe1d4a)


Erg允许您将文件本身视为单个记录(Record)。这称为模块

```python,checker_ignore
# foo.er
.i = 1
```

```python
# 定义 foo 模块与定义这条记录几乎相同
foo = {.i = 1}
```

```python: bar.er
# bar.er
foo = import "foo"
print! foo # <module 'foo'>
assert foo.i == 1
```

由于模块类型也是记录类型，因此可以进行解构赋值

```python
# 和 {sin; cos; ...} = import "math" 一样
{sin; cos} = import "math"
```

## 模块可见性

目录和文件都可以是模块
但是，在默认情况下，Erg不将目录识别为Erg模块。要让它被识别，创建一个名为`__init__.er`的文件
`__init__.er`类似于Python中的`__init__.py`

```console
└─┬ bar
  └─ __init__.er
```

现在`bar`目录被识别为一个模块。如果`bar`中的唯一文件是`__init__.er`，则目录结构没有多大意义，但如果您想将多个模块捆绑到一个模块中，它会很有用。例如: 
```console
└─┬ bar
  ├─ __init__.er
  ├─ baz.er
  └─┬ qux
    └─ __init__.er
```

在`bar`目录之外，您可以像下面这样使用

```python
bar = import "bar"
bar.baz.p!()
bar.qux.p!()
```

`__init__.er`不仅仅是一个将目录作为模块的标记，它还控制模块的可见性

```python
# __init__.er
# `. /` 指向当前目录。可以省略
.baz = import "./baz"
qux = import "./qux"
.f x =
    .baz.f ...
.g x =
    qux.f ...
```

当你从外部导入 `bar` 模块时，`baz` 模块可以访问，但 `qux` 模块不能。

## 循环依赖

Erg 允许您定义模块之间的循环依赖关系。

```python
# foo.er
bar = import "bar"

.f x = x
print! bar.g 1
```

```python
# bar.er
foo = import "foo"

.g x = foo.f x
```

在函数中可以使用另一个模块定义的内容。在函数之外，只能使用另一个模块在导入语句之前定义的内容，因为其余内容在求值时尚未定义。
在函数之外调用的函数所使用的内容也是如此。
通过调用本模块的函数来定义的变量必须标注类型。

```python
# foo.er
.x = 1
bar = import "bar"

.f n: Int = n + 1
.y: Int = .f(2)
print! bar.sum()
```

```python,compile_fail
# bar.er
foo = import "foo"

.sum() = foo.x + foo.y # OK
.a = foo.x # OK
.b = foo.f 1 # NameError: 在定义f的模块导入完成之前，不能引用f
```

此外，作为入口点的 Erg 模块（即 `__name__ == "__main__"` 的模块）不能成为循环引用的主题

<p align='center'>
     <a href='./25_closure.md'>上一页</a> | <a href='./27_object_system.md'>下一页</a>
</p>

