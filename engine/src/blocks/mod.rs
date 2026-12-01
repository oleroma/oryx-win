//! The engine's building blocks (see `engine/BLOCKS.md`): shapes, stuff, pushers and outputs that
//! a recipe snaps together. swipely's liquid (`fluid.rs`) runs on them, bit for bit
//! with swipely's reference scenes.

// The blocks keep fluid.rs's loops as they were, so swipely's numbers stay bit for bit.
#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::manual_range_contains
)]

pub mod field;
pub mod grid;
pub mod look;
pub mod push;
pub mod shape;
pub mod sim;
