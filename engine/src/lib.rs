//! The shared simulation engine. swipely's Kotlin engine is the reference: each part here is a port
//! that must reproduce swipely's traces (`engine/spec`). No platform code.

pub mod bank;
pub mod blocks;
pub mod body;
pub mod click;
pub mod feedback;
pub mod fluid;
pub mod frame;
pub mod governor;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod host;
pub mod jm;
pub mod link;
pub mod look;
pub mod material;
pub mod pack;
pub mod physics;
pub mod play;
pub mod pushes;
pub mod sdf;
pub mod slosh;
pub mod sound;
pub mod taps;
pub mod trail;
pub mod tune;
