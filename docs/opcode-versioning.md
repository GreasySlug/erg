# CPython バイトコードのバージョン切り替え

Erg は複数の CPython バージョン（3.11〜3.15）向けにバイトコードを生成します。命令の番号、インラインキャッシュの数、命令の意味はバージョンごとに違うため、`codegen.rs` がバージョンを直接比較しなくて済むように、差分を次の2つに分けて持っています。

| 何が違うか | どこにあるか | 誰が書くか |
|------------|--------------|------------|
| 命令の番号、キャッシュ数、ジャンプ命令かどうか、マジックナンバー | `erg_common/opcode_table.rs`（`OpcodeTable`） | **生成物**。手で編集しない |
| 命令の意味（どの命令があるか、スタックに何を期待するか、引数の符号化） | `erg_common/opcode_set.rs`（`Features`） | 人が書く |

## 構成

### 1. 命令の表（生成物）

`crates/erg_common/opcodes/generate.py` を対象の Python で実行すると、その Python 自身の `opcode` モジュールから表を取り出します。

```sh
python3.15 crates/erg_common/opcodes/generate.py           # 書き出す
python3.15 crates/erg_common/opcodes/generate.py --check   # 古くなっていれば失敗する
```

1. 実行した Python の表を `opcodes/3.NN.txt` に書く。
2. そこにあるすべての `3.*.txt` から `opcode_table.rs` を書く。他のバージョンをインストールしておく必要はない。

`opcode_table.rs` には、全バージョンの命令名を集めた `Op` と、バージョンごとの表（`V311`〜`V315`）が入ります。CI は対応バージョンそれぞれで `--check` を実行するので、表が実際の Python と食い違えば（プレリリースで番号が変わった、手で編集した、など）そこで失敗します。

### 2. バージョン選択（`erg_common/opcode_set.rs`）

- **`OpcodeSetVersion`**: ターゲットの CPython（`V311`〜`V315`）。`from_python_version(v)` で選ぶ。
- **`table()`**: そのバージョンの `OpcodeTable`。
- **命令ごとのメソッド**（`call()`, `copy()`, `jump_backward()`, `cache_entries_call()` など）: 表を引くだけ。`opcodes!` と `cache_entries!` に1行ずつ並んでいる。そのバージョンにない命令は 0 を返す。
- **`features()`**: そのバージョンの `Features`。

### 3. 命令の意味の違い（`Features`）

差分ごとに1フィールド、バージョンごとに1定数です。各バージョンは「前のバージョン + 変わった点」として書きます。

```rust
pub const V315: Self = Self {
    iter_index: true,
    import_name_shift: 2,
    ..Self::V314
};
```

codegen は「どのバージョンか」ではなく「ターゲットが何をするか」を尋ねます。

```rust
if self.opcode_set.features().null_after_callable { ... }
```

`Features` と表が食い違っていないか（ある、と言っている命令が表にあるか）は、`opcode_set.rs` のテスト `features_agree_with_the_table` が確かめます。

## 新バージョン（例: 3.16）の追加手順

1. `python3.16 crates/erg_common/opcodes/generate.py` を実行する。`opcodes/3.16.txt` を `3.15.txt` と比べ、消えた命令、増えた命令、キャッシュ数の変化を確認する。codegen を変える必要があるのはそこ。
2. `opcode_set.rs` の `OpcodeSetVersion` に `V316` を追加し、`from_python_version()`、`table()`、`features()` に分岐を足す。
3. `Features::V316` を `Self { <変わった点>, ..Self::V315 }` として書く。既存のフィールドで表せない変更は、変更内容にちなんだ名前のフィールドを追加し、codegen と `stack_depths`（`codegen_v311.rs`）でそれを見て分岐する。
4. `PythonVersion::SUPPORTED_MINORS`（`python_util.rs`）を広げ、`opt_ver_from_magic_num()`（`serialize.rs`）にマジックナンバーの範囲を足す。
5. `tests/bytecode/find_python.sh` の `SUPPORTED` と CI のマトリクスに追加し、変わった点のテストを `tests/bytecode/` に足す。

## 注意点

- **2つの書き込み経路**: `write_opcode(CommonOpcode)` は `translate_common()` で番号を変換してから書き、`write_instr(u8)` は `opcode_set` のメソッドが返した変換済みの番号をそのまま書く。`CommonOpcode` の値は 3.11 の番号なので、3.13 以降の番号と衝突する。混ぜてはいけない。
- **番号やキャッシュ数を手で書かない**: 間違っているなら `3.NN.txt` が古い。その Python で `generate.py` を実行する。
- **codegen でバージョンを比較しない**: 違いには `Features` のフィールドとして名前を付ける。
