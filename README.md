# K-12 Tutor

A free, open source, fully offline Socratic tutor for K-12 students that runs on any Windows PC or Mac
with at least 8 GB of memory. Student data never leaves the computer.

This is the first prototype slice: the desktop app, automatic hardware detection, the Socratic tutor
engine, and a simple chat screen connected to a local model through llama.cpp. Voice, diagrams, PDFs,
textbooks and student profiles come in later pieces.

## Run it on Windows (no programming needed)

Every step a student sees is meant to be easy for a 12-year-old.

1. Download the file ending in `-setup.exe` from the latest release (or the **K-12-Tutor-windows**
   artifact of a CI run) and double-click it. Windows may say "Windows protected your PC" because the
   prototype is not signed yet: click **More info**, then **Run anyway**. No administrator password is needed.
2. Open **K-12 Tutor** from the Start menu. It gets itself ready:
   - the model program (llama.cpp's llama-server) is built into the app;
   - it looks for a suitable model file already on the computer (for example in `D:\AI`, `Downloads`
     or `models` folders);
   - if it finds none, it shows one button, **Download my tutor**, which downloads the recommended
     model once (about 3 GB) and checks it is not damaged.
3. The first time, the student picks their grade and the language the tutor should speak.
4. The student types a question and clicks **Help me think it through**.

Teachers can click **For teachers** at the bottom to set who students should contact if they seem
upset or unsafe. Model file, program and port are under **Advanced** and are never needed normally.

When the app closes, it also stops the model, so memory is freed.

## Run it on a Mac

Same steps, using the `.dmg`. Because the prototype is not signed yet, right-click the app and choose
**Open** the first time.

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
src-tauri           Desktop app (Tauri 2): first-run setup, model search and download, starts and stops llama-server
scripts             fetch_llama.py bundles llama-server at build time; check_model_checksums.py guards downloads
ui                  Plain HTML/CSS/JS chat screen, no build step
models/models.json  Which model each tier loads
```

- Tests: `cargo test --workspace`
- Bundle llama-server before building: `python scripts/fetch_llama.py windows|mac|linux` (needs `gh`)
- Run in development: `npx @tauri-apps/cli@2 dev`
- Build an installer: `npx @tauri-apps/cli@2 build`

Privacy rules the code enforces: the tutor's model client refuses any address that is not
`127.0.0.1` or `localhost`, ignores system proxies and never follows redirects. The only other
network use is the optional one-time model download from `huggingface.co`, which sends no student data.

## License

[GNU Affero General Public License v3.0 or later](LICENSE). Anyone may use, study, change and share
the tutor, and every copy, including changed or hosted versions, must stay open source so schools
and parents can always check what it does.
