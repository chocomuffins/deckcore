//! Shared Steam Deck core: frame-time capture and performance controls.
//!
//! Frame times, TDP and GPU clock can be read. Everything else that touches hardware is still a stub.

pub mod controls;
pub mod error;
pub mod frametime;
#[cfg(unix)]
mod gamescope;
mod sysfs;

#[cfg(feature = "write")]
pub use controls::WriteControls;
pub use controls::{GpuClock, ReadControls, Scaling, ScalingFilter, Settings};
pub use error::{Error, Result};
pub use frametime::{DeckFrameSource, FrameSample, FrameSource};
