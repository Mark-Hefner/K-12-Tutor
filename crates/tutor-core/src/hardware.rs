//! Hardware tiers.
//!
//! The installer measures the computer on first run and picks one of three
//! tiers. The tier decides which model file is loaded. Tier names and RAM
//! minimums match the project plan: Basic (4 GB), Standard (8 GB), Full (16 GB,
//! or any Apple Silicon Mac).

use serde::{Deserialize, Serialize};

/// What the app knows about the computer it runs on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareInfo {
    /// Total installed memory in bytes.
    pub total_memory_bytes: u64,
    /// Logical CPU cores.
    pub cpu_cores: usize,
    /// "windows", "macos" or "linux".
    pub os: String,
    /// "x86_64" or "aarch64".
    pub arch: String,
    /// True when the operating system is 64-bit.
    pub is_64_bit: bool,
}

impl HardwareInfo {
    pub fn total_memory_gb(&self) -> f64 {
        self.total_memory_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn is_apple_silicon(&self) -> bool {
        self.os == "macos" && self.arch == "aarch64"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Basic,
    Standard,
    Full,
}

impl Tier {
    pub fn label(self) -> &'static str {
        match self {
            Tier::Basic => "Basic",
            Tier::Standard => "Standard",
            Tier::Full => "Full",
        }
    }
}

/// Why a computer cannot run the tutor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "reason")]
pub enum Unsupported {
    NotSixtyFourBit,
    TooLittleMemory { gb: u32 },
}

impl Unsupported {
    pub fn message(&self) -> String {
        match self {
            Unsupported::NotSixtyFourBit => {
                "This computer runs a 32-bit system. The tutor needs 64-bit Windows 10 or later, or a Mac."
                    .to_string()
            }
            Unsupported::TooLittleMemory { gb } => format!(
                "This computer has about {gb} GB of memory. The tutor needs at least 4 GB."
            ),
        }
    }
}

/// Machines report slightly less than their nominal memory (for example a
/// "4 GB" laptop may report 3.8 GB), so thresholds allow some slack.
const BASIC_MIN_GB: f64 = 3.5;
const STANDARD_MIN_GB: f64 = 7.0;
const FULL_MIN_GB: f64 = 14.5;

/// Pick the tier for a computer, or say why it is not supported.
pub fn choose_tier(hw: &HardwareInfo) -> Result<Tier, Unsupported> {
    if !hw.is_64_bit {
        return Err(Unsupported::NotSixtyFourBit);
    }
    let gb = hw.total_memory_gb();
    if gb < BASIC_MIN_GB {
        return Err(Unsupported::TooLittleMemory { gb: gb.round() as u32 });
    }
    // Apple Silicon shares fast memory with its GPU, so an 8 GB M1 runs the
    // Full model comfortably.
    if gb >= FULL_MIN_GB || (hw.is_apple_silicon() && gb >= STANDARD_MIN_GB) {
        return Ok(Tier::Full);
    }
    if gb >= STANDARD_MIN_GB {
        return Ok(Tier::Standard);
    }
    Ok(Tier::Basic)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    fn hw(gb: f64, os: &str, arch: &str) -> HardwareInfo {
        HardwareInfo {
            total_memory_bytes: (gb * GB as f64) as u64,
            cpu_cores: 4,
            os: os.into(),
            arch: arch.into(),
            is_64_bit: true,
        }
    }

    #[test]
    fn four_gb_windows_is_basic() {
        assert_eq!(choose_tier(&hw(3.8, "windows", "x86_64")), Ok(Tier::Basic));
    }

    #[test]
    fn eight_gb_windows_is_standard() {
        assert_eq!(choose_tier(&hw(7.8, "windows", "x86_64")), Ok(Tier::Standard));
    }

    #[test]
    fn eight_gb_intel_mac_is_standard() {
        assert_eq!(choose_tier(&hw(8.0, "macos", "x86_64")), Ok(Tier::Standard));
    }

    #[test]
    fn eight_gb_apple_silicon_is_full() {
        assert_eq!(choose_tier(&hw(8.0, "macos", "aarch64")), Ok(Tier::Full));
    }

    #[test]
    fn sixteen_gb_windows_is_full() {
        assert_eq!(choose_tier(&hw(15.7, "windows", "x86_64")), Ok(Tier::Full));
    }

    #[test]
    fn two_gb_is_unsupported() {
        assert_eq!(
            choose_tier(&hw(2.0, "windows", "x86_64")),
            Err(Unsupported::TooLittleMemory { gb: 2 })
        );
    }

    #[test]
    fn thirty_two_bit_is_unsupported() {
        let mut h = hw(8.0, "windows", "x86");
        h.is_64_bit = false;
        assert_eq!(choose_tier(&h), Err(Unsupported::NotSixtyFourBit));
    }
}
