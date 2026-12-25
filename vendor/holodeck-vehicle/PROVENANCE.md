# holodeck-vehicle

All of `src/` but `lib.rs` and `world.rs` is from `vehicle/src/` of the Holodeck repository
(`k0sti/holodeck`, private) at `63e675ab11791a0c9bccdd8c71789c89d5891483`, unchanged. Left out are
`props.rs`, `scene.rs`, `shapes.rs` and `system.rs`, which put cars into Holodeck's own world.

There, a car drives in the world of the crate `holodeck-sim`. Here, `world.rs` has the few calls
of it that a car makes, for a physics world that belongs to someone else. `lib.rs` lets the
files find it by the old name.

Do not change the files that are copied: change them in Holodeck, then run `just vendor-car REV`.
