# koto_bytecode

The compiler of Koto (https://koto.dev), version 0.16.1 from crates.io, MIT licensed, by
Ian Hobson. It is copied because of one fault:

- A function whose last statement is a loop, with a `return` at the end of the loop, had no end of its
  own. If the loop came to its end, what follows in memory was run, which could end the process.
  Now only a `return` that is the last statement of the function itself counts.

To take a newer version, see if it still has the fault: `app/tests/koto.rs` tells.
