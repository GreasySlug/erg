# 提示

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/compiler/TODO_hint.md%26commit_hash%3Dd15cbbf7b33df0f78a575cff9679d84c36ea3ab1)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/compiler/TODO_hint.md&commit_hash=d15cbbf7b33df0f78a575cff9679d84c36ea3ab1)

* `x 未定义`(x 已被`Del` 删除)=> `提示: 在第 X 行删除`(已实现: `cannot access deleted variable x (deleted at line 2)`)
* 补丁方法重复(已实现): 当`Int`的两个补丁都定义了`foo`时，`1.foo()`是错误「`Int`的`foo`有歧义：补丁P1, P2都定义了它」，并附提示「请通过补丁调用: `P1.foo(...)`, `P2.foo(...)`」。`P1.foo(1)`调用`P1`的方法。子类型的补丁(`Patch Nat`)优先于其父类型的补丁(`Patch Int`)。`Del`不能删除补丁方法(未实现)。
