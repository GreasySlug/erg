# PythonからErgへの移行に関してのTips

[![badge](https://img.shields.io/endpoint.svg?url=https%3A%2F%2Fgezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com%2Fdefault%2Fsource_up_to_date%3Fowner%3Derg-lang%26repos%3Derg%26ref%3Dmain%26path%3Ddoc/EN/migration_from_py.md%26commit_hash%3Da02418795ec1f9d98759c9d8d54ab74f84aae528)](https://gezf7g7pd5.execute-api.ap-northeast-1.amazonaws.com/default/source_up_to_date?owner=erg-lang&repos=erg&ref=main&path=doc/EN/migration_from_py.md&commit_hash=a02418795ec1f9d98759c9d8d54ab74f84aae528)

## 文字列をint等に変換したい

`Str`クラスの`parse`メソッドを使用してください。これは`Result`型を返します。

```python
s: str
i: int = int(s)
```

```python
s: Str
res: Result(Int, IntParseError) = s.parse Int
i: Int = res.unwrap()
f: Result(Float, FloatParseError) = s.parse Float
```

`try_from`メソッドも使えます。

```python
s: Str
i: Int = Int.try_from(s).unwrap()
f: Float = Float.try_from(s).unwrap()
```

## Pythonのキーワードが「定義されていません」と言われる

`def`, `return`, `class`, `lambda`, `while`, `for`, `else`, `pass`, `+=`などはErgにありません。それぞれ、代わりに何を書くかをコンパイラが案内します。一覧は[Pythonから来た人へ](./compiler/errors.md#pythonから来た人へ)にあります。
