//! Model manifest: which GGUF file each tier loads.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::hardware::Tier;

/// The manifest shipped with the app (`models/models.json`).
pub const DEFAULT_MANIFEST: &str = include_str!("../../../models/models.json");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelChoice {
    pub display_name: String,
    pub file: String,
    pub context_tokens: u32,
    pub threads_hint: u32,
    #[serde(default)]
    pub alternative_file: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    tiers: HashMap<Tier, ModelChoice>,
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn default_manifest() -> Self {
        Self::parse(DEFAULT_MANIFEST).expect("bundled models.json is valid")
    }

    pub fn for_tier(&self, tier: Tier) -> Option<&ModelChoice> {
        self.tiers.get(&tier)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_manifest_covers_every_tier() {
        let m = Manifest::default_manifest();
        for t in [Tier::Basic, Tier::Standard, Tier::Full] {
            let c = m.for_tier(t).expect("tier present");
            assert!(c.file.ends_with(".gguf"));
        }
    }

    #[test]
    fn standard_uses_the_4b_model() {
        let m = Manifest::default_manifest();
        assert!(m.for_tier(Tier::Standard).unwrap().file.contains("4b"));
    }
}
