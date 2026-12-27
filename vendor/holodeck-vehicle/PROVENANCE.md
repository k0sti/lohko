# holodeck-vehicle

All of `src/` but `lib.rs` and `world.rs` is from `vehicle/src/` of the Holodeck repository
(`k0sti/holodeck`, private) at `63e675ab11791a0c9bccdd8c71789c89d5891483`. Left out are
`props.rs`, `scene.rs`, `shapes.rs` and `system.rs`, which put cars into Holodeck's own world.

There, a car drives in a world from another crate. Here, `world.rs` has the few calls of it that a
car makes, for a physics world that belongs to someone else. `just vendor-car` makes the files
look for it in this crate, which is all that it changes.

Do not change the files that are copied: change them in Holodeck, then run `just vendor-car REV`.
