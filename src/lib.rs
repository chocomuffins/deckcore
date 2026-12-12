//! Shared Steam Deck core: frame-time capture and performance controls.
//!
//! Scaffolding only. The types and traits are in place; no hardware access yet.

pub mod controls;
pub mod error;
pub mod frametime;

#[cfg(feature = "write")]
pub use controls::WriteControls;
pub use controls::{ReadControls, Scaling, ScalingFilter, Settings};
pub use error::{Error, Result};
pub use frametime::{FrameSample, FrameSource};
