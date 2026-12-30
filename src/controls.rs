use std::path::Path;

use crate::sysfs::{DeckGpu, HWMON_ROOT};
use crate::{Error, Result};

/// Placeholder TDP limits in milliwatts. Confirm against the device before writing.
pub const TDP_MIN_MW: u32 = 3_000;
pub const TDP_MAX_MW: u32 = 15_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalingFilter {
    Linear,
    Nearest,
    Fsr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scaling {
    /// Render resolution in pixels, before upscaling.
    pub width: u32,
    pub height: u32,
    pub filter: ScalingFilter,
}

/// How the GPU clock is managed. A fixed clock is a range with equal ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuClock {
    /// The driver picks the clock from the load.
    Auto,
    /// The driver picks the clock within manual limits.
    Range { min_mhz: u32, max_mhz: u32 },
}

/// `None` means "unknown" when read and "leave unchanged" when written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settings {
    pub tdp_mw: Option<u32>,
    pub gpu_clock: Option<GpuClock>,
    pub fps_cap: Option<u32>,
    pub scaling: Option<Scaling>,
}

impl Settings {
    /// Checks TDP only for now.
    pub fn validate(&self) -> Result<()> {
        match self.tdp_mw {
            Some(value) if !(TDP_MIN_MW..=TDP_MAX_MW).contains(&value) => Err(Error::OutOfRange {
                what: "TDP (mW)",
                value,
                min: TDP_MIN_MW,
                max: TDP_MAX_MW,
            }),
            _ => Ok(()),
        }
    }
}

pub trait ReadControls {
    fn read(&self) -> Result<Settings>;
}

#[cfg(feature = "write")]
pub trait WriteControls: ReadControls {
    /// Implementations must call [`Settings::validate`] before touching hardware.
    fn write(&mut self, settings: &Settings) -> Result<()>;
}

/// The on-device controls. Reads TDP and GPU clock; the fps cap and scaling always read
/// as `None` for now, and writing is not implemented.
pub struct DeckControls;

impl ReadControls for DeckControls {
    fn read(&self) -> Result<Settings> {
        let gpu = DeckGpu::find(Path::new(HWMON_ROOT))?;
        Ok(Settings {
            tdp_mw: gpu.tdp_mw()?,
            gpu_clock: gpu.gpu_clock()?,
            ..Default::default()
        })
    }
}

#[cfg(feature = "write")]
impl WriteControls for DeckControls {
    fn write(&mut self, settings: &Settings) -> Result<()> {
        settings.validate()?;
        Err(Error::NotImplemented("writing controls"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tdp_outside_limits() {
        let tdp = |mw| Settings {
            tdp_mw: Some(mw),
            ..Default::default()
        };
        assert!(tdp(TDP_MIN_MW).validate().is_ok());
        assert!(tdp(TDP_MAX_MW).validate().is_ok());
        assert!(tdp(TDP_MIN_MW - 1).validate().is_err());
        assert!(tdp(TDP_MAX_MW + 1).validate().is_err());
    }
}
