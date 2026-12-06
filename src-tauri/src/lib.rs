//! Desktop shell for the K-12 tutor.
//!
//! The window talks only to these commands. The commands talk only to the
//! tutor engine and to a llama.cpp server on 127.0.0.1. Nothing goes online.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{Manager, RunEvent, State};
use tokio::sync::Mutex;
use tutor_core::hardware::{choose_tier, HardwareInfo, Tier};
use tutor_core::llm::LlamaServer;
use tutor_core::models::{Manifest, ModelChoice};
use tutor_core::prompt::{Language, LessonContext};
use tutor_core::safety::KeywordSafety;
use tutor_core::tutor::{Session, TurnOutcome};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Full path to llama-server (llama-server.exe on Windows).
    pub llama_server_path: String,
    /// Full path to the .gguf model file.
    pub model_path: String,
    pub port: u16,
    pub grade: u8,
    pub language: Language,
    /// Shown with the care message, e.g. "Ms. Lee, school counselor, room 12".
    pub school_help_line: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            llama_server_path: String::new(),
            model_path: String::new(),
            port: 8080,
            grade: 6,
            language: Language::English,
            school_help_line: String::new(),
        }
    }
}

#[derive(Default)]
struct AppState {
    settings: Mutex<Settings>,
    session: Mutex<Option<Session<KeywordSafety>>>,
    server: std::sync::Mutex<Option<Child>>,
}

fn settings_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("settings.json"))
}

fn base_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

fn detect_hardware() -> HardwareInfo {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    HardwareInfo {
        total_memory_bytes: sys.total_memory(),
        cpu_cores: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        // This build is 64-bit only; a 32-bit system cannot load it at all.
        is_64_bit: cfg!(target_pointer_width = "64"),
    }
}

#[derive(Serialize)]
struct HardwareProfile {
    hardware: HardwareInfo,
    memory_gb: f64,
    tier: Option<Tier>,
    tier_label: Option<String>,
    unsupported_message: Option<String>,
    recommended_model: Option<ModelChoice>,
}

#[tauri::command]
fn hardware_profile() -> HardwareProfile {
    let hw = detect_hardware();
    let memory_gb = (hw.total_memory_gb() * 10.0).round() / 10.0;
    match choose_tier(&hw) {
        Ok(tier) => HardwareProfile {
            recommended_model: Manifest::default_manifest().for_tier(tier).cloned(),
            tier: Some(tier),
            tier_label: Some(tier.label().to_string()),
            unsupported_message: None,
            memory_gb,
            hardware: hw,
        },
        Err(why) => HardwareProfile {
            unsupported_message: Some(why.message()),
            tier: None,
            tier_label: None,
            recommended_model: None,
            memory_gb,
            hardware: hw,
        },
    }
}

#[tauri::command]
async fn get_settings(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<Settings, String> {
    let path = settings_file(&app)?;
    let loaded = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .unwrap_or_default();
    *state.settings.lock().await = loaded.clone();
    Ok(loaded)
}

#[tauri::command]
async fn save_settings(app: tauri::AppHandle, state: State<'_, AppState>, settings: Settings) -> Result<(), String> {
    let path = settings_file(&app)?;
    let json = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())?;
    *state.settings.lock().await = settings;
    Ok(())
}

/// Make sure a model server is running on this computer: reuse one that is
/// already up (handy for testing), otherwise start llama-server.
#[tauri::command]
async fn start_model(state: State<'_, AppState>) -> Result<String, String> {
    let s = state.settings.lock().await.clone();
    let server = LlamaServer::new(&base_url(s.port)).map_err(|e| e.to_string())?;
    if server.healthy().await {
        return Ok("Connected to the model that is already running.".into());
    }
    if s.llama_server_path.is_empty() || s.model_path.is_empty() {
        return Err("Choose the llama-server program and the model file in Settings first.".into());
    }
    for (label, p) in [("llama-server", &s.llama_server_path), ("model", &s.model_path)] {
        if !std::path::Path::new(p).exists() {
            return Err(format!("The {label} file was not found: {p}"));
        }
    }

    let hw = detect_hardware();
    let threads = (hw.cpu_cores / 2).max(2).to_string();
    let mut cmd = Command::new(&s.llama_server_path);
    cmd.args([
        "-m", &s.model_path,
        "--host", "127.0.0.1",
        "--port", &s.port.to_string(),
        "-c", "4096",
        "-t", &threads,
        "--jinja",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd.spawn().map_err(|e| format!("Could not start llama-server: {e}"))?;
    *state.server.lock().unwrap() = Some(child);

    // Loading a model from disk can take a minute on an older laptop.
    for _ in 0..180 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if server.healthy().await {
            return Ok("The tutor model is ready.".into());
        }
        if let Some(child) = state.server.lock().unwrap().as_mut() {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("llama-server stopped while loading ({status}). Check that the model file is complete."));
            }
        }
    }
    Err("The model took longer than 3 minutes to load.".into())
}

#[derive(Deserialize)]
struct NewProblem {
    subject: String,
    problem: String,
    #[serde(default)]
    expected_answer: Option<String>,
}

#[tauri::command]
async fn start_problem(state: State<'_, AppState>, req: NewProblem) -> Result<TurnOutcome, String> {
    let s = state.settings.lock().await.clone();
    let server = LlamaServer::new(&base_url(s.port)).map_err(|e| e.to_string())?;
    let ctx = LessonContext {
        grade: s.grade,
        language: s.language.clone(),
        subject: req.subject,
        standard: None,
        problem: req.problem,
        expected_answer: req.expected_answer.filter(|a| !a.trim().is_empty()),
        sources: vec![],
    };
    let help = Some(s.school_help_line).filter(|h| !h.trim().is_empty());
    let mut session = Session::new(ctx, KeywordSafety, help);
    let out = session.open(&server).await.map_err(|e| e.to_string())?;
    *state.session.lock().await = Some(session);
    Ok(out)
}

#[tauri::command]
async fn send_message(state: State<'_, AppState>, text: String) -> Result<TurnOutcome, String> {
    let port = state.settings.lock().await.port;
    let server = LlamaServer::new(&base_url(port)).map_err(|e| e.to_string())?;
    let mut guard = state.session.lock().await;
    let session = guard.as_mut().ok_or("Start a problem first.")?;
    session.respond(&server, &text).await.map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            hardware_profile,
            get_settings,
            save_settings,
            start_model,
            start_problem,
            send_message
        ])
        .build(tauri::generate_context!())
        .expect("error while building the app");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            // Stop the model server we started, so it does not keep using memory.
            if let Some(mut child) = handle.state::<AppState>().server.lock().unwrap().take() {
                let _ = child.kill();
            }
        }
    });
}
