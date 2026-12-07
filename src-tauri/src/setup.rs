//! First-run setup that needs no help from the student: find the bundled
//! llama-server, find (or download) the model, and start it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use tutor_core::llm::LlamaServer;
use tutor_core::model_search::{candidate_dirs, find_best};
use tutor_core::models::ModelChoice;

/// Folders inside the bundled `llama/` resource, best first for this computer.
/// Windows tries the Vulkan build (uses a graphics card when there is one,
/// falls back to the CPU otherwise), then the plain CPU build.
fn variants() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["win-vulkan", "win-cpu"]
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        &["macos-arm64"]
    } else if cfg!(target_os = "macos") {
        &["macos-x64"]
    } else {
        &["linux-x64"]
    }
}

fn server_exe_name() -> &'static str {
    if cfg!(windows) { "llama-server.exe" } else { "llama-server" }
}

/// The llama-server programs shipped inside the app, best first.
pub fn bundled_servers(app: &AppHandle) -> Vec<PathBuf> {
    let Ok(res) = app.path().resource_dir() else { return vec![] };
    variants()
        .iter()
        .map(|v| res.join("llama").join(v).join(server_exe_name()))
        .filter(|p| p.is_file())
        .collect()
}

pub fn app_models_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("models"))
}

/// Drive roots to search on Windows (C: to Z: that exist).
fn drive_roots() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return vec![];
    }
    (b'C'..=b'Z')
        .map(|c| PathBuf::from(format!("{}:\\", c as char)))
        .filter(|p| p.is_dir())
        .collect()
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Look for a suitable model file already on the computer.
pub fn find_model(app: &AppHandle, choice: &ModelChoice) -> Option<PathBuf> {
    let dirs = candidate_dirs(home_dir().as_deref(), app_models_dir(app).as_deref(), &drive_roots());
    find_best(&dirs, choice, 5, 200_000)
}

const NO_INTERNET: &str =
    "Couldn't download right now. Check that the computer is connected to the internet, then press Try again.";

#[derive(Clone, Serialize)]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Download the recommended model into the app's own folder, resuming a
/// partial download, and check its SHA-256 before using it.
pub async fn download_model(app: &AppHandle, choice: &ModelChoice) -> Result<PathBuf, String> {
    let url = choice.download_url.as_deref().ok_or("No download address is set for this model.")?;
    if !url.starts_with("https://huggingface.co/") {
        return Err("Models are only downloaded from huggingface.co.".into());
    }
    let dir = app_models_dir(app).ok_or("Could not find the app's data folder.")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(&choice.file);
    if dest.is_file() {
        return Ok(dest);
    }
    let part = dir.join(format!("{}.part", choice.file));
    let already = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client.get(url);
    if already > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={already}-"));
    }
    let resp = req.send().await.map_err(|e| {
        eprintln!("model download failed: {e}");
        NO_INTERNET.to_string()
    })?;
    if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && already > 0 {
        // The partial file is already complete; just check it.
        return finish_download(app, choice, &part, &dest);
    }
    let resumed = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    if !resp.status().is_success() {
        eprintln!("model download: server answered {}", resp.status());
        return Err("The download didn't work right now. Please press Try again in a few minutes.".into());
    }
    let start = if resumed { already } else { 0 };
    let total = resp.content_length().map(|n| n + start);

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(&part)
        .map_err(|e| e.to_string())?;
    let mut downloaded = start;
    let mut stream = resp.bytes_stream();
    let mut last_emit = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| {
            eprintln!("model download interrupted: {e}");
            "The download stopped part way. Press Try again and it will continue where it left off.".to_string()
        })?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        if downloaded - last_emit > 8 * 1024 * 1024 {
            last_emit = downloaded;
            let _ = app.emit("download-progress", DownloadProgress { downloaded, total });
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    let _ = app.emit("download-progress", DownloadProgress { downloaded, total });
    finish_download(app, choice, &part, &dest)
}

fn finish_download(app: &AppHandle, choice: &ModelChoice, part: &Path, dest: &Path) -> Result<PathBuf, String> {
    if let Some(expected) = &choice.sha256 {
        let _ = app.emit("setup-status", "Checking the download…");
        let got = sha256_file(part).map_err(|e| e.to_string())?;
        if !got.eq_ignore_ascii_case(expected) {
            let _ = std::fs::remove_file(part);
            return Err("The downloaded file was damaged, so it was deleted. Please try again.".into());
        }
    }
    std::fs::rename(part, dest).map_err(|e| e.to_string())?;
    Ok(dest.to_path_buf())
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}

/// Start llama-server and wait until it answers. Tries each program in
/// `servers` in turn, so a graphics build that cannot start on this computer
/// falls back to the CPU build.
pub async fn start_server(
    servers: &[PathBuf],
    model: &Path,
    port: u16,
    context: u32,
    threads: usize,
) -> Result<Child, String> {
    let client = LlamaServer::new(&format!("http://127.0.0.1:{port}/")).map_err(|e| e.to_string())?;
    let mut last_err = String::from("No llama-server program was found.");
    for exe in servers {
        let mut cmd = Command::new(exe);
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir); // so Windows finds the DLLs next to it
        }
        cmd.args([
            "-m", &model.to_string_lossy(),
            "--host", "127.0.0.1",
            "--port", &port.to_string(),
            "-c", &context.to_string(),
            "-t", &threads.to_string(),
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
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                last_err = format!("Could not start {}: {e}", exe.display());
                continue;
            }
        };
        // Loading a 3 GB model can take a minute on an older laptop.
        let mut exited = false;
        for _ in 0..180 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if client.healthy().await {
                return Ok(child);
            }
            if let Ok(Some(status)) = child.try_wait() {
                last_err = format!("The model program stopped while loading ({status}).");
                exited = true;
                break;
            }
        }
        if !exited {
            let _ = child.kill();
            last_err = "The model took longer than 3 minutes to load.".into();
        }
    }
    Err(last_err)
}
