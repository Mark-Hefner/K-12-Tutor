//! Finding a model file that is already on the computer.
//!
//! Schools and families often have model files from other AI tools. Before
//! asking anyone to download 3 GB, the app looks in the usual places and
//! picks the best match for the recommended model.

use std::path::{Path, PathBuf};

use crate::models::ModelChoice;

/// Files outside this size range are not a usable 4B chat model (too small
/// means a tiny model or a vision projector, too big means it will not fit
/// in 8 GB alongside everything else).
const MIN_BYTES: u64 = 1_500_000_000;
const MAX_BYTES: u64 = 6_500_000_000;

/// How well a file name matches what we want; `None` means not usable.
pub fn score_file_name(name: &str, size_bytes: u64, choice: &ModelChoice) -> Option<u32> {
    let lower = name.to_lowercase();
    if !lower.ends_with(".gguf") || lower.contains("mmproj") {
        return None;
    }
    if !(MIN_BYTES..=MAX_BYTES).contains(&size_bytes) {
        return None;
    }
    // Multi-part files ("-00001-of-00003") need all parts; skip them.
    if lower.contains("-of-0") {
        return None;
    }
    if lower == choice.file.to_lowercase() {
        return Some(100);
    }
    let compact: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    for (rank, pattern) in choice.match_patterns.iter().enumerate() {
        let p: String = pattern.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        if !p.is_empty() && compact.contains(&p) {
            // Earlier patterns are preferred; 4-bit files are preferred.
            let base = 90u32.saturating_sub(10 * rank as u32);
            let quant_bonus = if compact.contains("q4km") { 5 } else if compact.contains("q4") { 3 } else { 0 };
            // Fine-tunes for other jobs (coding agents, roleplay) are a poor fit.
            let off_task = ["coder", "agentic", "roleplay", "abliterated", "uncensored"]
                .iter()
                .any(|w| compact.contains(w));
            if off_task {
                return None;
            }
            return Some(base + quant_bonus);
        }
    }
    None
}

/// Folders worth searching, in order. `home` is the user's home folder;
/// `drives` are drive roots such as `D:\` (Windows only).
pub fn candidate_dirs(home: Option<&Path>, app_models: Option<&Path>, drives: &[PathBuf]) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(m) = app_models {
        v.push(m.to_path_buf());
    }
    if let Some(h) = home {
        for sub in [
            "models",
            "Downloads",
            "Documents/models",
            ".lmstudio/models",
            ".cache/lm-studio/models",
            ".cache/llama.cpp",
            "AppData/Local/llama.cpp",
            "AI",
        ] {
            v.push(h.join(sub));
        }
    }
    for d in drives {
        for sub in ["AI", "models", "LLM", "llm", "llama.cpp"] {
            v.push(d.join(sub));
        }
    }
    v
}

/// Walk `dirs` (to `max_depth` levels, at most `max_entries` entries in
/// total so a huge drive cannot stall start-up) and return the best match.
pub fn find_best(dirs: &[PathBuf], choice: &ModelChoice, max_depth: usize, max_entries: usize) -> Option<PathBuf> {
    let mut best: Option<(u32, PathBuf)> = None;
    let mut seen = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = dirs.iter().rev().map(|d| (d.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > max_entries {
                return best.map(|(_, p)| p);
            }
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                // Skip folders that are large and never hold chat models.
                let skip = name.starts_with('.') && depth > 0
                    || ["node_modules", "venv", ".venv", "__pycache__", "windows", "$recycle.bin", "checkpoints", "loras", "vae"]
                        .contains(&name.as_str());
                if depth < max_depth && !skip {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file() {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let name = entry.file_name().to_string_lossy().to_string();
                if let Some(score) = score_file_name(&name, size, choice) {
                    if best.as_ref().map_or(true, |(b, _)| score > *b) {
                        best = Some((score, path));
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn choice() -> ModelChoice {
        ModelChoice {
            display_name: "Qwen3.5 4B".into(),
            file: "Qwen_Qwen3.5-4B-Q4_K_M.gguf".into(),
            context_tokens: 4096,
            threads_hint: 4,
            alternative_file: None,
            match_patterns: vec!["qwen3.5-4b".into(), "gemma-4-e4b".into()],
            download_url: None,
            sha256: None,
        }
    }

    #[test]
    fn exact_file_wins() {
        assert_eq!(score_file_name("Qwen_Qwen3.5-4B-Q4_K_M.gguf", 3 * GB, &choice()), Some(100));
    }

    #[test]
    fn similar_names_match() {
        assert!(score_file_name("qwen3.5-4b-instruct-q4_k_m.gguf", 3 * GB, &choice()).is_some());
        assert!(score_file_name("Qwen3_5-4B-Q4_K_M.gguf", 3 * GB, &choice()).is_some());
        assert!(score_file_name("gemma-4-E4B-it-Q4_K_M.gguf", 4 * GB, &choice()).is_some());
    }

    #[test]
    fn preferred_model_beats_alternative() {
        let q = score_file_name("qwen3.5-4b-q4_k_m.gguf", 3 * GB, &choice()).unwrap();
        let g = score_file_name("gemma-4-e4b-it-q4_k_m.gguf", 4 * GB, &choice()).unwrap();
        assert!(q > g);
    }

    #[test]
    fn rejects_unusable_files() {
        assert_eq!(score_file_name("mmproj-qwen3.5-4b-f16.gguf", 2 * GB, &choice()), None);
        assert_eq!(score_file_name("qwen3.5-4b-q4_k_m.gguf", 500_000_000, &choice()), None);
        assert_eq!(score_file_name("qwen3.5-4b-agentic-coder-q4_k_m.gguf", 3 * GB, &choice()), None);
        assert_eq!(score_file_name("llama-3-8b.gguf", 5 * GB, &choice()), None);
        assert_eq!(score_file_name("qwen3.5-4b.safetensors", 3 * GB, &choice()), None);
    }

    #[test]
    fn finds_model_in_nested_folder() {
        let root = std::env::temp_dir().join(format!("k12-search-{}", std::process::id()));
        let nested = root.join("AI").join("Inference Engine").join("models");
        std::fs::create_dir_all(&nested).unwrap();
        let target = nested.join("qwen3.5-4b-instruct-q4_k_m.gguf");
        // A sparse file of the right size, so the test does not write 3 GB.
        let f = std::fs::File::create(&target).unwrap();
        f.set_len(3 * GB).unwrap();
        let small = nested.join("qwen3.5-0.8b-q4_k_m.gguf");
        std::fs::File::create(&small).unwrap().set_len(GB / 2).unwrap();

        let found = find_best(&[root.join("AI")], &choice(), 4, 10_000);
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(found, Some(target));
    }

    #[test]
    fn candidate_dirs_include_drive_ai_folders() {
        let dirs = candidate_dirs(Some(Path::new("/home/kid")), None, &[PathBuf::from("D:\\")]);
        assert!(dirs.iter().any(|d| d.ends_with("AI") && d.starts_with("D:\\")));
        assert!(dirs.iter().any(|d| d.ends_with("Downloads")));
    }
}
