# koto_runtime

The runtime of Koto (https://koto.dev), version 0.16.1 from crates.io, MIT licensed, by
Ian Hobson. It is copied because ATOM needs these changes:

- `limits.rs`: `allow(steps)` and `left()`. A script stops after so many instructions, at the
  same one on every machine, and `catch` can't prevent it. 1000 functions can wait for each
  other, and 32 calls from native functions back into scripts.
- `KotoVmSettings::sources` gives the text of modules. `import` never looks on the disk.
- Sines, powers and the like come from `libm`, to be the same on every machine.
- `x %= 0` gives something that is not a number, as `x % 0` does. It ended the process.
- Its tests are not copied.

To take a newer version, copy it here and make the changes again. `app/tests/koto.rs` tells
whether they work.
