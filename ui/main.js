// Plain JavaScript, no build step. Talks only to the app's own commands.
const { invoke } = window.__TAURI__.core;
const dialog = window.__TAURI__.dialog;

const $ = (id) => document.getElementById(id);
const statusEl = $("status");

function setStatus(text, kind = "") {
  statusEl.textContent = text;
  statusEl.className = "status " + kind;
}

function addMessage(who, text, extra = "") {
  const div = document.createElement("div");
  div.className = `msg ${who} ${extra}`;
  div.textContent = text;
  $("messages").appendChild(div);
  div.scrollIntoView({ behavior: "smooth", block: "end" });
}

async function showHardware() {
  const p = await invoke("hardware_profile");
  const el = $("hardware");
  if (p.unsupported_message) {
    el.innerHTML = "";
    const b = document.createElement("strong");
    b.textContent = p.unsupported_message;
    el.appendChild(b);
    el.classList.add("warn");
    return;
  }
  el.textContent =
    `This computer: ${p.memory_gb} GB memory, ${p.hardware.cpu_cores} CPU threads. ` +
    `Tier: ${p.tier_label}. Recommended model: ${p.recommended_model.display_name} ` +
    `(${p.recommended_model.file}).`;
}

function languageValue(lang) {
  return typeof lang === "string" ? lang : "english";
}

async function loadSettings() {
  const s = await invoke("get_settings");
  $("llama-path").value = s.llama_server_path;
  $("model-path").value = s.model_path;
  $("port").value = s.port;
  $("grade").value = String(s.grade);
  $("language").value = languageValue(s.language);
  $("help-line").value = s.school_help_line;
  return s;
}

function readSettings() {
  return {
    llama_server_path: $("llama-path").value.trim(),
    model_path: $("model-path").value.trim(),
    port: Number($("port").value) || 8080,
    grade: Number($("grade").value),
    language: $("language").value,
    school_help_line: $("help-line").value.trim(),
  };
}

async function startModel() {
  setStatus("Loading the tutor model… this can take a minute.", "busy");
  try {
    const msg = await invoke("start_model");
    setStatus(msg, "ok");
    return true;
  } catch (e) {
    setStatus(String(e), "error");
    $("settings").classList.remove("hidden");
    return false;
  }
}

async function pick(inputId, filters) {
  const path = await dialog.open({ multiple: false, directory: false, filters });
  if (path) $(inputId).value = path;
}

$("pick-llama").addEventListener("click", () => pick("llama-path"));
$("pick-model").addEventListener("click", () => pick("model-path", [{ name: "Model", extensions: ["gguf"] }]));
$("open-settings").addEventListener("click", () => $("settings").classList.toggle("hidden"));

$("save-settings").addEventListener("click", async () => {
  await invoke("save_settings", { settings: readSettings() });
  if (await startModel()) $("settings").classList.add("hidden");
});

$("start").addEventListener("click", async () => {
  const problem = $("problem-text").value.trim();
  if (!problem) return;
  $("messages").innerHTML = "";
  addMessage("student", problem, "problem");
  setStatus("Thinking…", "busy");
  try {
    const out = await invoke("start_problem", {
      req: { subject: $("subject").value.trim() || "math", problem, expected_answer: $("answer").value.trim() || null },
    });
    addMessage("tutor", out.reply);
    setStatus("Ready", "ok");
    $("message").focus();
  } catch (e) {
    setStatus(String(e), "error");
  }
});

$("send-form").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const text = $("message").value.trim();
  if (!text) return;
  $("message").value = "";
  addMessage("student", text);
  setStatus("Thinking…", "busy");
  try {
    const out = await invoke("send_message", { text });
    addMessage("tutor", out.reply, out.flag_for_adult ? "care" : "");
    setStatus("Ready", "ok");
  } catch (e) {
    setStatus(String(e), "error");
  }
});

(async () => {
  await showHardware();
  const s = await loadSettings();
  // Try to connect; if nothing is set up yet, the settings panel opens.
  if (s.llama_server_path || s.model_path) {
    await startModel();
  } else {
    const ok = await startModel(); // works if a model server is already running
    if (!ok) setStatus("Set up the model in Settings to begin.", "error");
  }
})();
