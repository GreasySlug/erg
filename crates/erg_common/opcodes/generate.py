#!/usr/bin/env python3
"""Writes the opcode tables of `erg_common` from what CPython itself says.

    python3.16 crates/erg_common/opcodes/generate.py           # write
    python3.16 crates/erg_common/opcodes/generate.py --check   # fail if anything is stale

Two steps, both done on every run:

1. The interpreter running this writes its own table to `3.NN.txt` beside this file:
   every instruction's number, how many inline cache entries follow it, whether it
   jumps and what it does to the depth of the stack, and the magic number of `.pyc`
   files.
2. `../opcode_table.rs` is written from every `3.*.txt` here, so no other version
   has to be installed.

Neither file is edited by hand. `--check` writes nothing and says what would change;
CI runs it with each supported version, which is how a table that no longer matches
its interpreter (a pre-release that moved on, say) is noticed.
"""

import dis
import importlib.util
import opcode
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
RUST = HERE.parent / "opcode_table.rs"
ME = "crates/erg_common/opcodes/generate.py"


# What an instruction does to the depth of the stack, as a function of its argument
# `n`. `dis.stack_effect` only answers for one argument at a time, so the answers for
# these are matched against the few forms there are.
SAMPLES = [*range(20), 255, 256, 257, 258, 511, 512, 513]
FORMS = {
    "": lambda n: 0,  # the same for every argument
    "n": lambda n: n,
    "(n&1)": lambda n: n & 1,
    "bits(n&15)": lambda n: bin(n & 15).count("1"),
}


def stack_effect(code: int, jump: bool):
    """`+1`, `-1-1n`, `+0+1(n&1)`...; None if `dis` does not say or no form fits."""
    if hasattr(opcode, "hasarg"):
        takes_arg = code in opcode.hasarg
    else:
        takes_arg = code >= opcode.HAVE_ARGUMENT
    if not takes_arg:
        try:
            return f"{dis.stack_effect(code, None, jump=jump):+d}"
        except ValueError:
            pass  # `dis` wants an argument all the same
    seen = {}
    for n in SAMPLES:
        try:
            seen[n] = dis.stack_effect(code, n, jump=jump)
        except ValueError:
            pass  # not an argument of this instruction
    if len(seen) < 3:
        return None
    for form, of in FORMS.items():
        n0, e0 = next(iter(seen.items()))
        # the two unknowns of `base + per * of(n)`, from the first samples that tell them apart
        pairs = [(n, e) for n, e in seen.items() if of(n) != of(n0)]
        per = 0 if not pairs else (pairs[0][1] - e0) // (of(pairs[0][0]) - of(n0))
        base = e0 - per * of(n0)
        if all(base + per * of(n) == e for n, e in seen.items()):
            if per == 0:
                return f"{base:+d}"
            if form:
                return f"{base:+d}{per:+d}{form}"
    return None


def this_version() -> str:
    """The table of the interpreter running this, as the text of its `3.NN.txt`."""
    caches = opcode._inline_cache_entries
    if hasattr(caches, "items"):  # 3.13+: by name
        caches = {name: n for name, n in caches.items()}
    else:  # by number
        caches = {opcode.opname[i]: n for i, n in enumerate(caches)}
    jumps = set(opcode.hasjrel) | set(opcode.hasjabs) | set(getattr(opcode, "hasjump", ()))
    magic = int.from_bytes(importlib.util.MAGIC_NUMBER[:2], "little")
    lines = [
        f"# CPython {sys.version_info.major}.{sys.version_info.minor}, written by {ME}. Do not edit.",
        "# op <name> <number> [cache=<entries>] [jump] [stack=<effect>] [taken=<effect>]",
        "# stack: what it adds to the depth of the stack, by its argument n;",
        "# taken: the same when it jumps. Absent: `dis.stack_effect` does not say.",
        f"magic {magic}",
    ]
    # 256 and above are pseudo-instructions, which only CPython's compiler sees
    ops = sorted((code, name) for name, code in opcode.opmap.items() if code < 256)
    for code, name in ops:
        line = f"op {name} {code}"
        if caches.get(name):
            line += f" cache={caches[name]}"
        if code in jumps:
            line += " jump"
        effect = stack_effect(code, False)
        if effect is not None:
            line += f" stack={effect}"
        taken = stack_effect(code, True) if code in jumps else None
        if taken is not None:
            line += f" taken={taken}"
        lines.append(line)
    return "\n".join(lines) + "\n"


def parse(text: str):
    magic = None
    ops = []
    for line in text.splitlines():
        if not line or line.startswith("#"):
            continue
        words = line.split()
        if words[0] == "magic":
            magic = int(words[1])
        elif words[0] == "op":
            cache = 0
            jump = False
            stack = taken = None
            for word in words[3:]:
                if word == "jump":
                    jump = True
                elif word.startswith("cache="):
                    cache = int(word[len("cache="):])
                elif word.startswith("stack="):
                    stack = word[len("stack="):]
                elif word.startswith("taken="):
                    taken = word[len("taken="):]
                else:
                    raise ValueError(line)
            if not jump:
                taken = stack
            ops.append((words[1], int(words[2]), cache, jump, stack, taken))
        else:
            raise ValueError(line)
    return magic, ops


RUST_FORMS = {"": "Fixed", "n": "PerArg", "(n&1)": "LowBit", "bits(n&15)": "Flags"}


def rust_effect(effect) -> str:
    if effect is None:
        return "S::Unknown"
    base, per, form = re.fullmatch(r"([+-]\d+)(?:([+-]\d+)(.+))?", effect).groups()
    if per is None:
        return f"S::Fixed({int(base)})"
    return f"S::{RUST_FORMS[form]}({int(base)}, {int(per)})"


def rust(tables: dict) -> str:
    """`tables`: minor version -> text of its `3.NN.txt`."""
    parsed = {minor: parse(text) for minor, text in sorted(tables.items())}
    names = sorted({op[0] for _, ops in parsed.values() for op in ops})
    out = [
        f"//! Generated by `{ME}` from the `3.*.txt` beside it,",
        "//! which the versions of CPython wrote themselves. Do not edit: run the script.",
        "",
        "#![allow(non_camel_case_types)]",
        "",
        "use crate::opcode_set::{OpcodeTable, StackEffect as S};",
        "",
        "/// An instruction of any supported version of CPython, by name. Its number in",
        "/// a version, if that version has it, is [`OpcodeTable::code`].",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]",
        "pub enum Op {",
    ]
    out += [f"    {name}," for name in names]
    out += [
        "}",
        "",
        "impl Op {",
        f"    pub const COUNT: usize = {len(names)};",
        "}",
        "",
        "crate::impl_display_from_debug!(Op);",
    ]
    for minor, (magic, ops) in parsed.items():
        out += [
            "",
            f"/// CPython 3.{minor}: (instruction, number, inline cache entries, whether it jumps,",
            "/// what it does to the depth of the stack, the same when it jumps).",
            "#[rustfmt::skip] // an instruction a line",
            f"pub static V3{minor}: OpcodeTable = OpcodeTable::new(",
            f"    {minor},",
            f"    {magic},",
            "    &[",
        ]
        for name, code, cache, jump, stack, taken in ops:
            fields = f"Op::{name}, {code}, {cache}, {str(jump).lower()}"
            out.append(f"        ({fields}, {rust_effect(stack)}, {rust_effect(taken)}),")
        out += ["    ],", ");"]
    return "\n".join(out) + "\n"


def main() -> int:
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        print(__doc__, file=sys.stderr)
        return 2
    if sys.version_info[:2] < (3, 11):
        print(f"{ME}: Python 3.11 or later is needed", file=sys.stderr)
        return 2
    mine = HERE / f"3.{sys.version_info.minor}.txt"
    tables = {
        int(path.stem.split(".")[1]): path.read_text()
        for path in HERE.glob("3.*.txt")
        if re.fullmatch(r"3\.\d+", path.stem)
    }
    tables[sys.version_info.minor] = this_version()
    wanted = {mine: tables[sys.version_info.minor], RUST: rust(tables)}
    stale = [path for path, text in wanted.items() if not path.exists() or path.read_text() != text]
    if not check:
        for path in stale:
            path.write_text(wanted[path])
            print(f"wrote {path}")
        return 0
    for path in stale:
        print(
            f"{path} is not what Python {sys.version_info.major}.{sys.version_info.minor}"
            f" says; run this script without --check",
            file=sys.stderr,
        )
    return 1 if stale else 0


if __name__ == "__main__":
    sys.exit(main())
