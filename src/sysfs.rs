//! Reads the Deck's power and clock settings from the amdgpu driver in sysfs.
//!
//! Paths take a hwmon root so tests can run on any machine against a fake tree.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::controls::GpuClock;
use crate::{Error, Result};

pub(crate) const HWMON_ROOT: &str = "/sys/class/hwmon";

/// amdgpu's hwmon directory on the Deck.
pub(crate) struct DeckGpu {
    hwmon: PathBuf,
}

impl DeckGpu {
    /// hwmon numbering can change between boots, so match on content. amdgpu labels
    /// `power1` as `slowPPT` only on Van Gogh, the Deck's APU family.
    pub(crate) fn find(root: &Path) -> Result<Self> {
        let not_found = || io::Error::new(ErrorKind::NotFound, "no Steam Deck GPU found in hwmon");
        let entries = match fs::read_dir(root) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Err(not_found().into()),
            entries => entries?,
        };
        for entry in entries {
            let hwmon = entry?.path();
            if read_optional(&hwmon.join("name"))?.as_deref() == Some("amdgpu")
                && read_optional(&hwmon.join("power1_label"))?.as_deref() == Some("slowPPT")
            {
                return Ok(Self { hwmon });
            }
        }
        Err(not_found().into())
    }

    /// The sustained (slow PPT) limit. sysfs reports microwatts.
    pub(crate) fn tdp_mw(&self) -> Result<Option<u32>> {
        let Some(text) = read_optional(&self.hwmon.join("power1_cap"))? else {
            return Ok(None);
        };
        let microwatts: u64 = text.parse().map_err(|_| invalid("power1_cap", &text))?;
        u32::try_from(microwatts / 1_000)
            .map(Some)
            .map_err(|_| invalid("power1_cap", &text))
    }

    /// `None` in the driver's other modes, such as its fixed profiling clocks.
    pub(crate) fn gpu_clock(&self) -> Result<Option<GpuClock>> {
        let device = self.hwmon.join("device");
        match read_optional(&device.join("power_dpm_force_performance_level"))?.as_deref() {
            Some("auto") => return Ok(Some(GpuClock::Auto)),
            Some("manual") => {}
            _ => return Ok(None),
        }
        let Some(table) = read_optional(&device.join("pp_od_clk_voltage"))? else {
            return Ok(None);
        };
        // Empty if the level left manual between the two reads.
        if table.is_empty() {
            return Ok(None);
        }
        let (min_mhz, max_mhz) =
            parse_sclk(&table).ok_or_else(|| invalid("pp_od_clk_voltage", &table))?;
        Ok(Some(GpuClock::Range { min_mhz, max_mhz }))
    }
}

/// Finds the min and max under `OD_SCLK:`. `CCLK_RANGE` rows (CPU cores) look the same,
/// so only the two lines right after the header count.
fn parse_sclk(table: &str) -> Option<(u32, u32)> {
    let mut lines = table.lines().map(str::trim);
    lines.find(|line| *line == "OD_SCLK:")?;
    let min = parse_mhz(lines.next()?.strip_prefix("0:")?)?;
    let max = parse_mhz(lines.next()?.strip_prefix("1:")?)?;
    Some((min, max))
}

fn parse_mhz(text: &str) -> Option<u32> {
    text.trim().strip_suffix("Mhz")?.parse().ok()
}

fn read_optional(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text.trim().to_owned())),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn invalid(file: &str, text: &str) -> Error {
    io::Error::new(
        ErrorKind::InvalidData,
        format!("unexpected {file} contents: {text:?}"),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fake hwmon tree, removed on drop.
    struct FakeSysfs(PathBuf);

    impl FakeSysfs {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("deckcore-{}-{id}", std::process::id()));
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        /// An unrelated sensor plus a Deck GPU.
        fn deck() -> Self {
            let fake = Self::new();
            fake.set("hwmon0/name", "nvme\n");
            fake.set("hwmon4/name", "amdgpu\n");
            fake.set("hwmon4/power1_label", "slowPPT\n");
            fake
        }

        fn set(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn set_clocks(&self, level: &str, table: &str) {
            self.set(
                "hwmon4/device/power_dpm_force_performance_level",
                &format!("{level}\n"),
            );
            self.set("hwmon4/device/pp_od_clk_voltage", table);
        }

        fn gpu(&self) -> DeckGpu {
            DeckGpu::find(&self.0).unwrap()
        }
    }

    impl Drop for FakeSysfs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Same layout as `vangogh_print_clk_levels` in the kernel.
    fn clock_table(min: u32, max: u32) -> String {
        format!(
            "OD_SCLK:\n0: {min:>10}Mhz\n1: {max:>10}Mhz\n\
             CCLK_RANGE in Core0:\n0:       1400Mhz\n1:       3500Mhz\n\
             OD_RANGE:\nSCLK:     200Mhz       1600Mhz\nCCLK:    1400Mhz       3500Mhz\n"
        )
    }

    fn is_io(err: Error, kind: ErrorKind) -> bool {
        matches!(err, Error::Io(err) if err.kind() == kind)
    }

    #[test]
    fn converts_tdp_to_milliwatts() {
        let fake = FakeSysfs::deck();
        fake.set("hwmon4/power1_cap", "15000000\n");
        assert_eq!(fake.gpu().tdp_mw().unwrap(), Some(15_000));
    }

    #[test]
    fn missing_files_are_unknown() {
        let gpu_tree = FakeSysfs::deck();
        assert_eq!(gpu_tree.gpu().tdp_mw().unwrap(), None);
        assert_eq!(gpu_tree.gpu().gpu_clock().unwrap(), None);
    }

    #[test]
    fn malformed_files_are_errors() {
        let fake = FakeSysfs::deck();
        fake.set("hwmon4/power1_cap", "lots\n");
        fake.set_clocks("manual", "OD_SCLK:\n0: fast\n");
        assert!(is_io(
            fake.gpu().tdp_mw().unwrap_err(),
            ErrorKind::InvalidData
        ));
        assert!(is_io(
            fake.gpu().gpu_clock().unwrap_err(),
            ErrorKind::InvalidData
        ));
    }

    #[test]
    fn reads_automatic_and_manual_gpu_clocks() {
        let fake = FakeSysfs::deck();
        let table = clock_table(200, 1100);
        let range = GpuClock::Range {
            min_mhz: 200,
            max_mhz: 1100,
        };
        for (level, table, expected) in [
            ("manual", table.as_str(), Some(range)),
            ("manual", "", None),
            ("auto", table.as_str(), Some(GpuClock::Auto)),
            ("profile_peak", table.as_str(), None),
        ] {
            fake.set_clocks(level, table);
            assert_eq!(fake.gpu().gpu_clock().unwrap(), expected, "{level}");
        }
    }

    #[test]
    fn rejects_other_machines() {
        let fake = FakeSysfs::new();
        let find = |root: &Path| DeckGpu::find(root).err().unwrap();
        assert!(is_io(find(&fake.0.join("missing")), ErrorKind::NotFound));

        // A desktop Radeon: same driver, different label.
        fake.set("hwmon1/name", "amdgpu\n");
        fake.set("hwmon1/power1_label", "PPT\n");
        assert!(is_io(find(&fake.0), ErrorKind::NotFound));
    }
}
