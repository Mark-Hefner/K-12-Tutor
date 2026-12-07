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
    /// Parts of file names that identify a suitable model already on the
    /// computer, best first. Matching ignores case and punctuation.
    #[serde(default)]
    pub match_patterns: Vec<String>,
    /// Where to download the model if none is found (Hugging Face only).
    #[serde(default)]
    pub download_url: Option<String>,
    /// SHA-256 of the downloaded file, checked before it is used.
    #[serde(default)]
    pub sha256: Option<String>,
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
        for t in [Tier::Standard, Tier::Full] {
            let c = m.for_tier(t).expect("tier present");
            assert!(c.file.ends_with(".gguf"));
        }
    }

    #[test]
    fn downloads_are_https_from_hugging_face_with_checksums() {
        let m = Manifest::default_manifest();
        for t in [Tier::Standard, Tier::Full] {
            let c = m.for_tier(t).unwrap();
            let url = c.download_url.as_deref().unwrap();
            assert!(url.starts_with("https://huggingface.co/"), "{url}");
            assert!(url.ends_with(&c.file));
            assert_eq!(c.sha256.as_deref().unwrap().len(), 64);
        }
    }

    #[test]
    fn standard_uses_the_4b_model() {
        let m = Manifest::default_manifest();
        assert!(m.for_tier(Tier::Standard).unwrap().file.to_lowercase().contains("4b"));
    }
}
