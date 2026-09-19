# Hint

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/compiler/TODO_hint.md%26commit_hash%3Dd15cbbf7b33df0f78a575cff9679d84c36ea3ab1)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/compiler/TODO_hint.md&commit_hash=d15cbbf7b33df0f78a575cff9679d84c36ea3ab1)

* `x is not defined` (xは`Del`で削除された) => `hint: deleted in line X` (実装済み: `cannot access deleted variable x (deleted at line 2)`)
* パッチメソッドの重複 (実装済み): `Int`の2つのパッチがどちらも`foo`を定義しているとき`1.foo()`はエラー「`Int`の`foo`は曖昧です: パッチP1, P2がいずれも定義しています」となり、ヒント「パッチを指定して呼び出してください: `P1.foo(...)`, `P2.foo(...)`」が付く。`P1.foo(1)`は`P1`のメソッドを呼ぶ。部分型のパッチ(`Patch Nat`)はその上位型のパッチ(`Patch Int`)より優先される。`Del`でパッチメソッドを消すことはできない(未実装)。
