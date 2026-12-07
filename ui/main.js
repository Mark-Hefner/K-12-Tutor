// Plain JavaScript, no build step. Talks only to the app's own commands.
// Design rule: every step a student sees must be easy for a 12-year-old.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const dialog = window.__TAURI__.dialog;

const $ = (id) => document.getElementById(id);
const show = (el, on = true) => $(el).classList.toggle("hidden", !on);

const LANGUAGES = [
  ["english", "English"],
  ["spanish", "Español"],
  ["thai", "ไทย"],
  ["japanese", "日本語"],
  ["chinese", "中文"],
];
const GRADES = ["K", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"];

let settings = null;

function screen(name) {
  for (const s of ["setup", "welcome", "tutor"]) show(`screen-${s}`, s === name);
}

// ---------- 1. Getting ready ----------

function setupView(kind, text = "") {
  // "downloading" keeps the download area (progress bar) on screen, without the button.
  const downloading = kind === "downloading";
  show("setup-spinner", kind === "busy" || downloading);
  show("setup-download", kind === "download" || downloading);
  show("download-btn", kind === "download");
  if (downloading) {
    show("download-bar");
    if (!$("download-text").textContent) $("download-text").textContent = "Starting the download…";
  }
  show("setup-problem", kind === "problem");
  if (kind === "busy") $("setup-status").textContent = text || "Getting your tutor ready…";
  if (kind === "problem") $("setup-problem-text").textContent = text;
  show("setup-status", kind === "busy");
  if (kind === "download") $("download-text").textContent = "";
}

async function runSetup(command = "auto_setup") {
  lastCommand = command;
  screen("setup");
  setupView(command === "download_model" ? "downloading" : "busy");
  let state;
  try {
    state = await invoke(command);
  } catch (e) {
    state = { status: "error", message: String(e) };
  }
  switch (state.status) {
    case "ready":
      afterReady();
      break;
    case "needs_download":
      $("download-size").textContent = state.size_gb;
      setupView("download");
      break;
    case "unsupported":
      setupView("problem", state.message);
      show("retry-btn", false);
      break;
    default:
      setupView("problem", state.message);
  }
}

listen("setup-status", (e) => {
  if (!$("setup-spinner").classList.contains("hidden")) $("setup-status").textContent = e.payload;
});

listen("download-progress", (e) => {
  const { downloaded, total } = e.payload;
  show("download-bar");
  const gb = (n) => (n / 1e9).toFixed(1);
  if (total) {
    $("download-fill").style.width = `${Math.min(100, (100 * downloaded) / total).toFixed(1)}%`;
    $("download-text").textContent = `${gb(downloaded)} of ${gb(total)} GB`;
  } else {
    $("download-text").textContent = `${gb(downloaded)} GB`;
  }
});

$("download-btn").addEventListener("click", async () => {
  $("download-btn").disabled = true;
  $("download-text").textContent = "Starting the download…";
  await runSetup("download_model");
  $("download-btn").disabled = false;
});

// After a failed download, "Try again" resumes the download; otherwise it reruns setup.
let lastCommand = "auto_setup";
$("retry-btn").addEventListener("click", () => runSetup(lastCommand));

// ---------- 2. Welcome (first time only) ----------

function buildWelcome() {
  const gradeBox = $("grade-buttons");
  const langBox = $("language-buttons");
  gradeBox.innerHTML = "";
  langBox.innerHTML = "";
  const pick = (box, btn) => {
    for (const b of box.children) b.classList.remove("picked");
    btn.classList.add("picked");
    $("welcome-done").disabled = !(gradeBox.querySelector(".picked") && langBox.querySelector(".picked"));
  };
  GRADES.forEach((g, i) => {
    const b = document.createElement("button");
    b.textContent = g;
    b.dataset.grade = String(i);
    if (settings.profile_done && settings.grade === i) b.classList.add("picked");
    b.addEventListener("click", () => pick(gradeBox, b));
    gradeBox.appendChild(b);
  });
  for (const [value, label] of LANGUAGES) {
    const b = document.createElement("button");
    b.textContent = label;
    b.dataset.lang = value;
    if (settings.profile_done && settings.language === value) b.classList.add("picked");
    b.addEventListener("click", () => pick(langBox, b));
    langBox.appendChild(b);
  }
  $("welcome-done").disabled = !settings.profile_done;
}

$("welcome-done").addEventListener("click", async () => {
  settings.grade = Number($("grade-buttons").querySelector(".picked").dataset.grade);
  settings.language = $("language-buttons").querySelector(".picked").dataset.lang;
  settings.profile_done = true;
  await invoke("save_settings", { settings });
  openTutor();
});

$("profile-chip").addEventListener("click", () => {
  buildWelcome();
  screen("welcome");
});

// ---------- 3. Tutoring ----------

function afterReady() {
  if (!settings.profile_done) {
    buildWelcome();
    screen("welcome");
  } else {
    openTutor();
  }
}

function openTutor() {
  const lang = LANGUAGES.find(([v]) => v === settings.language)?.[1] ?? "English";
  $("profile-chip").textContent = `Grade ${GRADES[settings.grade]} · ${lang}`;
  screen("tutor");
  $("question").focus();
}

function addMessage(who, text, extra = "") {
  const div = document.createElement("div");
  div.className = `msg ${who} ${extra}`;
  div.textContent = text;
  $("messages").appendChild(div);
  div.scrollIntoView({ behavior: "smooth", block: "end" });
}

function thinking(on) {
  show("thinking", on);
  $("message").disabled = on;
  $("ask-btn").disabled = on;
}

function friendlyError(e) {
  return "Hmm, your tutor didn't answer. Please try again in a moment. (" + String(e) + ")";
}

$("ask-btn").addEventListener("click", async () => {
  const problem = $("question").value.trim();
  if (!problem) {
    $("question").focus();
    return;
  }
  $("messages").innerHTML = "";
  show("ask", false);
  show("chat");
  show("new-question");
  addMessage("student", problem, "problem");
  thinking(true);
  try {
    const out = await invoke("start_problem", { req: { problem } });
    addMessage("tutor", out.reply, out.flag_for_adult ? "care" : "");
  } catch (e) {
    addMessage("tutor", friendlyError(e), "error");
  }
  thinking(false);
  $("message").focus();
});

$("send-form").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const text = $("message").value.trim();
  if (!text) return;
  $("message").value = "";
  addMessage("student", text);
  thinking(true);
  try {
    const out = await invoke("send_message", { text });
    addMessage("tutor", out.reply, out.flag_for_adult ? "care" : "");
  } catch (e) {
    addMessage("tutor", friendlyError(e), "error");
  }
  thinking(false);
  $("message").focus();
});

$("new-question").addEventListener("click", () => {
  $("question").value = "";
  show("chat", false);
  show("new-question", false);
  show("ask");
  $("question").focus();
});

// ---------- Teacher settings ----------

$("teacher-link").addEventListener("click", async () => {
  const p = await invoke("hardware_profile");
  $("hw-info").textContent = p.unsupported_message
    ? p.unsupported_message
    : `This computer: ${p.memory_gb} GB memory (${p.tier_label} tier). Recommended model: ${p.recommended_model.display_name}.`;
  $("help-line").value = settings.school_help_line;
  $("model-path").value = settings.model_path;
  $("llama-path").value = settings.llama_server_path;
  $("port").value = settings.port;
  $("teacher").showModal();
});

async function pick(inputId, filters) {
  const path = await dialog.open({ multiple: false, directory: false, filters });
  if (path) $(inputId).value = path;
}
$("pick-model").addEventListener("click", () => pick("model-path", [{ name: "Model", extensions: ["gguf"] }]));
$("pick-llama").addEventListener("click", () => pick("llama-path"));

$("search-again").addEventListener("click", () => {
  $("model-path").value = "";
});

$("teacher").addEventListener("close", async () => {
  if ($("teacher").returnValue !== "save") return;
  const before = `${settings.model_path}|${settings.llama_server_path}|${settings.port}`;
  settings.school_help_line = $("help-line").value.trim();
  settings.model_path = $("model-path").value.trim();
  settings.llama_server_path = $("llama-path").value.trim();
  settings.port = Number($("port").value) || 8080;
  await invoke("save_settings", { settings });
  const after = `${settings.model_path}|${settings.llama_server_path}|${settings.port}`;
  if (before !== after) runSetup(); // restart with the new model or program
});

// ---------- Start ----------

(async () => {
  settings = await invoke("get_settings");
  runSetup();
})();
