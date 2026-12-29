---
name: add-python-version
description: Add support for a new CPython version to the Erg bytecode backend (opcode tables, caches, magic number, tests). Use when a new Python 3.x has to be supported.
argument-hint: "<version>"
---

# Adding a New Python Version

Read `.claude/rules/bytecode.md` first: it has the two opcode write paths and the table of
differences between the versions. Add a column for the new version to that table when done.

1. Run `python3.NN crates/erg_common/opcodes/generate.py`. It writes `opcodes/3.NN.txt` and
   regenerates `opcode_table.rs` (numbers, cache entries, jumps, magic number). Read the diff
   of the new `.txt` against the previous version's: an instruction that is gone or new, or a
   cache size that changed, is where the code generator has to change
2. Add a variant to `OpcodeSetVersion` in `opcode_set.rs`, and its arm to `from_python_version()`,
   `table()` and `features()`; add it to `ALL` in the tests there
3. For an instruction the code generator needs and no method returns yet, add a line to
   `opcodes!` or `cache_entries!` in `opcode_set.rs`
4. Check for semantic changes (stack layout, instruction format, calling convention). Add
   `Features::VNNN` in `opcode_set.rs` as `Self { <what changed>, ..Self::V<previous> }` and
   return it from `features()`. For a change no field describes, add a field named after the
   change, set it in `V311`, and branch on it in the codegen and in `stack_depths`
   (`codegen_v311.rs`). Do not compare versions in the codegen
5. Widen `PythonVersion::SUPPORTED_MINORS` and add the magic number range to `opt_ver_from_magic_num()`
6. Add the version to `SUPPORTED` in `tests/bytecode/find_python.sh`, and tests of what changed to
   `tests/bytecode/` (every version runs all of them)

**Common pitfalls when adding versions:**

- `edit_code()` with raw `CommonOpcode::X as usize` bypasses translation — use `translate_common()` first (3.13+)
- New opcodes before conditional jumps (e.g., `TO_BOOL` in 3.13+) affect ALL jump offset calculations
- FOR_ITER jump target must account for new post-loop opcodes (e.g., `POP_ITER` in 3.14)
