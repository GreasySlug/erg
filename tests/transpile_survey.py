"""Run every .er through both backends and classify the transpiler's failures.

Works on scratch copies of tests/should_ok and examples so no .py/.pyc litter
lands in the worktree: one copy per worker, cleaned after each program. What is
left of one program would be imported by the next (`decimal.py`, written for
`decimal.er`, hides Python's `decimal`). Output: summary.tsv (one row per file) + details/<name>.txt

    python3 tests/transpile_survey.py <worktree> <outdir> [python]
"""
import os, queue, shutil, subprocess, sys, re
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

MARKER = "<<<erg_transpile_survey>>>"
# resolved: every program is run with its own directory as the working directory, so a
# relative worktree (`.`, as the docs give it) would name no executable from there
WT = Path(sys.argv[1]).resolve(); OUT = Path(sys.argv[2]).resolve(); ERG = WT / "target/debug/erg"
# The generated .py has to run under the interpreter `erg` compiled the bytecode
# with, or the two backends are not being compared. Defaults to the one running
# this script (inside a venv that is the venv's, which is what erg picks too).
PY = sys.argv[3] if len(sys.argv) > 3 else sys.executable
# the library of this worktree, not the one the last build of any worktree left in ~/.erg
ENV = {"ERG_PATH": str(WT / "crates/erg_compiler"), **os.environ}
JOBS = min(6, os.cpu_count() or 1)
OUT.mkdir(parents=True, exist_ok=True); shutil.rmtree(OUT / "details", ignore_errors=True); (OUT / "details").mkdir()
SCRATCH = OUT / "src"
if SCRATCH.exists(): shutil.rmtree(SCRATCH)
SCRATCH.mkdir()
for d in ("tests/should_ok", "examples"):
    shutil.copytree(WT / d, SCRATCH / d, ignore=shutil.ignore_patterns("*.pyc", "__pycache__"))
    for er in (SCRATCH / d).glob("*.er"):
        if er.name.endswith(".d.er"): continue
        er.write_text(f'print! "{MARKER}"\n' + er.read_text())

def after_marker(out):
    out = out.split(MARKER, 1)[1].lstrip("\n") if MARKER in out else out
    # no two runs agree on the address in an object's default `repr`
    return re.sub(r"\b0x[0-9a-f]{6,}", "0x...", out)

def run(args, cwd):
    try:
        p = subprocess.run(args, cwd=cwd, capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL, env=ENV)
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        return -999, "", "TIMEOUT"

def py_error_kind(stderr):
    lines = [l for l in stderr.strip().splitlines() if l.strip()]
    if not lines: return "unknown"
    last = lines[-1]
    m = re.match(r"^(\w+(?:Error|Exception|Warning|Interrupt|Exit))(?::\s*(.*))?", last)
    if m: return f"{m.group(1)}: {(m.group(2) or '')[:80]}"
    return last[:100]

def transpile_error_kind(out):
    text = out.strip()
    # erg's error output: "Error[#NNNN]: ..." followed by message lines; also panics
    if "panicked at" in text:
        m = re.search(r"panicked at ([^\n]*)\n([^\n]*)", text)
        return "PANIC " + ((m.group(1) + " :: " + m.group(2)) if m else text[:100])
    m = re.search(r"Error\[#(\d+)\][^\n]*\n(?:.*\n)*?([^\n]*(?:not (?:yet )?(?:implemented|supported)|unsupported|cannot|unimplemented)[^\n]*)", text, re.I)
    if m: return f"E{m.group(1)} {m.group(2).strip()[:100]}"
    m = re.search(r"Error\[#(\d+)\]", text)
    if m:
        # take the first non-empty line after the code line
        after = text[m.end():].split("\n")
        msg = next((l.strip() for l in after[1:] if l.strip() and not l.strip().startswith(("|", "-", "^"))), "")
        return f"E{m.group(1)} {re.sub(chr(27)+r'\[[0-9;]*m', '', msg)[:100]}"
    return text.splitlines()[-1][:100] if text else "unknown"

def survey(scratch, f):
    name = f"{f.parent.name}/{f.stem}"
    rel = str(f)
    detail = OUT / "details" / (name.replace("/", "_") + ".txt")
    bc_rc, bc_out, bc_err = run([str(ERG), rel], scratch)
    if bc_rc != 0:
        detail.write_text(bc_out + bc_err)
        return name, "BC_FAIL", (bc_err.strip().splitlines() or ["?"])[-1][:100]
    tr_rc, tr_out, tr_err = run([str(ERG), "--mode", "transpile", rel], scratch)
    py = (scratch / f).with_suffix(".py")
    if tr_rc != 0 or not py.exists():
        detail.write_text(tr_out + tr_err)
        return name, "TRANSPILE_FAIL", transpile_error_kind(tr_out + tr_err)
    py_rc, py_out, py_err = run([PY, str(f.with_suffix(".py"))], scratch)
    if py_rc != 0:
        detail.write_text(py_out + "\n--- stderr ---\n" + py_err + "\n--- py ---\n" + py.read_text())
        return name, "PY_ERROR", py_error_kind(py_err)
    bc, tr = after_marker(bc_out), after_marker(py_out)
    if bc != tr:
        detail.write_text("--- bytecode ---\n" + bc_out + "\n--- transpiled ---\n" + py_out + "\n--- py ---\n" + py.read_text())
        return name, "MISMATCH", f"bc={bc.strip()[:40]!r} py={tr.strip()[:40]!r}"
    return name, "OK", ""

def clean(scratch):
    """Removes what the last program left, and restores what it changed."""
    for path in scratch.rglob("*"):
        if path.is_file() and not (SCRATCH / path.relative_to(scratch)).exists():
            path.unlink()
    shutil.copytree(SCRATCH, scratch, dirs_exist_ok=True)

copies = queue.Queue()
for i in range(JOBS):
    copy = OUT / f"src{i}"
    if copy.exists(): shutil.rmtree(copy)
    shutil.copytree(SCRATCH, copy)
    copies.put(copy)

def work(f):
    scratch = copies.get()
    try:
        row = survey(scratch, f)
    finally:
        clean(scratch)
        copies.put(scratch)
    print(f"{row[1]:15} {row[0]}", flush=True)
    return row

files = [f.relative_to(SCRATCH) for d in ("tests/should_ok", "examples") for f in sorted((SCRATCH / d).glob("*.er"))]
with ThreadPoolExecutor(JOBS) as pool:
    rows = list(pool.map(work, files))

with open(OUT / "summary.tsv", "w") as fh:
    for r in rows: fh.write("\t".join(r) + "\n")
from collections import Counter
print("\n=== totals ===")
for k, v in Counter(r[1] for r in rows).most_common(): print(f"{v:4} {k}")
