# Hint

* `x is not defined` (x was deleted by `Del`) => `hint: deleted in line X` (implemented: `cannot access deleted variable x (deleted at line 2)`)
* patch method duplication (implemented): when two patches of `Int` both define `foo`, `1.foo()` is an error, "`foo` of `Int` is ambiguous: the patches P1, P2 all define it", with the hint "call it through the patch: `P1.foo(...)`, `P2.foo(...)`". `P1.foo(1)` calls the method of `P1`. A patch of a subtype (`Patch Nat`) takes precedence over a patch of its supertype (`Patch Int`). `Del` cannot remove a patch method (not implemented).
