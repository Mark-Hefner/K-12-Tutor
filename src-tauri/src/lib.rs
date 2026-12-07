//! Desktop shell for the K-12 tutor.
//!
//! The window talks only to these commands. The commands talk only to the
//! tutor engine and to a llama.cpp server on 127.0.0.1. The one exception is
//! the optional first-run model download from huggingface.co, which sends no
//! student data.

mod setup;

use std::path::{Path, PathBuf};
use std::process::Child;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, RunEvent, State};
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
    /// Set once the student has picked their grade and language.
    pub profile_done: bool,
    pub grade: u8,
    pub language: Language,
    /// Shown with the care message, e.g. "Ms. Lee, school counselor, room 12".
    pub school_help_line: String,
    /// Advanced: a different llama-server program. Empty = the one bundled with the app.
    pub llama_server_path: String,
    /// The model file in use. Found or downloaded automatically when empty.
    pub model_path: String,
    pub port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            profile_done: false,
            grade: 6,
            language: Language::English,
            school_help_line: String::new(),
            llama_server_path: String::new(),
            model_path: String::new(),
            port: 8080,
        }
    }
}

#[derive(Default)]
struct AppState {
    settings: Mutex<Settings>,
    session: Mutex<Option<Session<KeywordSafety>>>,
    server: std::sync::Mutex<Option<Child>>,
    /// Held while setup runs, so two setups never start two servers.
    setup_lock: Mutex<()>,
}

fn settings_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("settings.json"))
}

fn write_settings(app: &tauri::AppHandle, s: &Settings) -> Result<(), String> {
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(settings_file(app)?, json).map_err(|e| e.to_string())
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

fn model_for(hw: &HardwareInfo) -> Result<(Tier, ModelChoice), String> {
    let tier = choose_tier(hw).map_err(|why| why.message())?;
    let choice = Manifest::default_manifest()
        .for_tier(tier)
        .cloned()
        .ok_or("No model is listed for this computer.")?;
    Ok((tier, choice))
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
    match model_for(&hw) {
        Ok((tier, choice)) => HardwareProfile {
            recommended_model: Some(choice),
            tier: Some(tier),
            tier_label: Some(tier.label().to_string()),
            unsupported_message: None,
            memory_gb,
            hardware: hw,
        },
        Err(msg) => HardwareProfile {
            unsupported_message: Some(msg),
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
    let loaded = std::fs::read_to_string(settings_file(&app)?)
        .ok()
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .unwrap_or_default();
    *state.settings.lock().await = loaded.clone();
    Ok(loaded)
}

#[tauri::command]
async fn save_settings(app: tauri::AppHandle, state: State<'_, AppState>, settings: Settings) -> Result<(), String> {
    write_settings(&app, &settings)?;
    *state.settings.lock().await = settings;
    Ok(())
}

/// What the start screen should show.
#[derive(Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
enum SetupState {
    Ready { message: String },
    /// No model on the computer; offer the one-click download.
    NeedsDownload { model: String, size_gb: f64 },
    Unsupported { message: String },
    Error { message: String },
}

fn stop_server(state: &AppState) {
    if let Some(mut child) = state.server.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Get the tutor ready with no questions asked: reuse a running model,
/// otherwise find the model file and start the bundled llama-server.
#[tauri::command]
async fn auto_setup(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<SetupState, String> {
    let _guard = state.setup_lock.lock().await;
    let hw = detect_hardware();
    let (_tier, choice) = match model_for(&hw) {
        Ok(x) => x,
        Err(message) => return Ok(SetupState::Unsupported { message }),
    };

    let mut s = state.settings.lock().await.clone();
    let client = LlamaServer::new(&base_url(s.port)).map_err(|e| e.to_string())?;
    if client.healthy().await {
        return Ok(SetupState::Ready { message: "Your tutor is ready.".into() });
    }

    let _ = app.emit("setup-status", "Looking for your tutor's model…");
    let model = match Some(PathBuf::from(&s.model_path)).filter(|p| !s.model_path.is_empty() && p.is_file()) {
        Some(p) => p,
        None => {
            let app2 = app.clone();
            let choice2 = choice.clone();
            let found = tauri::async_runtime::spawn_blocking(move || setup::find_model(&app2, &choice2))
                .await
                .map_err(|e| e.to_string())?;
            match found {
                Some(p) => {
                    s.model_path = p.to_string_lossy().to_string();
                    write_settings(&app, &s)?;
                    *state.settings.lock().await = s.clone();
                    p
                }
                None => {
                    return Ok(SetupState::NeedsDownload {
                        model: choice.display_name.clone(),
                        size_gb: 3.0,
                    })
                }
            }
        }
    };

    let servers: Vec<PathBuf> = if !s.llama_server_path.is_empty() && Path::new(&s.llama_server_path).is_file() {
        vec![PathBuf::from(&s.llama_server_path)]
    } else {
        setup::bundled_servers(&app)
    };
    if servers.is_empty() {
        return Ok(SetupState::Error {
            message: "The tutor's model program is missing. Please reinstall K-12 Tutor.".into(),
        });
    }

    let _ = app.emit("setup-status", "Waking up your tutor… this can take a minute.");
    stop_server(&state);
    let threads = (hw.cpu_cores / 2).max(2);
    match setup::start_server(&servers, &model, s.port, choice.context_tokens, threads).await {
        Ok(child) => {
            *state.server.lock().unwrap() = Some(child);
            Ok(SetupState::Ready { message: "Your tutor is ready.".into() })
        }
        Err(message) => Ok(SetupState::Error { message }),
    }
}

/// Download the recommended model (one click from the start screen), then set up.
#[tauri::command]
async fn download_model(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<SetupState, String> {
    let (_tier, choice) = match model_for(&detect_hardware()) {
        Ok(x) => x,
        Err(message) => return Ok(SetupState::Unsupported { message }),
    };
    let path = match setup::download_model(&app, &choice).await {
        Ok(p) => p,
        Err(message) => return Ok(SetupState::Error { message }),
    };
    {
        let mut s = state.settings.lock().await;
        s.model_path = path.to_string_lossy().to_string();
        write_settings(&app, &s)?;
    }
    auto_setup(app, state).await
}

#[derive(Deserialize)]
struct NewProblem {
    #[serde(default = "default_subject")]
    subject: String,
    problem: String,
    #[serde(default)]
    expected_answer: Option<String>,
}

fn default_subject() -> String {
    "any school subject".into()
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
    let session = guard.as_mut().ok_or("Start a question first.")?;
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
            auto_setup,
            download_model,
            start_problem,
            send_message
        ])
        .build(tauri::generate_context!())
        .expect("error while building the app");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            // Stop the model server we started, so it does not keep using memory.
            stop_server(&handle.state::<AppState>());
        }
    });
}
