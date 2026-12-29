---
paths:
  - "crates/erg_common/opcode*.rs"
  - "crates/erg_common/opcodes/**"
  - "crates/erg_common/serialize.rs"
  - "crates/erg_common/python_util.rs"
  - "crates/erg_compiler/codegen*.rs"
  - "crates/erg_compiler/ty/codeobj.rs"
  - "tests/bytecode/**"
---

# Python bytecode versioning

To add a Python version, follow the `add-python-version` skill.

The codegen targets multiple Python bytecode versions (3.11–3.15). Version-specific logic is split across:

## Key Files

| File | Role |
| ---- | ---- |
| `crates/erg_common/opcodes/generate.py` | Asks the interpreter running it for its instructions; writes `opcodes/3.NN.txt` and `opcode_table.rs` |
| `crates/erg_common/opcode_table.rs` | **Generated, never edited**: `Op` (every instruction name) and a table per version (number, cache entries, jump, stack effect) |
| `crates/erg_common/opcode.rs` | `CompareOp`, `BinOpCode`: arguments of instructions |
| `crates/erg_common/opcode_set.rs` | `OpcodeSetVersion` — the target: `code(op)`, `cache_entries(op)`, and the few instructions that go by another name in some versions (`pop_jump_if_false()`) |
| `crates/erg_common/opcode_set.rs` | `Features` — what each version changed in the meaning of the instructions, one constant per version; written by hand |
| `crates/erg_compiler/codegen.rs` | Main codegen — says which instruction (`Op::*`), with which argument, jumping to which label |
| `crates/erg_compiler/codegen_asm.rs` | The assembler under it: `emit_op`, `emit_jump`/`bind`. The only place that writes bytes: numbers, EXTENDED_ARG, inline caches, jump distances |
| `crates/erg_common/serialize.rs` | Magic number, .pyc header format |

## How an instruction is written

Every version numbers its instructions differently (3.13 renumbered all of them) and gives
them different inline caches, so the codegen holds neither. It says which instruction, with
which argument, and for a jump, to which label; `codegen_asm.rs` writes the bytes.

```rust
self.emit_op(Op::LOAD_CONST, idx);          // number, argument (EXTENDED_ARG if large), cache

let end = self.new_label();                 // a jump goes to a label, never a distance
self.emit_jump(self.opcode_set.pop_jump_if_false(), end);
/* ... */
self.bind(end);

let top = self.label_here();                // for a jump back
/* ... */
self.emit_jump(Op::JUMP_BACKWARD, top);

let instr: Op = self.select_load_instr(kind, acc);    // kept and compared as an `Op`
if instr == Op::LOAD_ATTR { ... }
```

- `emit_op` and `emit_jump` crash on an instruction the target does not have. That is a bug
  of the caller: it has to branch on a field of `Features` first.
- Never write a cache (`[0; n]`) or work out a distance from `lasti()`: both depend on the
  version, and `codegen_asm.rs` takes them from the generated table. A new cache entry on an
  instruction, or a new instruction between a jump and its target, needs no change.
- `emit_jump` always writes an `EXTENDED_ARG` before the jump, for a 16-bit argument;
  `emit_short_jump` does not, for a jump over code known to be short.
- To read the code back (patching, peepholes), compare bytes with `self.byte(Op::X)`, or turn
  a byte into its `Op` with `opcode_set.table().op(byte)`. Never with a literal.
- The stack depth is still the caller's to count as it emits (`stack_inc`/`stack_dec`), for
  `co_stacksize` and its own decisions. The exact depth the exception table needs is worked
  out afterwards from the code (`stack_depths`), with the stack effect CPython gives for each
  instruction: no instruction is listed there by hand.
- In a debug build `codegen_asm.rs` follows the depth with the same stack effects (`Depth`)
  and crashes when the count is wrong: the count may be ahead of the stack (it is often
  raised for several instructions at once), never behind it; every way to a label has to
  arrive with the same depth; `co_stacksize` has to hold the deepest point. "N on the stack,
  M counted" therefore means a missing `stack_inc`, or a `stack_dec` before the instruction
  that pops instead of after it.
- Code is taken back only through `codegen_asm.rs` too (`take_back_pop_top`), so that the
  depth it follows stays true.

## Never branch on the version in the codegen

The codegen asks what the target does, not which version it is:

```rust
if self.opcode_set.features().null_after_callable { ... }  // not `is_3_13_plus()`
```

`Features` (opcode_set.rs) has one field per difference and one constant per version, each
written as the previous version plus its changes. A difference that no field describes gets a
new field, named after what changed. Nothing compares versions: numbers and cache sizes come
from the generated table, and a test (`features_agree_with_the_table`) checks `Features`
against it.

`features_agree_with_the_stack_effects` does the same for what an instruction pushes and pops:
a field such as `iter_index` cannot say other than what `dis.stack_effect` said.

A number or a cache size is never typed in: if one is wrong, the `3.NN.txt` is stale (run
`generate.py` with that Python; CI runs it with `--check`).

## Version-Specific Differences Summary

The differences in meaning below are the fields of `Features`; the numbers and cache sizes are
in the generated table and listed here only to explain it.

| Change | 3.11 | 3.12 | 3.13 | 3.14 | 3.15 |
| ------ | ---- | ---- | ---- | ---- | ---- |
| PRECALL | yes | removed | removed | removed | removed |
| LOAD_METHOD | separate opcode | merged into LOAD_ATTR | pseudo-op (=LOAD_ATTR) | pseudo-op | pseudo-op |
| LOAD_CLOSURE | separate opcode | separate opcode | pseudo-op (=LOAD_FAST) | pseudo-op | pseudo-op |
| KW_NAMES | yes | yes | removed → CALL_KW | removed | removed |
| COMPARE_OP arg | raw cmp | `(cmp<<4)\|mask` | `(cmp<<5)\|mask` | `(cmp<<5)\|mask` | `(cmp<<5)\|mask` |
| Opcode numbering | classic | classic | **completely renumbered** | renumbered (shifted from 3.13) | renumbered (shifted from 3.14) |
| PUSH_NULL order | before callable | before callable | **after callable** | after callable | after callable |
| TO_BOOL before conditional jumps | no | no | **required (3 CACHE)** | required (3 CACHE) | required (3 CACHE) |
| POP_JUMP_IF_FALSE cache | 0 | 0 | 1 | 1 | 1 |
| JUMP_BACKWARD cache | 0 | 0 | 1 | 1 | 1 |
| BINARY_OP cache | 1 | 1 | 1 | **5** | 5 |
| BINARY_SUBSCR | yes | yes | yes | **removed → BINARY_OP 26** | removed |
| MAKE_FUNCTION | flags arg | flags arg | **no arg → SET_FUNCTION_ATTRIBUTE** | no arg → SET_FUNCTION_ATTRIBUTE | no arg → SET_FUNCTION_ATTRIBUTE |
| FOR_ITER exhaustion | — | END_FOR (pops 2) | **END_FOR (pops 1) + POP_TOP** | END_FOR (pops 1) + POP_ITER | END_FOR (pops 1) + POP_ITER (**pops 2**) |
| LOAD_ASSERTION_ERROR | yes | yes | yes | **removed → LOAD_COMMON_CONSTANT** | removed |
| GET_ITER pushes | iterator | iterator | iterator | iterator | **iterator + index** |
| IMPORT_NAME arg | namei | namei | namei | namei | **`namei<<2`** |
| GET_ITER / RESUME / CALL_FUNCTION_EX cache | 0 | 0 | 0 | 0 | **1** |

## Bytecode Test Suites

```bash
# Run the same programs with every supported Python installed, or with those given
bash tests/bytecode/run_tests.sh [version or python_path]...

# Compare Erg vs CPython bytecode
bash tests/bytecode/compare_bytecode.sh <version or python_path> [test_name]
```
