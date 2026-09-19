# 错误恢复建议

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/compiler/TODO_recov_suggest.md%26commit_hash%3Dd15cbbf7b33df0f78a575cff9679d84c36ea3ab1)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/compiler/TODO_recov_suggest.md&commit_hash=d15cbbf7b33df0f78a575cff9679d84c36ea3ab1)

已实现；错误的提示会说明可能想写的内容(「您是指`...`吗?」):

* `1 or 2`, `1 and 2` => `{1, 2}`
* `U = Inherit T`(`T`是trait)=> 「`T`是trait。类不继承trait，而是实现它 (`U = Class {...}, Impl := T`)」。`U = Inherit C`(`C`是没有`@Inheritable`的类)=> 「请在`C`的定义上加上`@Inheritable`装饰器」
* `Int and Str` => 「`Int and Str`是`Never`：没有值既是`Int`又是`Str`」，`Int or Str`?
* `: [1, 2]` => `: {1, 2}`
* `: [Int, 2]` => `: [Int; 2]`(也有`[Int]` => `[Int; _]`，`[Int, Str]` => `(Int, Str)`)
* `[Int; Str]` => 「列表类型的长度必须是自然数，但`Str`是类型」: `(Int, Str)`(元组)或`{Int: Str}`(字典)
* `{x: Int}` => `{x = Int}`
* `{x = Int}!` => `{x = Int!}`(也有`[Int; 2]!` => `[Int!; 2]`)
* `x: 1` => `{1}`，`x: None` => `NoneType`
* 不可变类`C`的方法中的`ref! self` => 「请将类型改为`C!`」

不适用:

* `ref! immut_expr` => `ref! !immut_expr`?(不存在`ref!`表达式：`ref!`只标记方法签名中的`self`，即上面的条目)
