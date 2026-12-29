# Shared Reference

Shared references are one of those language features that must be handled with care.
In TypeScript, for example, the following code will pass type checking.

```typescript
class NormalMember {}
class VIPMember extends NormalMember {}

let vip_area: VIPMember[] = []
let normal_area: NormalMember[] = vip_area

normal_area.push(new NormalMember())
console.log(vip_area) // [NormalMember]
```

A NormalMember has entered the vip_area. It is an obvious bug, however what went wrong?
The cause is the shared reference and [variance](./variance.md). `normal_area` refers to the same array as `vip_area`, but the type has changed.
But `VIPMember` inherits from `NormalMember`, so `VIPMember[] <: NormalMember[]`, and this is not a problem.
The relation `VIPMember[] <: NormalMember[]` is fine for immutable objects. However, if you perform a destructive operation like the one above, there will be a breakdown.

In Erg, such code is rejected thanks to the ownership system.

```python,compile_fail
@Inheritable
NormalMember = Class()
VIPMember = Inherit NormalMember

vip_area as List!(VIPMember, _) = ![]
normal_area as List!(NormalMember, _) = vip_area

normal_area.push! NormalMember.new()
print! vip_area # MoveError: vip_area was moved
```

However, it can be inconvenient for an object to be owned by only one place.
For this reason, Erg has a type `SharedCell!T!`, which represents a shared state.

> __Note__: `SharedCell!` is not implemented yet. The rest of this section describes its design.

```python,checker_ignore
$p1 = SharedCell!.new(!1)
$p2 = $p1.mirror!()
$p3 = SharedCell!.new(!1)
# If $p1 == $p2, a comparison of the content type Int!
assert $p1 == $p2
assert $p1 == $p3
# Check if $p1 and $p2 point to the same thing with `.addr!`.
assert $p1.addr!() == $p2.addr!()
assert $p1.addr!() != $p3.addr!()
$p1.add! 1
assert $p1 == 2
assert $p2 == 2
assert $p3 == 1
```

Objects of type `SharedCell!` must be prefixed with `$`. Also, by their nature, they cannot be constants.

The `SharedCell! T!` type is also a subtype of `T!` and can call methods of type `T!`. The only methods specific to the `SharedCell!T!` type are `.addr!`, `.mirror!` and `.try_take`.

An important fact is that `SharedCell! T!` is non-variant, i.e., no inclusions are defined for different type arguments.

```python,checker_ignore
$vip_area = SharedCell!.new(vip_area) # vip_area: List!(VIPMember, _)
$normal_area: SharedCell!(List!(NormalMember, _)) = $vip_area.mirror!() # TypeError: expected SharedCell!(List!(NormalMember, _)), but got SharedCell!(List!(VIPMember, _))
# hint: SharedCell!(T) is non-variant, which means it cannot have a supertype or a subtype.
```

However, the following code has no problem. In the last line, it's the `VIPMember` argument that has been type converted.

```python,checker_ignore
$normal_area = SharedCell!.new(normal_area) # normal_area: List!(NormalMember, _)
$normal_area.push!(NormalMember.new()) # OK
$normal_area.push!(VIPMember.new()) # OK
```
