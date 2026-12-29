//! Differential test for the transpiler backend.
//!
//! `erg file.er` runs a program through the bytecode backend; `erg --mode
//! transpile file.er` writes a Python script that has to do the same thing.
//! Nothing else checks that the two agree: the transpiler's only tests are
//! one-line stdout comparisons through the embedding API, and CI never runs
//! it at all. Each case below is run both ways and the outputs compared.

use std::env::temp_dir;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use erg_common::python_util::_opt_which_python;

/// The interpreter the compiler itself resolves (a `.venv`, conda, pyenv, ...).
/// A fixed `python3` is a different version from the build-time one wherever a
/// virtualenv is active, and does not exist at all on Windows.
fn python_command() -> &'static str {
    static PYTHON: OnceLock<String> = OnceLock::new();
    PYTHON.get_or_init(|| _opt_which_python().expect("no Python interpreter found"))
}

/// Printed before the program's own output: the compiler writes its warnings
/// to stdout too, and only what the program prints is being compared.
const MARKER: &str = "<<<erg_transpile_diff>>>";

/// Programs whose two backends must print the same thing.
const CASES: &[(&str, &str)] = &[
    // `case N:` of Python would bind `N`
    (
        "const_pattern",
        "\
N = 3
.M = 4
f(x: Int) = match x:
    N -> \"n\"
    M -> \"m\"
    _ -> \"other\"
print! f(3), f(4), f(5)
S = \"a\"
g(x: Str) = match x:
    (_: {S}) -> 1
    _ -> 2
print! g(\"a\"), g(\"b\")
",
    ),
    (
        "tuple_ord",
        "\
sys = pyimport \"sys\"
print!((1, 2) < (1, 3), (1, \"b\") < (1, \"a\"), (1, 2) < (1, 2, 3), (1, 2) >= (1, 2))
print! sys.version_info >= (3, 11), max([(2, \"a\"), (1, \"b\")])
f x, y = (x, 1) < (y, 2)
print! f(1, 1), f(2, 1)
",
    ),
    // a builtin cell moved into a wider type is converted (`!1` is a `NatMut`)
    (
        "moved_mutable",
        "\
neg!(x: Int!, y: Int! := !3) =
    x.set! -1
    y.dec! 9
    print! x, y
neg!(!1)
neg!(y := !1, x := !True)
first!(xs: [Int!; 2]) =
    xs[0].set! -3
    print! xs[0]
first! [!1, !2]
cast!() =
    y = !1
    y as Int!
z = cast!()
z.set! -4
print! z
",
    ),
    // and so is one that is returned
    (
        "returned_mutable",
        "\
widen(n: Nat!): Int! = n
w = widen !1
w.set! -3
print! w
arm(i: Int, n: Nat!): Int! =
    match i:
        0 -> n
        _ -> !2
w2 = arm 1, !1
w2.set! -3
print! w2
",
    ),
    // `assert` and `del` are statements in Python
    (
        "assert_as_value",
        "\
last!(x: Int) =
    print! x
    assert x > 0
print! last!(1)
branch!(x: Int) =
    if! x > 0:
        do!:
            print! \"pos\"
            assert x > 0, \"msg\"
        do! assert x <= 0
branch! 1
branch! -1
is_one = x -> assert x == 1
is_one 1
print! assert(1 == 1)
del!() =
    a = !1
    print! a
    Del a
del!()
",
    ),
    (
        "pyimport_builtin",
        "\
gc = pyimport \"gc\"
print! gc.isenabled!()
",
    ),
    (
        "loop_as_value",
        "\
show!(xs: [Int; _]) =
    for! xs, x =>
        print! x
show! [1, 2]
count!() =
    i = !0
    while! do! i < 2, do!:
        i.inc!()
    print! i
    while! do! i < 4, do!:
        i.inc!()
count!()
if! True, do! for! [3], x => print! x
each!(f!: Int => NoneType) = f! 4
each! i =>
    for! [i], x =>
        print! x
",
    ),
    (
        "string_escapes",
        "\
print! \"a\\\\b\", \"q\\\"x\", \"t\\tn\", \"\\{1}\\\"z\"
f x: Str =
    match x:
        \"a\\\"b\" -> 1
        _ -> 2
print! f \"a\\\"b\"
",
    ),
    (
        "destructured_params",
        "\
add([a, b]) = a + b
print! add([1, 2])
fst = ((a, b),) -> a
print! fst((1, 2))
rec!({x; y}) = print! x, y
rec! {.x = 1; .y = 2}
",
    ),
    (
        "match_patterns",
        "\
ty(x: Int or Str) =
    match x:
        (i: Int) -> \"int\"
        (_: Str) -> \"str\"
print! ty(1), ty(\"a\")
range(x: Int) =
    match x:
        (_: {1, 2}) -> \"one or two\"
        (n: 3..5) -> \"three to five\"
        _ -> \"other\"
print! range(1), range(4), range(9)
name 0 = \"zero\"
name(n: Int) = str n
print! name(0), name(7)
match! {.x = 1; .y = 2}:
    {x; y} => print! x, y
priv x: Obj =
    match x:
        (s: Str) -> s + \"a\"
        {foo; bar} -> foo + bar
        a -> a
print! priv(\"a\"), priv({foo = \"a\"; bar = \"b\"}), priv(1)
for! 1..<16, i =>
    match [i % 3, i % 5]:
        [0, 0] => print! \"FizzBuzz\"
        [0, _] => print! \"Fizz\"
        [_, 0] => print! \"Buzz\"
        [_, _] => print! i
",
    ),
    (
        "branch_is_a_subroutine",
        "\
one() = 1
two() = 2
print! if(True, one), if(False, one, two), if(False, one)
print! if(False, do 3, two)
",
    ),
    (
        "record_field_names",
        "\
r = {.a = 1; b = 2}
print! r.a, r
C = Class {x = Int; .y = Int}
C.
    sum self = self::x + self.y
print! C.new({x = 1; .y = 2}).sum()
",
    ),
    (
        "patch_doc_comment",
        "\
P = Patch Int
P.
    '''doc'''
    foo self = self + 1
print! 1.foo()
",
    ),
    (
        "early_return",
        "\
f(x: Int): Int =
    y: Int = if x > 0:
        do:
            f::return 100
        do:
            2
    y + 1
print! f(1), f(-1)
g(x: Int): Int =
    match x:
        0 -> 10
        (n: 1..3) ->
            if n == 2, do:
                g::return 20
            30
        _ -> 40
print! g(0), g(1), g(2), g(3), g(9)
h!(xs: [Int; _]): Int =
    for! xs, x =>
        if! x > 2, do!:
            h!::return x
    -1
print! h!([1, 2, 3, 4]), h!([1])
k2(x: Obj): Int = 1
k(x: Int): Int =
    a = 1 + k2(if x == 1, do(k::return 7), do 2)
    a
print! k(1), k(2)
l = (x: Int) ->
    y = x + 1
    y
print! l(1)
w!(x: Int): Int =
    i = !0
    while! do! i < 10, do!:
        i.inc!()
        if! i == x, do!:
            w!::return x * 2
    0
print! w!(3), w!(30)
b(x: Bool): Bool =
    c = x and (if x, do(b::return False), do True)
    c
print! b(True), b(False)
rec(x: Int): {.v = Int} =
    r = {.v = if(x == 1, do(rec::return {.v = 5}), do 6)}
    r
print! rec(1).v, rec(2).v
",
    ),
    (
        "early_return_nested",
        "\
f!(xs: [Int; _]): Int =
    i = !0
    while! do!(i < 5), do!:
        for! xs, x =>
            match! x:
                3 => f!::return i.copy()
                _ => print! x
        i.inc!()
    99
print! f!([1, 3]), f!([1])
g(x: Int or Str): Str =
    match x:
        (n: Int) ->
            if n > 5, do:
                g::return \"big\"
            \"int\"
        (s: Str) -> s
print! g(1), g(9), g(\"a\")
C! = Class {.n = Int!}
C!.
    step! ref! self, k: Int =
        if! k == 0, do!:
            C!.step!::return None
        self.n.inc!()
c = C!.new {.n = !1}
c.step! 0
c.step! 1
print! c.n
",
    ),
    (
        "patch_private_member",
        "\
Invert = Patch Bool
Invert::
    _zero = False
    _invert self = not self
Invert.
    zero = Invert::_zero
    flip self = self::_invert()
print! False.flip(), True.zero
",
    ),
    (
        "variadic_call",
        "\
f(x: Int, *args: Int, **kwargs: Int) = log x, args, kwargs
f(1, *[2, 3], **{\"a\": 4})
f(1, 2, a := 4)
",
    ),
    ("glue_patch", include_str!("should_ok/glue_patch.er")),
    (
        "mut_conversion",
        include_str!("should_ok/mut_conversion.er"),
    ),
    (
        "mut_dict_insert",
        include_str!("should_ok/mut_dict_insert.er"),
    ),
    (
        "match_collection",
        include_str!("should_ok/match_collection.er"),
    ),
    ("method_value", include_str!("should_ok/method_value.er")),
    ("max_min", include_str!("should_ok/max_min.er")),
    ("mut_pattern", include_str!("should_ok/mut_pattern.er")),
    ("poly_subsume", include_str!("should_ok/poly_subsume.er")),
    (
        "glue_patch_dispatch",
        include_str!("should_ok/glue_patch_dispatch.er"),
    ),
    (
        "overloaded_operator",
        include_str!("should_ok/overloaded_operator.er"),
    ),
    (
        // it was the superclass's `__add__` that was lost: `n + 1` printed 1
        "overloaded_operator_of_a_builtin_subclass",
        "\
N = Inherit Int
N|<: Add(Str)|.
    Output = Str
    __add__ self, other: Str =
        _ = self
        other
n = N.new 3
print! n + \"a\", n + 1, n * 2
add x, y = x + y
print! add(n, \"a\"), add(n, 1)
",
    ),
    (
        "keyword_arguments_of_builtins",
        "\
print! abs(n := -3), len(s := [1, 2]), divmod(b := 2, a := 7), pow(exp := 2, base := 3)
print! int(obj := \"11\", base := 2), int(\"11\", base := 2), list(iterable := [1, 2])
print! sum(iterable := [1, 2], start := 3), max([1, 3], default := 0)
print! \"a-b-c\".replace(\"-\", into := \"+\"), \"a-b-c\".replace(pat := \"-\", into := \"+\")
print! \"a b c\".split(sep := \" \", maxsplit := 1), {\"a\": 1}.get(key := \"b\", default := 2)
print! 1, 2, sep := \"-\"
print! succ(1), pred(n := 1), pred(0)
if! cond := True, then := do!:
    print! \"then\"
f(n: Int, s: Int) = n - s
print! f(s := 1, n := 3)
",
    ),
    (
        "ratio_zero_with_exponent",
        "print! 0e+2000000000, 0.0e+2000000000, -0.0, 1_0.5, 2.5e-3, 6.62607015e-34\n",
    ),
    (
        "runtime_names",
        "\
print! list([1, 2, 3].iter().map(x -> x + 1).filter(x -> x > 2))
perform f, x, y = f x, y
print! perform(`_+_`, 1, 2), perform(`/`, 1, 2)
half x = x / 2
print! half(1), half(3.0)
print! abs(float(-1.5)).nearly_eq float(1.5)
",
    ),
    (
        "types_at_run_time",
        "\
T = Trait {.name = Str}
S = Structural T
C = Class {.name = Str; id = Int}
C.
    i: Int
    i = 1
c = C.new {.name = \"a\"; id = 1}
name x: S = x.name
print! name(c), C.i
print! c in Structural({.name = Str}), c in Structural({id = Int})
print! 1 in (Int or Str), 1.5 in (Int or Str)
lt(l: Type, r: Type): Bool = l < r
print! lt(Nat, Int), lt(Int, Nat)
Box|T| = Class {.value = T}
print! Box.new({.value = 1}).value
",
    ),
    (
        "block_param_scope",
        "\
f(x: Int, y: Int): Int =
    z = match y:
        (x: 1..3) -> x * 10
        _ -> 0
    x + z
print! f(1, 2)
g(x: Int, y: Int): Int =
    z = match y:
        x -> x * 10
    x + z
print! g(1, 2)
fall(x: Int, y: Int): Int =
    match y:
        (x: 5..6) -> x
        _ -> x
print! fall(1, 2)
h!(x: Int) =
    for! [7, 8], x =>
        print! x
    print! x
h! 1
nest(x: Int): Int =
    a = match 2:
        (x: 1..3) ->
            b = match 3:
                (x: 1..3) -> x
                _ -> 0
            b * 10 + x
        _ -> 0
    a * 10 + x
print! nest 1
clo(x: Int): Int =
    k = () -> x
    z = match 2:
        (x: 1..3) -> x
        _ -> 0
    k() * 100 + x * 10 + z
print! clo 1
cap(x: Int): Int =
    z = match 2:
        (x: 1..3) ->
            j = () -> x
            j()
        _ -> 0
    x * 10 + z
print! cap 1
early(x: Int, y: Int): Int =
    z: Int = match y:
        (x: 1..3) ->
            if x == 3, do:
                early::return 100
            x * 10
        _ -> 0
    x + z
print! early(1, 2), early(1, 3)
rec1(x: Int): Int =
    z = match {.x = 5; .y = 6}:
        {x; y} -> x + y
    x + z
print! rec1 1
lst(x: Int): Int =
    z = match [5, 6]:
        [x, y] -> x + y
        _ -> 0
    x + z
print! lst 1
bi!(xs: [Int; _]) =
    z = match xs:
        [len] -> len
        _ -> 0
    for! xs, max =>
        print! max
    print! z, len(xs), max(1, 2)
bi! [4]
fs!(x: Int) =
    fs = ![]
    for! [1, 2], x =>
        fs.push! () -> x
    for! fs, f =>
        print! f()
    print! x
fs! 9
",
    ),
    (
        "try_operator",
        "\
opt(x: Int): Int or NoneType = if x > 0, do x, do None
fails(x: Int): Int or Error = if x > 0, do x, do Error \"bad\"
say!(x: Int): Int =
    print! \"say\", x
    x
order!(x: Int): Int or NoneType =
    print! say!(1), opt(x)?, say!(2)
    y = say!(3) + opt(x - 1)? * say!(4)
    l = [say!(5), opt(x - 2)?]
    d = {say!(6): say!(7), 8: opt(x - 3)?}
    r = {.a = say!(9); .b = opt(x - 4)?}
    print! y, l, d, r
    say!(10)
for! 0..6, i =>
    print! order!(i)
ret!(x: Int): Int =
    z = say!(1) + say!(if! x == 1, do!(ret!::return 7), do! 2)
    z
print! ret!(1), ret!(2)
loop!(xs: [Int; _]): Int or NoneType =
    s as Int! = !0
    for! xs, x =>
        v = opt(x)?
        s.update! t -> t + v
    s.copy()
print! loop!([1, 2]), loop!([1, -1, 2])
wh!(n: Int): Int or NoneType =
    i = !n
    while! do! opt(i.copy())? > 1, do!:
        i.dec!()
    5
print! wh!(3), wh!(-1)
mat(x: Int): Int or NoneType =
    match x:
        0 -> opt(1)?
        _ -> opt(x)? + 1
print! mat(0), mat(3)
sc(x: Int): Bool or NoneType = x > 5 or opt(x)? == 1
print! sc(6), sc(1), sc(2), sc(-1)
h(x: Int): Int or Error =
    g = (y: Int) -> fails(y)? + 1
    g(x)?
e = h(-1)
print! e, h(3)
if e in Error, do:
    discard str(e.stack)
C = Class {.v = Int}
C.
    get(self, x: Int): Int or NoneType = self.v + opt(x)?
c = C.new {.v = 2}
print! c.get(1), c.get(-1)
print! opt(1)? + 1
",
    ),
    (
        "value_or_none",
        "\
li(x: Int): List(Int, 3) or NoneType = if x > 0, do [1, 2, 3], do None
print! li(1)
print! li(-1)
a = li(-1)
print! a
f(x: Int): Int or NoneType = if x > 0, do x, do None
g(x: Int): Int or NoneType =
    y = f(x)
    y
print! g(-1)
z = str(if False, do 1, do None)
print! z
",
    ),
    (
        "match_other_value",
        "\
m(x: Int): Int =
    match x:
        0 -> 1
        _ -> x
print! m(-3), m(0), m(5)
r(x: Int): Str =
    match x:
        (n: 1..3) -> \"small\"
        (n: Nat) -> \"nat\"
        (n: -5..-1) -> \"neg\"
        _ -> \"other\"
print! r(2), r(7), r(-2), r(-9)
u(x: Int or Str or NoneType): Str =
    match x:
        1 -> \"one\"
        \"a\" -> \"a\"
        (s: Str) -> s
        (n: Nat) -> \"nat\"
        (n: Int) -> \"int\"
        _ -> \"none\"
print! u(1), u(\"a\"), u(\"b\"), u(4), u(-4), u(None)
l(x: [Int; 2]): Int =
    match x:
        [0, y] -> y
        [y, 1] -> y
        [a, b] -> a * b
print! l([-1, 1]), l([-2, -3]), l([0, -4])
fib 0 = 0
fib 1 = 1
fib(n: Int): Int = if n < 0, do -1, do fib(n - 1) + fib(n - 2)
print! fib(10), fib(-3)
fl(x: Ratio): Int =
    match x:
        0 -> 0
        _ -> 1
print! fl(-0.5), fl(0.0)
for! [-1, 0, 1], i =>
    match! i:
        0 => print! \"zero\"
        1 => print! \"one\"
        _ => print! i
s(x: Int or Str): Str =
    match x:
        1 -> \"one\"
        (n: 1..3) -> \"small\"
        _ -> \"other\"
print! s(\"1\"), s(\"a\"), s(2), s(-1)
o(x: Int or NoneType): Int =
    match x:
        0 -> 100
        (n: Nat) -> n
        _ -> -1
print! o(None), o(0), o(3), o(-3)
print! 1.5 in Nat, 2 in Nat, -1 in Nat
",
    ),
    (
        "if of a union type",
        "\
f(x: Int): Int or NoneType =
    y = if x > 0, do x, do None
    y
print! f(1), f(-1)
h(x: Int or NoneType) = x
k(x: Int) = h(if x > 0, do x, do None)
print! k(1), k(-1)
",
    ),
    (
        "if in a clause of another if",
        "\
m(x: Int): Int or NoneType = if x > 0, do (if x > 5, do 5), do x
print! m(9), m(1), m(-7)
n(x: Int): Int = if x > 0, do (if x > 5, do 5, do 6), do x
print! n(9), n(1), n(-7)
g(b: Bool, c: Bool) = if((if b, do c, do True), do \"t\", do \"f\")
print! g(True, True), g(True, False), g(False, False)
",
    ),
    (
        "private variable through module",
        "\
hid = 5
f() =
    hid = 6
    module::hid + hid
print! f()
",
    ),
    (
        "arithmetic",
        "\
print! 1 + 2
print! 7 // 2
print! \"a\" + \"b\"
",
    ),
    (
        "function",
        "\
f(x: Int): Int = x * 2
print! f(3)
",
    ),
    // A subclass without `new` of its own gets the superclass's `new` signature; the
    // generated `new` has to forward to it. The transpiled class is a Python subclass,
    // so it has the superclass's methods.
    (
        "inherit_new",
        "\
@Inheritable
P = Class {.x = Int; .y = Int}
P.
    new x, y := 0 = P {.x; .y}
    sum self = self.x + self.y
@Inheritable
Q = Inherit P
R = Inherit Q
q = Q.new 1
r = R.new 3, 4
print! q.x, q.y, q.sum(), r.sum(), isinstance(r, P)
",
    ),
    // A generated `__init__` that forwards to the superclass has to name the class it
    // belongs to. `super(type(self), self)` is the *instance's* class, so a third class
    // down the chain inherited the frame and called it again until the stack ran out.
    (
        "inherit_chain",
        "\
@Inheritable
P = Class()
@Inheritable
Q = Inherit P
R = Inherit Q
r = R.new()
print! r in R, r in Q, r in P
",
    ),
    // The same chain with a body to run in the middle class: the forwarding `__init__`
    // is generated there, so this is the case the guard cannot skip.
    (
        "inherit_chain_init",
        "\
@Inheritable
P = Class()
@Inheritable
Q = Inherit P
Q.
    __init__! self =
        print! \"q\"
R = Inherit Q
_ = R.new()
",
    ),
    // The user's `__init__!` body goes into the generated `__init__`. It stays among the
    // methods as well -- `explicit_super_init` below is why -- so both backends write the
    // body twice; only the generated one runs on construction.
    (
        "user_init",
        "\
C = Class {.x = Int}
C.
    __init__! self =
        print! \"init\"
c = C.new {.x = 1}
print! c.x
",
    ),
    // `__init__!` keeps its place among the methods as well as being written into the
    // generated `__init__`: a subclass calls the superclass's by name.
    (
        "explicit_super_init",
        "\
@Inheritable
C = Class()
C::[<: Self]
    __init__! self =
        print! \"c\"
D = Inherit C, Additional := { x = Int }
D::[<: Self]
    @Override
    __init__! self =
        C::__init__! self
        print! \"d\", self::x
_ = D.new { x = 1 }
",
    ),
    // The generated `__init__` names its parameter after the user's, because the user's
    // body is spliced into it and refers to the receiver by that name.
    (
        "init_receiver_name",
        "\
C = Class {.x = Int}
C.
    __init__! me =
        print! me.x
_ = C.new {.x = 7}
",
    ),
    // The names the generated `__init__` makes up step aside for the user's receiver:
    // `__init__! param__` used to write `def __init__(param__, param__)`.
    (
        "init_receiver_shadows_generated",
        "\
C = Class {.x = Int}
C.
    __init__! param__ =
        print! param__.x
_ = C.new {.x = 3}
",
    ),
    // A plain `__init__` is written under that very name, so it has to be taken out of
    // the method list: left in, it was stored after the generated one and overrode it.
    (
        "plain_init",
        "\
C = Class {.x = Int}
C.
    __init__ self = self
c = C.new {.x = 1}
print! c.x
",
    ),
    // `*args` comes before the defaults: written the other way round, `f(1, 2, 3)`
    // bound `b = 2` and the sum came out 6 instead of 16.
    (
        "var_args_with_default",
        "\
f(a: Int, *args: Int, b := 10) = a + b + args.sum()
print! f(1, 2, 3)
",
    ),
    // A raw identifier sidesteps the compiler's name checks, so a private one has to be
    // mangled like any other private name: spelled exactly, it overwrote the prelude.
    (
        "raw_ident_shadows_prelude",
        "\
'Int' = 1
print! 'Int' + 1
",
    ),
    // A block local is a local of the call, not of the module. Every
    // definition inside a block used to be written as a module global, so a
    // recursive call overwrote its caller's copy.
    (
        "recursion_block_local",
        "\
f(n: Int): Int =
    m = n
    if n <= 0:
        do: 0
        do: f(n - 1) + m
print! f(3)
",
    ),
    (
        "recursion_two_locals",
        "\
g(n: Int): Int =
    a = n * 10
    b = n
    if n <= 0:
        do: 0
        do:
            rest = g(n - 1)
            a + b + rest
print! g(2)
",
    ),
    // The body of a loop is called once per element, so a binding of its own
    // is fresh on every iteration and a closure made in the body keeps that
    // iteration's value.
    (
        "loop_var_capture",
        "\
adders!() =
    fs = ![]
    for! [1, 2, 3], i =>
        fs.push!((m: Int) -> m + i)
    fs
fs = adders!()
print! fs[0](10)
last = fs.pop!()
print! last(10)
",
    ),
    (
        "loop_body_local_capture",
        "\
mk!() =
    fs = ![]
    for! [1, 2], i =>
        k = i * 10
        fs.push!(() -> k)
    fs
fs = mk!()
print! fs[0]()
last = fs.pop!()
print! last()
",
    ),
    (
        "loop_body_as_variable",
        "\
adders!() =
    fs = ![]
    body! = i => fs.push!((m: Int) -> m + i)
    for! [1, 2, 3], body!
    fs
fs = adders!()
print! fs[0](10)
",
    ),
    (
        "while_body_local_capture",
        "\
counters!() =
    fs = ![]
    n = !0
    while! do! n < 3, do!:
        n.inc!()
        k = n * 2
        fs.push!(() -> k)
    fs
fs = counters!()
print! fs[0]()
last = fs.pop!()
print! last()
",
    ),
    // A nested function reads the frame it was defined in, one copy per call.
    (
        "nested_closure",
        "\
adder(n: Int): (Int -> Int) =
    (m: Int) -> m + n
one = adder 1
two = adder 2
print! one(10)
print! two(10)
",
    ),
    (
        "if_branch_local_capture",
        "\
mk(x: Int): (() -> Int) =
    if x > 0:
        do:
            k = x + 10
            () -> k
        do: () -> 0
print! mk(1)()
print! mk(2)()
",
    ),
    (
        "match_arm_capture",
        "\
mk(x: Int): (() -> Int) =
    match x:
        n -> () -> n
print! mk(1)()
print! mk(2)()
",
    ),
    // `with!` is a block with a value, like every other
    (
        "with_block_value",
        "\
Box = Class {.v = Int}
Box|<: ContextManager|.
    __enter__ self = self
    __exit__ self, _, _, _ = False
mk!(x: Int): (() -> Int) =
    with! Box.new({.v = x}), b =>
        () -> b.v
print! mk!(1)()
print! mk!(2)()
",
    ),
    // the transpiler has to import the convertors module for these
    (
        "convertors",
        "\
print! bool 1
print! bool 0
print! int \"10\"
print! str 1
",
    ),
    (
        "loop_sum",
        "\
total!() =
    acc = !0
    for! [1, 2, 3], i =>
        acc.inc! i
    acc
print! total!()
",
    ),
    (
        "nested_loops",
        "\
pairs!() =
    fs = ![]
    for! [1, 2], i =>
        for! [10, 20], j =>
            fs.push!(() -> i + j)
    fs
fs = pairs!()
print! fs[0]()
last = fs.pop!()
print! last()
",
    ),
    // A parameter named `p!` is registered as `p__erg_proc__`, and a reference
    // to it was spelled `p!`: not a local, so it became a `LOAD_NAME` of a
    // global that does not exist.
    (
        "bang_parameter",
        "\
run!(p!, x) = p! x
run! (x) => print!(x), 1
",
    ),
    // Classes are written as the bytecode backend builds them: `__init__` from
    // the constructor's shape, `new` with as many parameters as it takes.
    (
        "class_record",
        "\
C = Class {.x = Int}
C.
    get self = self.x
c = C.new {.x = 1}
print! c.get()
",
    ),
    (
        "class_empty",
        "\
E = Class()
E.
    hello self = \"hi\"
print! E.new().hello()
",
    ),
    (
        "class_newtype",
        "\
V = Class [Int; _]
V.
    total self = sum(self::base)
print! V.new([1, 2, 3]).total()
",
    ),
    // A private field is one attribute for the whole class (`value__`), as
    // the record literal, the generated `__init__` and `self::value` must
    // agree on its name.
    (
        "class_private_field",
        "\
M = Class {value = Int}
M.
    get self = self::value
print! M.new({value = 2}).get()
",
    ),
    (
        "class_inherit",
        "\
@Inheritable
P = Class {::[<: Self]x = Int}
P.
    norm self = self::x ** 2
Q = Inherit P
Q.
    @Override
    norm self = self::x ** 3
print! P.new({x = 2}).norm()
print! Q.new({x = 2}).norm()
",
    ),
    (
        "class_staticmethod",
        "\
D = Class()
D.
    @staticmethod
    foo x = x + 1
print! D.new().foo(1)
",
    ),
    (
        "class_self",
        "\
D = Class {.y = Int}
D.
    new y = Self {.y;}
    one = Self.new 1
print! D.one.y
print! D.new(2).y
",
    ),
    // A parameter is named as the keyword arguments that pass it are.
    (
        "keyword_args",
        "\
f(a: Int, b := 1) = a + b
print! f(1)
print! f(1, b := 2)
",
    ),
    // A private method or class attribute is one name for the whole class.
    (
        "class_private_members",
        "\
P = Class()
P::
    one = 1
    helper self = 10
P.
    zero = P::one - 1
    go self = self::helper() + P::one
print! P.zero
print! P.new().go()
",
    ),
    // The user's `__init__!` runs after the generated field assignments.
    (
        "class_user_init",
        "\
C = Class {.x = Int}
C.
    __init__! self =
        print! \"init\", self.x
c = C.new {.x = 3}
print! c.x
",
    ),
    // A raw identifier is spelled exactly (`unittest` looks tests up by name).
    (
        "raw_identifier",
        "\
'test_one' x = x + 1
print! 'test_one'(1)
'2t+3' = 5
print! '2t+3'
",
    ),
    // A parameter that is a Python keyword gets a `_`, at the definition and
    // at the keyword argument.
    (
        "keyword_named_param",
        "\
f(def: Int, class: Int) = def * 10 + class
print! f(1, class := 2)
",
    ),
    (
        "var_args",
        "\
first *x = x[0]
print! first(1, 2, 3)
kw_var(**x: Int) = x[\"a\"] + x[\"b\"]
print! kw_var(a := 1, b := 2)
",
    ),
    // `[x; n]` used to hit a `todo!` in the transpiler.
    (
        "list_with_length",
        "\
l = [0; 3]
print! l
m = ![1; 2]
m.push! 3
print! m
",
    ),
    // A postfix `!` where a type is expected reaches both backends as a call to
    // `List!`/`Dict!`, not as a literal holding a type, which only one of them
    // could emit.
    (
        "mut_composite_type",
        "\
C! = Class [Int; 3]!
print! C!.new(![1, 2, 3]) in C!
D! = Class {Str: Int}!
print! D!.new(!{\"a\": 1}) in D!
P = Patch [Int; 3]!
P.
    first self = self[0]
l as [Int; 3]! = ![4, 5, 6]
print! l.first()
l.set! [7, 8, 9]
print! l
",
    ),
    // Both backends wrap a set literal in the runtime's `Set` class, whose repr
    // named the class (`Set({1})`); the bytecode backend used to build a plain
    // set, which carries none of the methods a `Set!` needs.
    (
        "set_repr",
        "\
print! {1}
s = !{1, 2}
s.add! 3
print! s
e = !{1}
e.remove! 1
print! e
",
    ),
    // `update!`/`set!` on a `Set!` and a `Dict!`: on a dict `update!` is
    // Python's `dict.update`, which merges, and `set!` is the replacement.
    (
        "mut_collection_methods",
        "\
s as {Int; 2}! = !{1, 2}
s.set! {3, 4}
print! s
s.update! old -> old
print! s
d as {Str: Int}! = !{\"a\": 1}
d.set! {\"b\": 2}
print! d
d.update! {\"c\": 3}
print! d
",
    ),
    // `?` and `return` in a loop body that is a function, and in `with!`
    // an arm that matches anything, followed by another: Python refuses it without a guard
    (
        "match_catch_all_not_last",
        "\
x = 5
r = match x:
    a -> \"first \\{a}\"
    _ -> \"second\"
print! r
s = match x:
    1 -> \"one\"
    _ -> \"any\"
    2 -> \"two\"
print! s
",
    ),
    ("early_exit", include_str!("should_ok/early_exit.er")),
    // an exception goes through the `__exit__` of the blocks it leaves
    (
        "with_exception",
        "\
contextlib = pyimport \"contextlib\"
Swallow = Class {.v = Nat}
Swallow|<: ContextManager|.
    __enter__ self = None
    __exit__ self, _, _, _ = True
f!() =
    with! Swallow.new({.v = 0}), _ =>
        for! [1, 2], i =>
            stack = contextlib.ExitStack!()
            with! stack, _ =>
                stack.callback! do! print! \"exit\", i
                print! \"enter\", i
                discard 1 // (2 - i - int(\"0\"))
                print! \"left\", i
    print! \"after\"
f!()
g!() =
    stack = contextlib.ExitStack!()
    with! stack, _ =>
        stack.callback! do! print! \"exit of g\"
        print! 1 // int(\"0\")
with! Swallow.new({.v = 0}), _ =>
    g!()
print! \"done\"
",
    ),
];

/// Programs whose two backends are known *not* to agree.
///
/// Each entry must still diverge: fixing one makes this test fail, which is
/// the reminder to delete the entry.
const KNOWN_DIVERGENT: &[&str] = &[];

/// Unique per call: the tests run in parallel in one process.
fn tmp_path(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    temp_dir().join(format!(
        "erg_transpile_diff_{name}_{}_{n}.er",
        std::process::id()
    ))
}

/// What the bytecode backend prints, or why it could not be run.
fn bytecode_output(path: &PathBuf) -> Result<String, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_erg"))
        .arg(path)
        .output()
        .expect("failed to run the compiler");
    // the run leaves the compiled module next to the source
    let _ = fs::remove_file(path.with_extension("pyc"));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(after_marker(&stdout))
    } else {
        Err(format!(
            "the bytecode backend failed:\n{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

/// What the program printed: everything after the marker.
fn after_marker(stdout: &str) -> String {
    stdout
        .split_once(MARKER)
        .map(|(_, rest)| rest.trim_start_matches('\n').to_string())
        .unwrap_or_else(|| stdout.to_string())
}

/// What the transpiled Python prints, or why it could not be run.
fn transpiled_output(path: &PathBuf) -> Result<String, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_erg"))
        .args(["--mode", "transpile"])
        .arg(path)
        .output()
        .expect("failed to run the transpiler");
    if !out.status.success() {
        return Err(format!(
            "the transpiler failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let py = path.with_extension("py");
    let py_command = python_command();
    let run = Command::new(py_command).arg(&py).output();
    let run = match run {
        Ok(run) => run,
        Err(e) => return Err(format!("failed to run {py_command}: {e}")),
    };
    let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
    let res = if run.status.success() {
        Ok(after_marker(&stdout))
    } else {
        Err(format!(
            "the transpiled program failed:\n{stdout}{}",
            String::from_utf8_lossy(&run.stderr)
        ))
    };
    let _ = fs::remove_file(&py);
    res
}

/// Both backends' output for one program.
fn outputs(name: &str, source: &str) -> (Result<String, String>, Result<String, String>) {
    let path = tmp_path(name);
    let source = format!("print! \"{MARKER}\"\n{source}");
    fs::write(&path, &source).expect("failed to write the program");
    let bytecode = bytecode_output(&path);
    let transpiled = transpiled_output(&path);
    let _ = fs::remove_file(&path);
    (bytecode, transpiled)
}

#[test]
fn transpiled_matches_bytecode() {
    let mut failures = String::new();
    for (name, source) in CASES {
        if KNOWN_DIVERGENT.contains(name) {
            continue;
        }
        let (bytecode, transpiled) = outputs(name, source);
        match (bytecode, transpiled) {
            (Ok(b), Ok(t)) if b == t => {}
            (Ok(b), Ok(t)) => {
                failures += &format!(
                    "\n[{name}] the backends disagree\n  bytecode:   {:?}\n  transpiled: {:?}\n",
                    b, t
                );
            }
            (Err(e), _) | (_, Err(e)) => {
                failures += &format!("\n[{name}] {e}\n");
            }
        }
    }
    assert!(failures.is_empty(), "{failures}");
}

#[test]
fn known_divergences_still_diverge() {
    for name in KNOWN_DIVERGENT {
        let (_, source) = CASES
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("{name} is not a case"));
        let (bytecode, transpiled) = outputs(name, source);
        if let (Ok(b), Ok(t)) = (&bytecode, &transpiled) {
            assert_ne!(
                b, t,
                "[{name}] the backends agree now: remove it from KNOWN_DIVERGENT"
            );
        }
    }
}

/// `erg --target json transpile file.er`
fn json_output(name: &str, source: &str) -> (bool, String) {
    let path = tmp_path(name);
    fs::write(&path, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_erg"))
        .args(["--target", "json", "transpile"])
        .arg(&path)
        .output()
        .expect("failed to run the compiler");
    let json = path.with_extension("json");
    let code = fs::read_to_string(&json).unwrap_or_default();
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&json);
    (out.status.success(), code)
}

#[test]
fn json_is_valid() {
    let (ok, code) = json_output(
        "json",
        "\
.a = \"x\\\"y\"
hidden = \"z\\\\w\"
.b = hidden
.c = [True, False]
.d = None
.e = [1; 3]
.f = {.g = 0.5; .h = \"i\"}
last = 1
",
    );
    assert!(ok);
    assert_eq!(
        code,
        r#"{
"a": "x\"y",
"b": "z\\w",
"c": [true, false],
"d": null,
"e": [1, 1, 1],
"f": {"g": 0.5, "h": "i"}
}"#
    );
}

#[test]
fn json_of_a_list_without_length() {
    // an error, not a panic
    let (ok, code) = json_output("json_unsized", ".a = [1; _]\n");
    assert!(!ok);
    assert!(code.is_empty(), "{code}");
}

/// Writes a program of several files, and answers with what both backends print.
/// `files[0]` is the main module.
fn package_outputs(
    name: &str,
    files: &[(&str, &str)],
) -> (Result<String, String>, Result<String, String>) {
    let dir = tmp_path(name).with_extension("");
    for (file, source) in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let main = dir.join(files[0].0);
    let outputs = (bytecode_output(&main), transpiled_output(&main));
    let _ = fs::remove_dir_all(&dir);
    outputs
}

#[test]
fn imported_modules_are_files() {
    let (bytecode, transpiled) = package_outputs(
        "package",
        &[
            (
                "my-app.er",
                "\
print! \"<<<erg_transpile_diff>>>\"
a = import \"a\"
b = import \"util/b\"
sub = import \"sub\"
util_b = import \"util_b\"
json = import \"json\"
cls = import \"class\"
again = import \"a\"
print! a.x, again.x, b.x, sub.v, util_b.x, json.sep, cls.x
p = a.P.new 3
print! p.n, p.next(), p in a.P
b.c.inc!()
print! b.c
n: Nat = 7
print! a.is_nat(n), a.is_nat(\"s\"), n == b.id_(7), a.half(0) in Error
f!() =
    late = import \"util/b\"
    print! late.c
f!()
",
            ),
            (
                "a.er",
                "\
print! \"a is run once\"
.x = 1
.P = Class { .n = Int; s = Int }
.P.
    new n: Int = .P { .n = n; s = n + 1 }
    next self = self::s
.is_nat(x: Obj) = x in Nat
.half(x: Nat): Result Nat = if x == 0, do Error(\"zero\"), do 3
",
            ),
            (
                "util/b.er",
                "\
a = import \"../a\"
.x = a.x + 1
.c = !3
.id_(x: Nat): Nat = x
",
            ),
            (
                "sub/__init__.er",
                ".inner = import \"./inner\"\n.v = .inner.v + 1\n",
            ),
            ("sub/inner.er", ".v = 41\n"),
            // named like the file `util/b.er` gets, like a module of Python's (which
            // must not be hidden), and like a keyword
            ("util_b.er", ".x = 4\n"),
            ("json.er", ".sep = \"j\"\n"),
            ("class.er", ".x = 5\n"),
        ],
    );
    let expected = "\
a is run once
1 1 2 42 4 j 5
3 4 True
4
True False True True
4
";
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
}

#[test]
fn imported_modules_can_be_cyclic() {
    let (bytecode, transpiled) = package_outputs(
        "cyclic",
        &[
            (
                "main.er",
                "a = import \"a\"\nb = import \"b\"\nprint! a.f(), a.even(4), b.odd(4)\n",
            ),
            ("a.er", include_str!("should_ok/cyclic/a.er")),
            ("b.er", include_str!("should_ok/cyclic/b.er")),
        ],
    );
    assert_eq!(bytecode.as_deref(), Ok("1 True False\n"));
    assert_eq!(transpiled, bytecode);
}

/// `module` is the module it is written in, not the main one
#[test]
fn module_of_an_imported_module() {
    let (bytecode, transpiled) = package_outputs(
        "self_module",
        &[
            (
                "main.er",
                "\
a = import \"a\"
b = import \"b\"
.k = 1
hid = 10
f() = module.k + module::hid
print! f(), a.f(), a.g(), a.C.new({.n = 0}).m(), a.nested(), b.f()
",
            ),
            (
                "a.er",
                "\
b = import \"b\"
self = import \"a\"
.k = 2
hid = 3
.f() = module.k
.g() = module::hid
.C = Class { .n = Int }
.C.
    m self =
        k = self.n
        module.k + k
.nested() =
    h() = module.k + b.f() + self.k
    h()
",
            ),
            ("b.er", ".k = 4\n.f() =\n    k = 0\n    module.k + k\n"),
        ],
    );
    let expected = "11 2 3 2 8 4\n";
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
}

/// The main module is not loaded once more by what it imports, whatever path it is given by
#[test]
fn main_module_in_a_cycle() {
    let files = [
        (
            "app/main.er",
            "\
b = import \"b\"
.k = 1
@Inheritable
.C = Class { .n = Int }
.C.
    inc(self): module.C = module.C.new { .n = self.n + 1 }
.R = Patch Int
.R.
    dbl self = self * 2
.even(n: Int): Bool =
    if n == 0:
        do: True
        do: b.odd(n - 1)
print! b.y, b.f(), b.c.q, b.c.g(), .even(4), b.dd(4)
print! b.inc2(.C.new { .n = 3 }).n, b.mk() in .C, module.k
",
        ),
        (
            "app/b.er",
            "\
a = import \"main\"
.c = import \"sub/c\"
.k = 5
.y = module.k + 1
.f() = a.k + module.k
.odd(n: Int): Bool =
    if n == 0:
        do: False
        do: a.even(n - 1)
.dd(n: Int) = a.R.dbl n
.inc2(x: a.C): a.C = x.inc().inc()
.mk(): a.C = a.C.new { .n = 0 }
",
        ),
        (
            "app/sub/c.er",
            "\
a = import \"../main\"
b = import \"../b\"
.k = 9
.q = module.k
.g() = a.k + b.k + module.k
",
        ),
        ("other/x.er", ""),
    ];
    let expected = "6 6 9 15 True 8\n5 True 1\n";
    // by its absolute path
    let (bytecode, transpiled) = package_outputs("main_cycle", &files);
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
    // by a relative path
    let dir = tmp_path("main_cycle_relative").with_extension("");
    for (file, source) in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    for (cwd, main) in [
        ("app", "main.er"),
        ("app", "./main.er"),
        ("", "app/main.er"),
        ("other", "../app/main.er"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_erg"))
            .arg(main)
            .current_dir(dir.join(cwd))
            .output()
            .expect("failed to run the compiler");
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert_eq!(stdout, expected, "{}", String::from_utf8_lossy(&out.stderr));
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn module_in_a_cycle() {
    let (bytecode, transpiled) = package_outputs(
        "self_module_cyclic",
        &[
            (
                "main.er",
                "a = import \"a\"\nb = import \"b\"\n.k = 10\nprint! a.f(), b.g()\n",
            ),
            ("a.er", "b = import \"b\"\n.k = 1\n.f() = module.k + b.k\n"),
            ("b.er", "a = import \"a\"\n.k = 5\n.g() = a.f()\n"),
        ],
    );
    assert_eq!(bytecode.as_deref(), Ok("6 6\n"));
    assert_eq!(transpiled, bytecode);
}

/// The traits of `abc` are defined in terms of each other (`Subsume .Collection(T) and ...`).
#[test]
fn std_abc() {
    let main = "\
abc = import \"abc\"
Counter = Class { .n = Int }
Counter|<: abc.Iterator(Int)|.
    __next__ self = self.n
Bag = Class { .n = Int }, Impl := abc.Sequence(Int)
Bag|<: abc.Sequence(Int)|.
    __contains__ self = self.n > 0
    __iter__ self = Counter.new { .n = self.n }
    __len__ _ = 1
    __reversed__ self = Counter.new { .n = 0 - self.n }
first|T: Type|(x: abc.Iterable(T)): T = x.__iter__().__next__()
last|T: Type|(x: abc.Sequence(T)): T = x.__reversed__().__next__()
size(x: abc.Sized): Nat = x.__len__()
b = Bag.new { .n = 5 }
print! first(b), last(b), size(b)
";
    let (bytecode, transpiled) = package_outputs("std_abc", &[("main.er", main)]);
    assert_eq!(bytecode.as_deref(), Ok("5 -5 1\n"));
    assert_eq!(transpiled, bytecode);
}

/// Python modules used by an Erg module from outside of the directory of the main module.
/// Neither the working directory nor a module of the same name must make a difference.
#[test]
fn outside_python_modules() {
    let decl = ".name: () -> Str\n";
    let files = [
        (
            "my app/main.er",
            "\
m = import \"../my.lib/m\"
own = pyimport \"./helper\"
direct = pyimport \"../my.lib/pkg/sub\"
print! m.names(), own.name(), direct.name()
",
        ),
        ("my app/helper.py", "def name(): return 'own'\n"),
        ("my app/helper.d.er", decl),
        (
            "my.lib/m.er",
            "\
only = pyimport \"./only\"
plain = pyimport \"only\"
helper = pyimport \"./helper\"
json = pyimport \"./json\"
sub = pyimport \"./pkg/sub\"
deep = pyimport \"./py/deep\"
upper = pyimport \"../upper\"
.names() =
    later = pyimport \"./only\"
    [only.name(), plain.name(), helper.name(), json.name(), sub.name(), deep.name(), upper.name(), later.name()]
",
        ),
        // Python's own `json`, and what is beside it
        (
            "my.lib/only.py",
            "import json, beside\nbeside.count += 1\ndef name(): return beside.name + json.dumps(beside.count)\n",
        ),
        ("my.lib/only.d.er", decl),
        ("my.lib/beside.py", "count = 0\nname = 'only'\n"),
        ("my.lib/helper.py", "def name(): return 'lib'\n"),
        ("my.lib/helper.d.er", decl),
        ("my.lib/json.py", "def name(): return 'json'\n"),
        ("my.lib/json.d.er", decl),
        ("upper.py", "def name(): return 'upper'\n"),
        ("upper.d.er", decl),
        ("my.lib/pkg/__init__.py", ""),
        ("my.lib/pkg/part.py", "part = 'sub'\n"),
        (
            "my.lib/pkg/sub.py",
            "from .part import part\nfrom pkg import part as p\ndef name(): return part + p.part\n",
        ),
        ("my.lib/pkg/sub.d.er", decl),
        ("my.lib/py/deep.py", "def name(): return 'deep'\n"),
        ("my.lib/py/deep.d.er", decl),
    ];
    let expected =
        "['only1', 'only1', 'lib', 'json', 'subsub', 'deep', 'upper', 'only1'] own subsub\n";
    let (bytecode, transpiled) = package_outputs("outside_pyimport", &files);
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));

    let dir = tmp_path("outside_pyimport_cwd").with_extension("");
    for (file, source) in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    for (cwd, main) in [
        (dir.join("my app"), PathBuf::from("main.er")),
        (dir.clone(), PathBuf::from("my app/main.er")),
        (dir.join("my.lib"), dir.join("my app/main.er")),
        (dir.join("my.lib"), PathBuf::from("../my app/main.er")),
        (
            dir.join("my.lib/pkg"),
            PathBuf::from("../../my app/main.er"),
        ),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_erg"))
            .arg(main)
            .current_dir(&cwd)
            .output()
            .expect("failed to run the compiler");
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert_eq!(stdout, expected, "{}", String::from_utf8_lossy(&out.stderr));
    }
    let _ = fs::remove_dir_all(&dir);
}

/// Python modules of the program are found from wherever it is run, by an imported
/// module as well as by the main one.
#[test]
fn local_python_modules() {
    let decl = ".name: () -> Str\n";
    let files = [
        (
            "my app/main.er",
            "\
a = import \"sub/a\"
root = pyimport \"./root\"
deep = pyimport \"sub/deep/er\"
print! root.name(), deep.name(), a.names
",
        ),
        ("my app/root.py", "def name(): return 'root'\n"),
        ("my app/root.d.er", decl),
        (
            "my app/sub/a.er",
            "\
b = import \"./deep/b\"
here = pyimport \"./here\"
plain = pyimport \"here\"
up = pyimport \"../root\"
json = pyimport \"json\"
.names = [here.name(), plain.name(), up.name(), b.name, json.dumps(1)]
",
        ),
        ("my app/sub/here.py", "def name(): return 'here'\n"),
        ("my app/sub/here.d.er", decl),
        (
            "my app/sub/deep/b.er",
            "er = pyimport \"./er\"\n.name = er.name()\n",
        ),
        ("my app/sub/deep/er.py", "def name(): return 'er'\n"),
        ("my app/sub/deep/er.d.er", decl),
    ];
    let expected = "root er ['here', 'here', 'root', 'er', '1']\n";
    // by its absolute path, from elsewhere
    let (bytecode, transpiled) = package_outputs("pyimport", &files);
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
    // by a relative path
    let dir = tmp_path("pyimport_relative").with_extension("");
    for (file, source) in files {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    for (cwd, main) in [
        (dir.join("my app"), "main.er"),
        (dir.clone(), "my app/main.er"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_erg"))
            .arg(main)
            .current_dir(&cwd)
            .output()
            .expect("failed to run the compiler");
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert_eq!(stdout, expected, "{}", String::from_utf8_lossy(&out.stderr));
    }
    let _ = fs::remove_dir_all(&dir);
}

/// The generic function is compiled in a module that knows nothing of the patch: the
/// table of the patches is one for the program.
#[test]
fn glue_patch_for_a_trait_of_another_module() {
    let (bytecode, transpiled) = package_outputs(
        "glue_module",
        &[
            (
                "main.er",
                "\
m = import \"rev\"
C = Class {.n = Int}
CRev = Patch C, Impl := m.Reverse
CRev.
    rev self = \"C \\{self.n}\"
print! m.f(C.new {.n = 3})
",
            ),
            (
                "rev.er",
                "\
.Reverse = Trait {.rev = (self: Self) -> Str}
.f|T <: .Reverse| y: T = y.rev()
",
            ),
        ],
    );
    assert_eq!(bytecode.as_deref(), Ok("C 3\n"));
    assert_eq!(transpiled.as_deref(), Ok("C 3\n"));
}

/// A glue patch of an imported module relates its type and its trait here as well, also
/// through a module that re-exports it.
#[test]
fn glue_patch_of_another_module() {
    let (bytecode, transpiled) = package_outputs(
        "glue_patch_module",
        &[
            (
                "main.er",
                "\
m = import \"sub/rev\"
mid = import \"mid\"
print! m.f(\"a\"), \"b\".rev(), 1.label
k(y: Str) = y.rev()
g|T <: Eq| x: T, y: T = x == y
print! k(\"c\"), [\"d\"].map(x -> x.rev()).to_list()
c1 = mid.point.C.new {.n = 1}
c2 = mid.point.C.new {.n = 1}
print! c1 == c2, g(c1, c2)
",
            ),
            (
                "sub/rev.er",
                "\
.Reverse = Trait {.rev = (self: Self) -> Str}
.f|T <: .Reverse| y: T = y.rev()
.StrRev = Patch Str, Impl := .Reverse
.StrRev.
    rev self = \"rev \" + self
.Labeled = Trait {.label = Str}
.IntLabeled = Patch Int, Impl := .Labeled
.IntLabeled.
    label = \"int\"
",
            ),
            ("mid.er", ".point = import \"point\"\n"),
            (
                "point.er",
                "\
.C = Class {.n = Int}
.CEq = Patch .C, Impl := Eq
.CEq.
    __eq__ self, other: .C = self.n == other.n
",
            ),
        ],
    );
    let expected = "rev a rev b int\nrev c ['rev d']\nTrue True\n";
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
}

/// In a cycle, a module is checked while the patches of the other one are not defined yet
#[test]
fn patches_of_modules_in_a_cycle() {
    let (bytecode, transpiled) = package_outputs(
        "patch_cycle",
        &[
            (
                "main.er",
                "a = import \"a\"\nprint! a.g(), \"z\".rev(), a.f(\"y\")\n",
            ),
            (
                "a.er",
                "\
b = import \"b\"
.Reverse = Trait {.rev = (self: Self) -> Str}
.f|T <: .Reverse| y: T = y.rev()
.StrRev = Patch Str, Impl := .Reverse
.StrRev.
    rev self = \"rev \" + self
.Twice = Patch Str
.Twice.
    twice self = self + self
.g() = b.h(\"q\")
",
            ),
            (
                "b.er",
                "\
c = import \"c\"
a = import \"a\"
.h(s: Str) = s.rev() + \", \" + a.f(s) + \", \" + c.k(s)
",
            ),
            ("c.er", "a = import \"a\"\n.k(s: Str) = a.Twice.twice(s)\n"),
        ],
    );
    let expected = "rev q, rev q, qq rev z rev y\n";
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
}

/// In a cycle, a module reads variables of the other one that are defined after the import
#[test]
fn variables_of_modules_in_a_cycle() {
    let (bytecode, transpiled) = package_outputs(
        "variable_cycle",
        &[
            ("main.er", "a = import \"a\"\nprint! a.g!()\n"),
            (
                "a.er",
                "\
b = import \"b\"
k() = 3
.x = 3
.y = .x + 1
.xs = [1, 2]
.stated: Int = k()
.C = Class {.n = Int}
.C.
    lim = 4
.c = .C.new {.n = 8}
.P = Patch Str
.P.
    lim = 5
.Labeled = Trait {.label = Str}
.IntLabeled = Patch Int, Impl := .Labeled
.IntLabeled.
    label = \"int\"
.f = (x: Int) -> x + 1
.count = !1
.g!() =
    b.inc!()
    b.h(), .count
",
            ),
            (
                "b.er",
                "\
c = import \"c\"
a = import \"a\"
.z = 6
.inc!() = a.count.inc!()
.h() = [a.x, a.y, a.xs[1], a.stated, a.C.lim, a.c.n, a.P.lim, a.f(1), c.sum()], 1.label
",
            ),
            (
                "c.er",
                "a = import \"a\"\nb = import \"b\"\n.sum() = a.x + b.z\n",
            ),
        ],
    );
    let expected = "(([3, 4, 2, 3, 4, 8, 5, 2, 9], 'int'), 2)\n";
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
}

/// What a module may use of the other one in a cycle outside of its functions: what is
/// defined above the import, and types where they are not evaluated
#[test]
fn definitions_of_modules_in_a_cycle() {
    let (bytecode, transpiled) = package_outputs(
        "definition_cycle",
        &[
            ("main.er", "a = import \"a\"\nprint! a.g()\n"),
            (
                "a.er",
                "\
.before n: Int = n
b = import \"b\"
.N = 4
.C = Class {.n = Int}
.T = Trait {.rev = (self: Self) -> Str}
.g() = b.h()
",
            ),
            (
                "b.er",
                "\
a = import \"a\"
w = a.before 1
D = Class {.c = a.C}
E = Class {.n = Int}
E|<: a.T|.
    rev self = str self.n
StrRev = Patch Str, Impl := a.T
StrRev.
    rev self = self + \"s\"
k(c: a.C) = c.n
l() = a.N + m()
m() = 1
v = m()
or_n(f: (() -> Int) := () -> a.N) = f()
p = or_n(() -> 7)
hold(f: () -> Int) = [f]
keep = hold(() -> a.N)
.h() =
    c = a.C.new {.n = 1}
    [w, k(c), D.new({.c = c}).c.n, a.N, l(), v, p, keep[0]()], E.new({.n = 1}).rev() + \"x\".rev()
",
            ),
        ],
    );
    let expected = "([1, 1, 1, 4, 5, 1, 7, 4], '1xs')\n";
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
}

/// A method of a patch is a function of the module that defines the patch, and is
/// looked for there.
#[test]
fn patch_of_another_module() {
    let (bytecode, transpiled) = package_outputs(
        "patch_module",
        &[
            (
                "main.er",
                "\
deep = import \"sub/deep\"
mid = import \"mid\"
Rev = Patch Str
Rev.
    twice self = self + \"!\"
print! deep.Dbl.dbl(3), deep.Dbl.addn(3, n:=5), deep.Dbl.lim, deep.v()
print! mid.t(\"x\"), mid.pat.Rev.twice(\"y\"), Rev.twice(\"z\"), \"z\".twice()
f(x: Int) =
    g(y: Int) = deep.Dbl.addn(x, y)
    g(1)
print! f(1), list(map(deep.Dbl.dbl, [1, 2]))
for! [1, 2], i =>
    deep.Dbl.show! i
",
            ),
            (
                "sub/deep.er",
                "\
.Dbl = Patch Int
.Dbl.
    dbl(self: Int): Int = self * 2
    addn self, n: Int = self + n
    show! self = print! \"v\", self
    lim = 10
.v() = module.Dbl.dbl(4)
",
            ),
            (
                "mid.er",
                ".pat = import \"pat\"\n.t(s: Str) = .pat.Rev.twice(s)\n",
            ),
            (
                "pat.er",
                ".Rev = Patch Str\n.Rev.\n    twice self = self + self\n",
            ),
        ],
    );
    let expected = "6 8 10 8\nxx yy z! z!\n2 [2, 4]\nv 1\nv 2\n";
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
}

/// The types of a module are inferred by a thread of its own: what is polymorphic there
/// is polymorphic where the module is imported, and not fixed by its first use.
#[test]
fn polymorphism_of_another_module() {
    let lib = "\
.C = Class { .n = Int }
.C.
    idd self, x = self.n, x
    st x = x
    plus self, x, y = self.n, x + y
.B|T: Type| = Class { .v = T }
.B(T).
    pair self, x = self.v, x
    first(self): T = self.v
.P = Patch Int
.P.
    dbl self = self * 2
    with_ self, x = self, x
.add x, y = x + y
";
    let main = "\
l = import \"lib\"
c = l.C.new { .n = 0 }
print! c.idd(1), c.idd(\"a\")
print! l.C.st(1), l.C.st(\"a\")
print! c.plus(1, 2), c.plus(\"a\", \"b\")
b = l.B.new { .v = 0 }
print! b.pair(1), b.pair(\"a\"), b.first()
print! l.P.dbl(3), l.P.dbl(-3), list(map(l.P.dbl, [1, 2]))
print! l.P.with_(1, 2), l.P.with_(1, \"a\")
print! l.add(1, 2), l.add(\"a\", \"b\")
s: Str = l.C.st(\"s\")
print! s
";
    let expected = "\
(0, 1) (0, 'a')
1 a
(0, 3) (0, 'ab')
(0, 1) (0, 'a') 0
6 -6 [2, 4]
(1, 2) (1, 'a')
3 ab
s
";
    let (bytecode, transpiled) =
        package_outputs("polymorphism", &[("main.er", main), ("lib.er", lib)]);
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
    // and the types are still checked
    let wrong = "l = import \"lib\"\nn: Int = l.C.st(\"a\")\nprint! n\n";
    let (bytecode, _) = package_outputs("polymorphism_err", &[("main.er", wrong), ("lib.er", lib)]);
    let err = bytecode.unwrap_err();
    // (the name between them is colored)
    assert!(
        err.contains("TypeError: the type of ") && err.contains(" is mismatched"),
        "{err}"
    );
}

/// Another name of a patch can be used as the patch, and gives the types its methods if the
/// patch is of another module.
#[test]
fn another_name_of_a_patch() {
    let lib = "\
.Rev = Patch Str
.Rev.
    twice(self: Str): Str = self + self
    cat self, other: Str = self + other
    show! self = print! \"v\", self
    lim = 10
.R1 = .Rev
.u() = .R1.twice(\"u\")
";
    let main = "\
C = Class { .n = Int }
C.
    m self, s: Str = self.n, s.twice(), Rev.twice(s)
{Rev; R1;} = import \"lib\"
lib = import \"lib\"
print! \"ab\".twice(), Rev.twice(\"ab\"), R1.twice(\"x\"), lib.R1.twice(\"y\"), lib.u()
print! \"ab\".cat(\"c\"), \"ab\".cat(other:=\"d\"), Rev.cat(\"a\", other:=\"e\")
\"q\".show!()
print! \"ab\".lim, Rev.lim
print! list(map(Rev.twice, [\"a\", \"b\"]))
f(s: Str) =
    L = lib.Rev
    g() = s.twice() + L.twice(\"k\")
    g()
print! f(\"m\")
for! [\"1\", \"2\"], i =>
    print! i.twice()
c = C.new { .n = 1 }
print! c.m(\"z\")
Own = Patch Int
Own.
    dbl(self: Int): Int = self * 2
Own2 = Own
print! Own2.dbl(3), 3.dbl()
twice = lib.Rev.twice
bound = \"b\".twice
cat = \"c\".cat
print! twice(\"a\"), bound(), cat(\"d\"), list(map(\"e\".cat, [\"f\"]))
";
    let expected = "\
abab abab xx yy uu
abc abd ae
v q
10 10
['aa', 'bb']
mmkk
11
22
(1, 'zz', 'zz')
6 6
aa bb cd ['ef']
";
    let (bytecode, transpiled) =
        package_outputs("patch_alias", &[("main.er", main), ("lib.er", lib)]);
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
    // a module by itself does not bring its patches with it
    let wrong = "lib = import \"lib\"\nprint! lib.u(), \"ab\".twice()\n";
    let (bytecode, _) = package_outputs("patch_no_name", &[("main.er", wrong), ("lib.er", lib)]);
    let err = bytecode.unwrap_err();
    assert!(err.contains("has no attribute"), "{err}");
}

/// A module is loaded even if the variable it is assigned to is not used: that runs it, and
/// puts its glue patches into effect.
#[test]
fn unused_import() {
    let rev = "\
.Reverse = Trait {.rev = (self: Self) -> Str}
.StrReverse = Patch Str, Impl := .Reverse
.StrReverse.
    rev self = self + \"r\"
print! \"rev is loaded\"
";
    let (bytecode, transpiled) = package_outputs(
        "unused_import",
        &[
            (
                "main.er",
                "print! \"<<<erg_transpile_diff>>>\"\nm = import \"mid\"\nprint! \"abc\".rev()\n",
            ),
            ("mid.er", ".rev = import \"rev\"\n"),
            ("rev.er", rev),
        ],
    );
    assert_eq!(bytecode.as_deref(), Ok("rev is loaded\nabcr\n"));
    assert_eq!(transpiled, bytecode);
}

/// A module has one name, and one of its own, whatever the modules that import it call it.
#[test]
fn modules_in_directories() {
    let deep = "\
.C = Class { .n = Int }
.C.
    g self = self.n
.B|T: Type| = Class { .v = T }
.B(T).
    get(self): T = self.v
.D = Patch Int
.D.
    dbl(self: Int): Int = self * 2
";
    let mid = "\
deep = import \"deep\"
.C = deep.C
.D = deep.D
.mk() = deep.C.new { .n = 3 }
.box() = deep.B.new { .v = 4 }
.f(c: deep.C): Int = c.g()
.six() = 3.dbl()
";
    // another module that is `import \"deep\"` where it is imported
    let other = "\
.C = Class { .s = Str }
.C.
    get_s self = self.s
";
    let main = "\
pk = import \"pk\"
mid = import \"sub/mid\"
sub_deep = import \"sub/deep\"
deep = import \"deep\"
print! pk.c().g(), mid.box().get(), mid.C.new({ .n = 5 }).g()
print! mid.f(pk.c()), mid.f(sub_deep.C.new { .n = 7 })
print! mid.D.dbl(4), mid.six()
print! deep.C.new({ .s = \"s\" }).get_s(), pk.other()
";
    let files = [
        ("main.er", main),
        ("deep.er", other),
        ("sub/deep.er", deep),
        ("sub/mid.er", mid),
        (
            "pk/__init__.er",
            "m = import \"../sub/mid\"\nd = import \"../deep\"\n.c() = m.mk()\n.other() = d.C.new({ .s = \"o\" }).get_s()\n",
        ),
    ];
    let expected = "3 4 5\n3 7\n8 6\ns o\n";
    let (bytecode, transpiled) = package_outputs("module_names", &files);
    assert_eq!(bytecode.as_deref(), Ok(expected));
    assert_eq!(transpiled.as_deref(), Ok(expected));
    // the two classes are not taken for each other
    let wrong = "\
mid = import \"sub/mid\"
deep = import \"deep\"
print! mid.f(deep.C.new { .s = \"s\" })
";
    let (bytecode, _) = package_outputs(
        "module_names_err",
        &[
            ("main.er", wrong),
            ("deep.er", other),
            ("sub/deep.er", deep),
            ("sub/mid.er", mid),
        ],
    );
    let err = bytecode.unwrap_err();
    assert!(err.contains("sub/deep.C"), "{err}");
}
