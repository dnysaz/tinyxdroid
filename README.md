# TinyXDroid

Run Android apps (`.apk`) on **Windows** and **macOS** (Intel and Apple Silicon)
with one lightweight app. On Windows use `tinyxdroid.exe`; on macOS use
`TinyXDroid.app` from the DMG. Open an APK from Explorer/Finder with
**Open with → TinyXDroid**, or launch the app and choose **Open APK…**.

TinyXDroid is a small Rust launcher and orchestrator built on the official
**Android Emulator** (host GPU via gfxstream, WHPX/AEHD on Windows and
Hypervisor.framework on macOS) and the **Google APIs x86_64/arm64 Android 17 /
API 37.2** system image.

> **Status (v0.6.1):** Phase 0 is complete. The core has 53 passing tests
> (3 network/runtime tests are ignored by default).
> `tinyxdroid.exe` is a PE32+ x64 GUI binary (about 4.5 MB) cross-compiled from
> Linux with `cargo-xwin`. The macOS builds are produced by GitHub Actions for
> Intel (`x86_64`) and Apple Silicon (`arm64`) and shipped as two separate DMGs.
>
> Highlights: v0.1.1 fixed HTTPS downloads with an explicit native-tls connector;
> v0.1.2 hid the `netsimd` console window on Windows; v0.1.3 added acceleration
> diagnostics, quickboot status, per-stage timings, and skipped reinstalling the
> same APK; v0.2.0 moved to Android 17 / API 37.2, Android Emulator 37.4.5, and
> Platform-Tools 37.0.4 with SHA-1 component fingerprints; v0.2.1 fixed updates
> while old emulator/adb processes were still running; v0.3.0 added the installer
> wizard, shortcuts, and uninstaller; v0.3.1 added the dark theme, logo, app icon,
> and English UI text; v0.3.2 translated loading logs, added the runtime download
> choice in setup, and added GitHub release updates without uninstall; v0.3.3 and
> v0.3.4 fixed the installer Options page so the action buttons stay visible and
> the page scrolls; v0.4.0 added macOS Intel and Apple Silicon support with two
> DMGs, app bundle, per-architecture runtime manifests, LaunchServices `.apk`
> association, uninstaller, executable permissions on zip extraction, and DMG
> self-updates; v0.5.0 switches the project to **GPL-3.0-only**, translates all
> public documentation and release notes to English, and removes the PRD;
> v0.5.1 adds automatic **low-memory mode** for 8 GB laptops (2 GB guest RAM,
> 2 CPU cores, 720x1280 display, cameras and audio input off, audio disabled)
> so the emulator can start without exhausting host memory;
> v0.5.2 fixes Apple Silicon launch (`arm64-v8a` ABI config is rejected by the
> QEMU2 launcher — `abi.type`/`hw.cpu.arch` must be `arm64`) and makes the
> default profile lighter (720x1280 @ 320 dpi, 3 GB guest RAM, cameras and
> audio always off) so Android boots and renders faster. Emulator spawn now
> fails fast when the process exits early instead of waiting for the timeout;
> v0.5.3 forces the **host GPU** on Windows (`hw.gpu.mode=host` and `-gpu host`)
> because `auto` can silently fall back to software rendering (lavapipe/
> SwiftShader), which makes Windows boots and UI very slow even on fast GPUs;
> v0.5.4 fixes the Windows in-app update (it could close and silently leave the
> old version in place). The updater now swaps the exe in-process and restarts
> the new version, and reports an error in the UI if a step fails;
> v0.6.0 adds a **Settings** menu for theme (dark/light), show/hide log panel,
> audio output, microphone, cameras, orientation (portrait/landscape), resolution,
> GPU mode, guest RAM, CPU cores, quickboot, and update check on startup;
> v0.6.1 moves the header subtitle below the title row so it no longer overlaps
> the Settings / runtime folder / update buttons in narrow windows.

---

## Install and use

### Windows 10/11 x64

1. Download `tinyxdroid.exe` from [Releases](https://github.com/dnysaz/tinyxdroid/releases).
   If TinyXDroid is not installed yet, the setup wizard opens.
2. Click **Install TinyXDroid** in the wizard. Choose whether to create Desktop
   and Start Menu shortcuts and register `.apk` files. Choose to download the
   Android runtime during setup or later on first use.
3. The app is copied to `%LOCALAPPDATA%\Programs\TinyXDroid`, shortcuts and an
   Uninstall entry are created, and the wizard can launch the app immediately.
4. Open an APK:
   - right-click an `.apk` file → **Open with → TinyXDroid** (check *Always use
     this app*), or
   - click **Open APK…** or drag and drop an APK onto the TinyXDroid window, or
   - run `"%LOCALAPPDATA%\Programs\TinyXDroid\tinyxdroid.exe" "C:\path\app.apk"`.
5. The APK is installed and launched. Phase 1 shows the Android Emulator window
   and focuses it; Phase 2 will embed the display inside TinyXDroid.

The runtime is downloaded from `dl.google.com` to
`%LOCALAPPDATA%\TinyXDroid`. Keep at least **12 GB** of free disk space
(about 3 GB download; about 10 GB extracted plus AVD data).

### macOS 11+ (Intel and Apple Silicon)

1. Download the DMG for your Mac from [Releases](https://github.com/dnysaz/tinyxdroid/releases):
   - **Apple Silicon (M1/M2/M3/M4):** `tinyxdroid-macos-arm64.dmg`
   - **Intel:** `tinyxdroid-macos-x64.dmg`
2. Open the DMG, then drag **TinyXDroid.app** to **Applications**.
3. Open TinyXDroid from Applications. This build is not notarized by Apple; if
   macOS blocks the first launch, right-click the app → **Open**, or use
   **System Settings → Privacy & Security → Open Anyway**.
4. The Android runtime is stored in
   `~/Library/Application Support/TinyXDroid` (override with `TINYXDROID_HOME`).
   Keep at least **12 GB** of free disk space.
5. Open an APK with **Open APK…**, drag and drop it onto the window, or click
   **Register .apk association** and open `.apk` files from Finder.
6. **Update now** / **Check for updates** downloads the DMG for the same Mac
   architecture, replaces `TinyXDroid.app`, and reopens the app. Self-update
   works when the app is in Applications, not when running from the mounted DMG.

### Uninstall

- **Windows:** open **Settings → Apps → Installed apps → TinyXDroid → Uninstall**,
  or **Control Panel → Programs and Features → TinyXDroid**, or run
  `"%LOCALAPPDATA%\Programs\TinyXDroid\tinyxdroid.exe" --uninstall`.
  The uninstaller removes the app, shortcuts, `.apk` association, and registry
  entries, with an option to remove the Android runtime and user data
  (about 10 GB in `%LOCALAPPDATA%\TinyXDroid`).
- **macOS:** run
  `/Applications/TinyXDroid.app/Contents/MacOS/tinyxdroid --uninstall` (or
  `open -a TinyXDroid --args --uninstall`). The uninstaller removes the app
  bundle and `.apk` association, with an option to remove the runtime in
  `~/Library/Application Support/TinyXDroid`. You can also delete
  `TinyXDroid.app` manually; delete the runtime folder separately if needed.
- On Windows, running a newly downloaded exe detects the installed version and
  offers **Update / Reinstall** or opens the installed copy.
- On macOS, the **Update now** button replaces the app bundle automatically.

### Settings menu

Click **Settings** in the main window to change the app and emulator options.
Changes are saved to `state/settings.json` inside the runtime folder:

- **Theme:** Dark or Light. Applies immediately.
- **Show log panel:** show or hide the log card. Applies immediately.
- **Check for updates when the app opens:** turn the startup update check on/off.
- **Resolution:** 480×854, 720×1280 (default), 1080×1920, 1080×2400, 1440×2560.
- **Orientation:** Portrait or Landscape.
- **Audio & camera:** Speaker (audio output), Microphone (audio input), back and
  front camera (emulated). Audio output is on by default in v0.6.0.
- **Performance:** GPU mode (default, host, auto, software, SwiftShader, SwANGLE),
  guest RAM (auto, 2048–4096 MB), CPU cores (auto, 2–8), quickboot snapshot.
- **Reset to defaults** restores all options.

Display, audio, camera and performance changes apply the next time Android is
started (**Stop**, then **Start Android**). The runtime log still shows the same
`Low-memory mode` or `Lightweight profile` line with the active values.

### CLI mode

On Windows use `tinyxdroid.exe`; on macOS use
`/Applications/TinyXDroid.app/Contents/MacOS/tinyxdroid`. The commands are the
same on both platforms:

```
tinyxdroid [FILE.apk]          GUI; if FILE.apk is given, launch it immediately
tinyxdroid run FILE.apk        Headless: prepare runtime, install, launch
tinyxdroid setup               Download runtime, prepare AVD, register .apk association
tinyxdroid register            Register .apk association (Windows HKCU / macOS LaunchServices)
tinyxdroid status              Show runtime and emulator status
tinyxdroid --uninstall         Uninstall TinyXDroid (app, association, optional runtime)
tinyxdroid --version | --help
```

Logs are written to `%LOCALAPPDATA%\TinyXDroid\logs\` on Windows or
`~/Library/Application Support/TinyXDroid/logs/` on macOS. Set `TINYXDROID_HOME`
to move the runtime folder on either platform.

## System requirements

- **Windows 10/11 x64**, or **macOS 11+** on Intel x64 or Apple Silicon (arm64).
- Hardware virtualization enabled: **Windows Hypervisor Platform** (WHPX) on
  Windows (recommended; the AEHD driver is legacy), or **Hypervisor.framework**
  on macOS (enabled by default on Intel Macs and Apple Silicon). Without it the
  emulator is very slow or fails to start.
- On Windows, v0.5.3+ forces the host GPU (`-gpu host`) so rendering does not
  fall back to software. Set `TINYXDROID_GPU=auto` or `TINYXDROID_GPU=software`
  before starting TinyXDroid if a broken GPU driver causes a black screen.
- Host RAM ≥ 8 GB (16 GB recommended), free disk space ≥ 12 GB (about 10 GB
  extracted runtime; about 3 GB download).
- **Lightweight profile (default):** the AVD uses a 720x1280 @ 320 dpi display
  in portrait with cameras and microphone off. Speaker output is on by default
  (v0.6.0+); when it is turned off in Settings the emulator runs with
  `-no-audio`. Hosts with ≤ 9 GiB RAM (8 GB
  laptops) or undetected RAM use **low-memory mode**: 2048 MB guest RAM and 2 CPU
  cores; larger hosts use 3072 MB guest RAM and up to 4 CPU cores. The log shows
  `Low-memory mode:` or `Lightweight profile:` with the active numbers.
- An internet connection on first run for the ~3 GB runtime (resumable).
  Updating from a v0.1.x install re-downloads components and resets AVD data.
- The latest Android 17 image is 64-bit only (`x86_64` on Windows/Intel Mac,
  `arm64-v8a` on Apple Silicon). APKs that are 32-bit only (`armeabi-v7a`/`x86`)
  are not supported by this image. Games with anti-cheat/Play Integrity and some
  ARM-only games may refuse to run in an emulator, the same limit as BlueStacks.

## Why is Android boot slow?

- **First boot (cold boot):** Android 17 (API 37.2) with Google APIs usually
  takes 1–4 minutes, or 5–15 minutes when hardware acceleration is inactive.
  The log shows `Hardware acceleration: ...`; if acceleration is inactive,
  enable **Windows Hypervisor Platform** (Windows Features → restart) and make
  sure AMD-V/SVM or VT-x is enabled in the BIOS.
- **Windows is slower than macOS:** check `emulator.log` and `tinyxdroid.log`.
  v0.5.3 logs `Graphics: host GPU forced (-gpu host)` and uses the real GPU
  (for example an NVIDIA RTX card) instead of software rendering. If you still
  see a software renderer (lavapipe/SwiftShader), update your GPU driver and set
  `TINYXDROID_GPU=host` before launching. Also check that the log does not say
  `WARNING: hardware acceleration is not active`.
- Later boots use a **quickboot snapshot** (usually 5–20 seconds) when the
  emulator is stopped cleanly with the **Stop** button or `adb emu kill`. Do not
  kill it from Task Manager/Activity Monitor, or the snapshot is not saved.
  After updating to v0.2.0 the old Android 11 snapshot was removed, so the first
  Android 17 boot is a cold boot again.
- Closing the TinyXDroid window does **not** stop the emulator. Opening another
  APK reuses the running emulator.
- Since v0.1.3 the same APK is not installed twice (saving tens of seconds for
  large APKs/games), and the log shows timings for each stage: emulator ready,
  `adb install`, and total.
- Still slow? Send `tinyxdroid.log` and `emulator.log` from the logs folder; they
  show which stage is slow and whether WHPX/AEHD/HVF is active.

## Runtime contents

The runtime location is `%LOCALAPPDATA%\TinyXDroid` on Windows and
`~/Library/Application Support/TinyXDroid` on macOS.

| Component (manifest ID) | Windows | macOS Intel | macOS Apple Silicon |
|---|---|---|---|
| `platform-tools` | `platform-tools_r37.0.4-win.zip` (8.2 MB), `adb.exe` | `platform-tools_r37.0.4-darwin.zip` (16.6 MB), `adb` | same `darwin` package |
| `emulator` | `emulator-windows_x64-17302827.zip` (37.4.5, 453 MB) | `emulator-darwin_x64-17302827.zip` (491 MB) | `emulator-darwin_aarch64-17302827.zip` (417 MB) |
| `system-image` | `x86_64-37.2_r08.zip` (2.5 GB) | `x86_64-37.2_r08.zip` (2.5 GB) | `arm64-v8a-37.2_r08.zip` (2.4 GB) |

URLs, sizes, and SHA-1 checksums are stored in
[`assets/runtime-manifest.json`](assets/runtime-manifest.json) for Windows and in
[`assets/runtime-manifest-macos-x64.json`](assets/runtime-manifest-macos-x64.json)
and
[`assets/runtime-manifest-macos-arm64.json`](assets/runtime-manifest-macos-arm64.json)
for macOS. The matching manifest is embedded at compile time for each platform
and architecture. Every component is verified by SHA-1 before extraction and
gets a marker in `.components/<id>.ok` containing the SHA-1/size/destination
fingerprint. When the manifest changes (app update), old markers no longer match
and the component is downloaded again. When the system image changes, old images
and old download files are cleaned up, and old AVD data (userdata, installed
apps, and snapshots) is reset to avoid a boot loop. Reopen your APK after an
update.

Folder layout:

```
%LOCALAPPDATA%\Programs\TinyXDroid\tinyxdroid.exe       installed app (Windows)
/Applications/TinyXDroid.app/Contents/MacOS/tinyxdroid  installed app (macOS)
%LOCALAPPDATA%\TinyXDroid\                              runtime (Windows)
~/Library/Application Support/TinyXDroid/               runtime (macOS)
├─ emulator/  platform-tools/  system-images/           runtime components
├─ avd/tinyxdroid.ini, tinyxdroid.avd/config.ini        AVD created automatically
├─ downloads/                                           temporary cache, removed after extraction
├─ logs/                                                tinyxdroid.log, emulator.log
└─ .components/                                         installation markers
```

## Architecture overview

```
src/
  main.rs        entry point: CLI/GUI dispatch, logging
  cli.rs         argument parsing (APK path, run/setup/register/status)
  actions.rs     high-level actions (setup, open APK, start/stop, register)
  gui.rs         egui/eframe GUI: status, buttons, progress, log, drag and drop
  bootstrap.rs   resumable downloader, SHA-1 verify, safe zip extraction
  manifest.rs    embedded runtime manifests
  avd.rs         AVD "tinyxdroid" generator (1080x1920@420, 4 GB RAM, quickboot)
  adb.rs         adb wrapper and output parsers (devices, packages, activity)
  apk.rs         standalone binary AndroidManifest.xml (AXML) parser
  engine.rs      spawn/stop emulator, wait for boot, install and launch APK
  fileassoc.rs   .apk association (Windows HKCU / macOS LaunchServices)
  focus.rs       focus the emulator window (Win32)
  install.rs     Windows installer/uninstaller and macOS bundle/uninstaller
  update.rs      GitHub Releases update check and self-update (exe / DMG)
  report.rs      log/progress/status events and log file
  paths.rs       runtime and install locations
  util.rs        helpers (size formatting, hidden console, platform name)
assets/runtime-manifest.json
assets/runtime-manifest-macos-x64.json
assets/runtime-manifest-macos-arm64.json
packaging/macos/Info.plist.in
scripts/build_macos_dmg.sh
```

`open_apk` flow: `validate → ensure_runtime → ensure_avd → parse APK →
ensure_running (start emulator if needed, wait online and booted) → adb install -r -g →
resolve activity (manifest → PackageManager → monkey) → dismiss keyguard → am start →
focus emulator window`.

## Build and test

### Windows (primary target)

```powershell
cargo build --release
# output: target\release\tinyxdroid.exe
```

Requires stable Rust with the MSVC toolchain. `rfd`, `winreg`, `windows-sys`,
and `eframe` are installed automatically.

### Cross-compile from Linux (Windows)

```bash
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin --locked
cargo xwin build --release --target x86_64-pc-windows-msvc
# output: target\x86_64-pc-windows-msvc\release\tinyxdroid.exe
```

### macOS (Intel and Apple Silicon)

The GitHub Actions workflow
[`.github/workflows/release-macos.yml`](.github/workflows/release-macos.yml)
builds two separate DMGs on a macOS runner for tags matching `v*` (or manually
via **Actions → Build macOS DMGs → Run workflow**):

- `dist/tinyxdroid-macos-x64.dmg` — target `x86_64-apple-darwin` (Intel Mac)
- `dist/tinyxdroid-macos-arm64.dmg` — target `aarch64-apple-darwin` (Apple Silicon)

Local build on a Mac (requires Xcode Command Line Tools):

```bash
rustup target add x86_64-apple-darwin aarch64-apple-darwin
cargo build --release --features gui --target x86_64-apple-darwin
bash scripts/build_macos_dmg.sh x86_64-apple-darwin x64
cargo build --release --features gui --target aarch64-apple-darwin
bash scripts/build_macos_dmg.sh aarch64-apple-darwin arm64
# output: dist/tinyxdroid-macos-x64.dmg and dist/tinyxdroid-macos-arm64.dmg
```

The script creates `TinyXDroid.app` (`Info.plist` + `.icns` icon), applies an
ad-hoc signature, and creates a DMG containing the app and an `Applications`
symlink for drag-to-install. The macOS builds have not been run on physical Mac
hardware from the Linux development environment; the workflow produces the DMGs,
and `cargo check` passes for both macOS targets.

### Core tests (no GUI; Linux/Windows/macOS)

```bash
cargo test --no-default-features
```

GUI tests (Linux headless egui layout tests):

```bash
cargo test --features gui
```

Optional tests against a real APK or network:

```bash
# parser test on a real APK
TINYXDROID_TEST_APK=/path/to/app.apk \
  cargo test --no-default-features parses_external_apk -- --ignored --nocapture

# HTTPS smoke test using the same agent as the downloader
cargo test --no-default-features https_download -- --ignored --nocapture
```

## Roadmap

- **Phase 0 (done):** Rust project scaffold, real runtime manifests, downloader
  (resume + SHA-1), safe zip extraction, AVD generator, adb wrapper, standalone
  AXML parser (tested on a real F-Droid APK), install/launch/stop engine, `.apk`
  association, egui GUI, CLI. v0.1.1–v0.1.3 fixed TLS, hidden console windows, and
  boot diagnostics. v0.2.0–v0.2.1 moved to Android 17 and fixed runtime updates.
  v0.3.0–v0.3.4 added the Windows installer and fixed the wizard layout and
  scrolling. v0.4.0 added macOS Intel and Apple Silicon DMG installers.
  v0.5.0 relicensed the project under GPL-3.0-only and translated all public
  documentation and release notes to English. v0.5.1 adds automatic low-memory
  mode so TinyXDroid can run on 8 GB laptops with a lighter Android profile.
  v0.5.2 fixes the Apple Silicon emulator launch (`arm64` AVD CPU arch), makes
  the default profile lighter and faster, and fails fast on emulator crashes.
  v0.5.3 forces host GPU rendering on Windows so the emulator uses the real GPU
  instead of falling back to slow software rendering. v0.5.4 fixes the Windows
  in-app updater so the new version is actually installed and restarted.
  v0.6.0 adds the in-app Settings menu with dark/light theme, log visibility,
  audio, microphone, camera, resolution, orientation, GPU, RAM/CPU and quickboot
  controls saved to `state/settings.json`. v0.6.1 fixes the header layout so
  the subtitle wraps under the title instead of overlapping the top buttons.
- **Phase 1 (in progress):** end-to-end testing on real Windows (WHPX/AEHD,
  runtime download, Android 17 boot, Open with `.apk`, window focus) and macOS
  (Hypervisor.framework, runtime download, APK launch), plus common APKs and one
  light game.
- **Phase 2:** headless emulator + scrcpy-server streamed into the egui window,
  app list with icons, tray and warm VM, onboarding and WHPX/AEHD/HVF checks,
  more robust downloader.
- **Phase 3:** keymapping, RAM/CPU/resolution/GPU settings, multi-instance,
  offline fat build, code signing/notarization, updater polish.

## License and third-party notes

- TinyXDroid source code: **GNU General Public License v3.0 only
  (GPL-3.0-only)**. See [`LICENSE`](LICENSE).
- Runtime components (Android Emulator, Platform-Tools, Google APIs system image)
  are **not** bundled in the repository or app. They are downloaded directly
  from Google servers on first run and are subject to their respective Google SDK
  licenses. By running the bootstrap, users accept those licenses.
- `tinyxdroid.exe` and `TinyXDroid.app` are independent projects and are not
  affiliated with Google or BlueStacks.
