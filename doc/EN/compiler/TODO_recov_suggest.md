# Error recovery suggestions

Implemented; the hint of the error says what was likely meant ("Do you mean `...`?"):

* `1 or 2`, `1 and 2` => `{1, 2}`
* `U = Inherit T` (`T` is a trait) => "`T` is a trait; a class does not inherit a trait but implements it (`U = Class {...}, Impl := T`)". `U = Inherit C` (`C` is a class without `@Inheritable`) => "add the `@Inheritable` decorator to the definition of `C`"
* `Int and Str` => "`Int and Str` is `Never`: no value is both `Int` and `Str`", `Int or Str`?
* `: [1, 2]` => `: {1, 2}`
* `: [Int, 2]` => `: [Int; 2]` (also `[Int]` => `[Int; _]`, `[Int, Str]` => `(Int, Str)`)
* `[Int; Str]` => "the length of a list type must be a natural number, but `Str` is a type": `(Int, Str)` (a tuple) or `{Int: Str}` (a dict)
* `{x: Int}` => `{x = Int}`
* `{x = Int}!` => `{x = Int!}` (also `[Int; 2]!` => `[Int!; 2]`)
* `x: 1` => `{1}`, `x: None` => `NoneType`
* `ref! self` in a method of an immutable class `C` => "rename the type to `C!`"

Not applicable:

* `ref! immut_expr` => `ref! !immut_expr`? (there is no `ref!` expression: `ref!` only marks `self` in a method signature, which is the case above)
