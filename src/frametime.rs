use crate::{Error, Result};

/// One presented frame. Integer nanoseconds, so long captures lose no precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSample {
    /// Monotonic clock, not wall time.
    pub timestamp_ns: u64,
    pub frametime_ns: u64,
}

impl FrameSample {
    pub fn frametime_ms(&self) -> f64 {
        self.frametime_ns as f64 / 1e6
    }
}

pub trait FrameSource {
    /// Returns the frames presented since the previous call.
    fn poll(&mut self) -> Result<Vec<FrameSample>>;
}

/// Placeholder for the on-device capture source.
pub struct DeckFrameSource;

impl FrameSource for DeckFrameSource {
    fn poll(&mut self) -> Result<Vec<FrameSample>> {
        Err(Error::NotImplemented("frame-time capture"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_ns_to_ms() {
        let sample = FrameSample {
            timestamp_ns: 0,
            frametime_ns: 16_666_667,
        };
        assert!((sample.frametime_ms() - 16.666_667).abs() < 1e-9);
    }
}
