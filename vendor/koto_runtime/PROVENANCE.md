# koto_runtime

The runtime of Koto (https://koto.dev), version 0.16.1 from crates.io, MIT licensed, by
Ian Hobson. It is copied because Lohko needs these changes:

- `limits.rs`: `allow(steps)` and `left()`. A script stops after so many instructions, at the
  same one on every machine, and `catch` can't prevent it. 1000 functions can wait for each
  other, and 32 calls from native functions back into scripts.
- Native functions keep to the same limit: each value of an iterator costs a step, and so does
  each element or 16 bytes of text that a call adds. What an iterator says of its length is not
  believed when room is set aside.
- `limits::fix` makes all that a value holds unchangeable. Scripts change lists and maps through
  `change()`, which can fail, and no longer while a function of theirs runs in the middle of it.
  This ended the process.
- Values deep within each other are errors when compared, copied or written, and are dropped
  without one call for each level.
- Sorting is our own, as Rust's may panic if a script compares in ways that contradict each other.
- `x.name = value` is an error for objects. It changed the methods of all of that type.
- `koto.hash` is gone, as it differs between machines. `split ''` is an error; it never ended.
- `KotoVmSettings::sources` gives the text of modules. `import` never looks on the disk.
- Sines, powers and the like come from `libm`, to be the same on every machine.
- `x %= 0` gives something that is not a number, as `x % 0` does. It ended the process.
- The interpreter reads names in place for dot access and moves a value out of a register
  without extending the stack. The instruction match runs in the main loop.
- Its tests are not copied.

To take a newer version, copy it here and make the changes again. `app/tests/koto.rs` tells
whether they work.
