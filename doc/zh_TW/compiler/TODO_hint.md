# 提示

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/compiler/TODO_hint.md%26commit_hash%3Dd15cbbf7b33df0f78a575cff9679d84c36ea3ab1)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/compiler/TODO_hint.md&commit_hash=d15cbbf7b33df0f78a575cff9679d84c36ea3ab1)

* `x 未定義`(x 已被`Del` 刪除)=> `提示: 在第 X 行刪除`(已實現: `cannot access deleted variable x (deleted at line 2)`)
* 補丁方法重復(已實現): 當`Int`的兩個補丁都定義了`foo`時，`1.foo()`是錯誤「`Int`的`foo`有歧義：補丁P1, P2都定義了它」，並附提示「請透過補丁呼叫: `P1.foo(...)`, `P2.foo(...)`」。`P1.foo(1)`呼叫`P1`的方法。子類型的補丁(`Patch Nat`)優先於其父類型的補丁(`Patch Int`)。`Del`不能刪除補丁方法(未實現)。
