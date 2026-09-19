# warnings

* `t = {(record type)}` then `x: t` (implemented, as an error: a variable cannot be a type) => "`t` is a variable; a type is a constant, so define it with an uppercase name (`T = ...`)"
* `{I: Int | ...}!` (implemented) => `{I: Int! | ...}`
* `return x`(`x != ()`) in for/while block => `f::return` (outer block)? (not applicable: there is no `return`; the value of a block is its last expression)
