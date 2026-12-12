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

/// `None` means "unknown" when read and "leave unchanged" when written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settings {
    pub tdp_mw: Option<u32>,
    pub gpu_clock_mhz: Option<u32>,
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

/// Placeholder for the on-device controls.
pub struct DeckControls;

impl ReadControls for DeckControls {
    fn read(&self) -> Result<Settings> {
        Err(Error::NotImplemented("reading controls"))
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
