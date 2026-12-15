# Simple Matrix

**English** · [Español](README.es.md)

ASIO driver + app that combines an audio interface with Windows devices
(USB microphones, PC audio, individual apps, virtual cables) in any DAW.

## Download

**[SimpleMatrix-Setup.exe (latest version)](https://github.com/Buronn/simple-matrix/releases/latest/download/SimpleMatrix-Setup.exe)**
· [all versions](https://github.com/Buronn/simple-matrix/releases)

User instructions: [`README.txt`](README.txt) (English) and [`LEEME.txt`](LEEME.txt) (Spanish), installed next to the program.
Windows may show a SmartScreen warning because the installer isn't digitally signed: "More info" >
"Run anyway".

## Layout

| Folder | What it is |
|---|---|
| `common/` | Settings, app↔driver shared memory, ASIO, Windows devices and apps |
| `driver/` | `simple_matrix.dll`: the ASIO driver (COM object) loaded by the DAW |
| `app/` | `SimpleMatrix.exe`: the settings window (egui) |
| `installer/` | Inno Setup script |
| `build.ps1` | Builds everything and packages the installer with the version from `Cargo.toml` |
| `.github/workflows/` | Pipeline: build on every push, release when a `vX.Y.Z` tag is pushed |

The source code (identifiers and comments) is written in Spanish.

## Building

You need Rust (MSVC toolchain) and [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
.\build.ps1             # cargo build --release + installer
cargo test --release    # clock drift and compatibility (config.toml, shared memory)
```

Output: `dist\SimpleMatrix-Setup.exe`. The C runtime is linked statically
(`.cargo/config.toml`), so the Visual C++ Redistributable isn't needed.

## Versions

The version lives in a single place: `[workspace.package] version` in `Cargo.toml`. The window
(top, next to the title), the installer and the Windows program list all read it from there.

To release a new version:

```bash
# 1. Change the version in Cargo.toml (for example 1.2.0) and commit
git commit -am "Simple Matrix 1.2.0"
# 2. Create the tag and push it
git tag v1.2.0
git push origin main v1.2.0
```

GitHub Actions (`.github/workflows/build.yml`) builds, runs the tests, packages the installer and
publishes the `v1.2.0` release with `SimpleMatrix-Setup.exe`. If the tag doesn't match the version
in `Cargo.toml`, it fails on purpose. Every push to `main` also builds and keeps the installer
as a workflow artifact, without publishing a release.

## How it works

- **ASIO mode:** the driver opens the interface's real ASIO driver and runs inside its callback:
  interface samples reach the DAW with no extra buffers.
- **Windows mode:** for interfaces without ASIO; an internal clock sets the pace (~20-30 ms extra).
- **Apps:** Windows 10 2004+ per-process capture (`AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`),
  including child processes (Chrome, Opera...).
- Windows devices (shared-mode WASAPI) go through ring buffers with clock drift
  correction (~10 ms).
- Virtual cables (any output whose name contains "cable") are opened in exclusive mode
  (24/16-bit PCM at the DAW rate), so they skip the Windows mixer and Discord's full-screen
  share (process loopback that excludes Discord) can't pick them up again. If that fails (rate
  differs from Windows, device in use, exclusive mode disabled), they fall back to shared mode.
- The app and the driver talk through shared memory (`Local\SimpleMatrix_v1`):
  meters, live volume/mute and "Apply in the DAW" (`kAsioResetRequest`).
- **New version notice** (`app/src/actualizar.rs`): when the window opens it sends a WinHTTP `HEAD`
  to `github.com/Buronn/simple-matrix/releases/latest` and reads the redirect
  (`.../tag/vX.Y.Z`), with no API or JSON. Without internet it shows nothing.
  `cargo test --release -p simple-matrix-app -- --ignored` tests the real check and download.
- **Updating from the window:** downloads `releases/download/vX.Y.Z/SimpleMatrix-Setup.exe` with
  WinHTTP to `%TEMP%\SimpleMatrix-Actualizar-X.Y.Z.exe` (no browser: it isn't marked as
  downloaded from the internet, so SmartScreen doesn't show up) and runs it with
  `/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /ACTUALIZAR`. With `/ACTUALIZAR`, the
  installer reopens the app when it finishes (`[Run]` + `DesdeLaApp` in `simplematrix.iss`).
  Not allowed while the DAW is open, because it has the driver DLL loaded.
- **.exe icon:** `app/build.rs` draws the icon (`app/src/icono.rs`, the same as the window's)
  in several sizes, builds the `.ico` and embeds it in `SimpleMatrix.exe` with `embed-resource`,
  together with the version info. Without it, the taskbar and shortcuts show the generic
  Windows icon.
- **Background** (`app/src/bandeja.rs`): a thread with an invisible window
  (`SimpleMatrixBandeja`) puts the icon next to the clock and receives its clicks.
  - When closed with "Keep running in the background", the window **is minimized and removed from
    the taskbar and Alt+Tab** (`WS_EX_TOOLWINDOW` + `ITaskbarList::DeleteTab`), and repaints once
    per second. It isn't hidden with `SW_HIDE`: with the window hidden, eframe keeps waiting for a
    frame Windows never paints and burns a whole CPU core.
  - "Start with Windows" writes `"...\SimpleMatrix.exe" --bandeja` to
    `HKCU\...\CurrentVersion\Run`. The other options go in `HKCU\Software\Simple Matrix`
    (they belong to this PC: they're not in `config.toml` nor in exported settings).
  - If a second copy is opened, it asks the first one to show its window.
  - On `WM_ENDSESSION` (Windows shutting down, or the installer closing the app) it exits immediately.
    The installer uses this to close the background copy before installing or uninstalling.
- **The window** (`app/src/tema.rs`, `app/src/vista.rs`):
  - Dark and light theme (follows Windows, or the one chosen in Options: `Tema` value in
    `HKCU\Software\Simple Matrix`). Segoe UI, Segoe UI Semibold and Segoe UI Symbol fonts, read
    from `C:\Windows\Fonts` (if missing, egui's fonts are used).
  - Translucent background: acrylic (`DWMWA_SYSTEMBACKDROP_TYPE`) on Windows 11 22H2+, and
    `SetWindowCompositionAttribute` with `ACCENT_ENABLE_BLURBEHIND` on Windows 10. If it fails,
    colors stay solid.
  - No Windows title bar (`with_decorations(false)`): with the Windows 10 translucent background
    it renders badly. The top bar acts as the title bar (drag, double-click,
    minimize/maximize/close) and the edges resize with `ViewportCommand::BeginResize`.
  - Repaint: 30 per second only while the meters move; 150 ms while the DAW is playing silence or
    there's an unsaved change; 500 ms the rest of the time (plus every mouse move).
    Few font sizes, because each one takes memory in egui's atlas.
- **Languages** (`common/src/idioma.rs`): English (main) and Spanish. The Windows language is used
  (`GetUserDefaultUILanguage`), unless another one is chosen in Options (`Idioma` = `en`/`es` in
  `HKCU\Software\Simple Matrix`; the driver reads the same value for its notices).
  - Every visible text goes through `tr!("English", "Español")`; with `{variables}`,
    `tr!(fmt "Hello {n}", "Hola {n}")` (returns a `String`).
  - The installer picks English or Spanish from Windows and installs `README.txt` (English) and
    `LEEME.txt` (Spanish).
- Settings: `%APPDATA%\SimpleMatrix\config.toml`. Log: `%APPDATA%\SimpleMatrix\log.txt`.
  - If `config.toml` can't be read, the driver uses the defaults without touching the file
    (so an old driver doesn't break a new app's settings). The app renames it to
    `config.toml.viejo` and shows a notice in the window.
  - Export/import use the same format. On import, the interface (if the one in the file isn't
    installed) and the chosen DAW are kept (`config::importar`).
  - `common/tests/config-1.1.0.toml` is a 1.1.0 config that the tests always load:
    don't change it. If a new version changes the format, add another file.
