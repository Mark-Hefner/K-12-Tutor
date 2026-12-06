# K-12 Tutor

A free, open source, fully offline Socratic tutor for K-12 students that runs on any Windows PC or Mac
with at least 8 GB of memory. Student data never leaves the computer.

This is the first prototype slice: the desktop app, automatic hardware detection, the Socratic tutor
engine, and a simple chat screen connected to a local model through llama.cpp. Voice, diagrams, PDFs,
textbooks and student profiles come in later pieces.

## Run it on Windows (no programming needed)

You need three things: the tutor app, the llama.cpp program, and a model file. If you already ran the
model tests, you have the last two.

1. **Get the tutor app.**
   Open the pull request (or the [Actions tab](../../actions)) on GitHub, click the latest **CI** run,
   scroll to **Artifacts**, and download **K-12-Tutor-windows**. Unzip it and double-click the file
   ending in `-setup.exe`.
   Windows may say "Windows protected your PC" because the prototype is not signed yet: click
   **More info**, then **Run anyway**. It installs for your user only; no administrator password is needed.
2. **Get llama.cpp** (skip if you have `llama-server.exe` already).
   Go to the [llama.cpp releases page](https://github.com/ggml-org/llama.cpp/releases), download the
   Windows zip whose name ends in `bin-win-cpu-x64.zip` (or `bin-win-vulkan-x64.zip` if the computer has
   a graphics card), and unzip it to a folder such as `D:\AI\llama.cpp`.
3. **Get a model file** (skip if you have one).
   The tutor uses **Qwen3.5 4B Instruct**, 4-bit (`Q4_K_M`), a single `.gguf` file of about 2.8 GB.
4. **Start the tutor.** Open **K-12 Tutor** from the Start menu. It shows how much memory the computer
   has and which model it recommends. Click **Settings**, then:
   - next to *llama-server program*, click **Browse** and pick `llama-server.exe`;
   - next to *Model file*, click **Browse** and pick the `.gguf` file;
   - pick the student's grade and the language the tutor should speak;
   - optionally type who students should contact for help (for example the school counselor);
   - click **Save and start the model**. The first load can take up to a minute.
5. **Try a problem.** Type a problem such as `Solve 3x = 18`, optionally the answer (`6`), and click
   **Start tutoring**. The tutor asks questions and gives hints; it does not give away the answer.

When you close the app, it also stops the model, so memory is freed.

If a model server is already running on this computer at port 8080 (for example from the tests), the
app connects to it and Settings are not needed.

## Run it on a Mac

Same steps, using the **K-12-Tutor-mac** artifact (a `.dmg`). Because the prototype is not signed yet,
right-click the app and choose **Open** the first time. For llama.cpp, download the zip ending in
`bin-macos-arm64.zip` (Apple Silicon) or `bin-macos-x64.zip` (Intel).

## Hardware tiers

The tutor needs at least **8 GB of memory** and a 64-bit system (Windows 10 or later, or a Mac).
On smaller machines the app says so instead of running slowly.

| Tier | Example machine | Model |
| --- | --- | --- |
| Standard | 8 GB RAM | Qwen3.5 4B |
| Full | 16 GB RAM, or any Apple Silicon Mac | Qwen3.5 4B (Gemma 4 E4B as an alternative) |

The tier rules are in `crates/tutor-core/src/hardware.rs` and the model list in `models/models.json`.

## For developers

```
crates/tutor-core   Tutor engine: tiers, grade bands, Socratic policy, prompts, safety, local model client
src-tauri           Desktop app (Tauri 2): commands, settings, starts and stops llama-server
ui                  Plain HTML/CSS/JS chat screen, no build step
models/models.json  Which model each tier loads
```

- Tests: `cargo test --workspace`
- Run in development: `npx @tauri-apps/cli@2 dev`
- Build an installer: `npx @tauri-apps/cli@2 build`

Privacy rules the code enforces: the only network client refuses any address that is not
`127.0.0.1` or `localhost`, and it ignores system proxies.

## License

[GNU Affero General Public License v3.0 or later](LICENSE). Anyone may use, study, change and share
the tutor, and every copy, including changed or hosted versions, must stay open source so schools
and parents can always check what it does.
