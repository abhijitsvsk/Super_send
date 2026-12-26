<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="ui/src/assets/runner-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="ui/src/assets/runner-light.png" />
  <img alt="Super Send Logo" src="ui/src/assets/runner-dark.png" width="132" />
</picture>

# Super Send

**Fast, strictly local-only, encrypted chat & large-file transfer between Android, Windows, and Fedora Linux.**

*No cloud servers. No relays. No accounts. No mobile data needed.*

<p>
  <a href="https://github.com/abhijitsvsk/Super_send/actions"><img alt="CI Status" src="https://img.shields.io/github/actions/workflow/status/abhijitsvsk/Super_send/android-e2e.yml?style=flat-square&label=CI&color=111111" /></a>
  <img alt="Version" src="https://img.shields.io/badge/version-1.0.0%20(vCode%201011)-111111?style=flat-square" />
  <img alt="Platforms" src="https://img.shields.io/badge/platforms-Android%20%7C%20Windows%20%7C%20Fedora-1f1f24?style=flat-square" />
  <img alt="Transport" src="https://img.shields.io/badge/QUIC-BBR3%20%C2%B7%20Relay%20Disabled-27272a?style=flat-square" />
  <img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-3f3f46?style=flat-square" />
</p>

<p>
  <a href="#why-super-send">Why Super Send</a> ·
  <a href="#features">Features</a> ·
  <a href="#how-it-works">How It Works</a> ·
  <a href="#build--install">Build & Install</a> ·
  <a href="#battery-safe-android-modes">Battery Safe</a> ·
  <a href="#security--privacy">Security</a>
</p>

</div>

---

## Why Super Send

Most "send to myself" apps bounce your files through someone else's cloud, compress your images, or stop working the moment your Wi-Fi loses internet. **Super Send** treats your own devices like real 1-on-1 contacts over a direct encrypted tunnel on your local Wi-Fi or phone hotspot.

| | Super Send | Cloud Messengers | Quick LAN Drop Tools |
|---|:---:|:---:|:---:|
| **Zero cloud / zero internet required** | Yes (`RelayMode::Disabled`) | No | Usually |
| **Persistent 1-on-1 chat history + search** | Yes (SQLite WAL + FTS5) | Yes | No |
| **End-to-end encrypted permanent pairing** | Yes (Ed25519 + SAS) | Account-based | One-off |
| **Manual download + 24h Open-without-saving** | Yes | Partial | No |
| **Battery-safe default for older phones** | Yes | Uses cloud push | Often kills transfers |
| **Local-only Android app updates (Wi-Fi OTA)** | Yes | Store-only | No |

---

## Features

### Messaging & Organization
- **WhatsApp-style 1-on-1 device chats** — a collapsible left sidebar lists every paired device (no fake "Saved Notes" room), complete with unread badges, last-message previews, online indicators, and instant `Re-pair` alerts.
- **Pencil-doodle UI in Dark & Light mode** — obsidian monochrome default theme with a custom speedster silhouette logo and one-tap Light/Dark toggle.
- **Sliding `All | Links | Files | Media` filter tabs** paired with full-text **SQLite FTS5** search across messages, URLs, and filenames.
- **Offline chat backup** — export your conversations to a clean local `.json` file right from Settings.
- **3-step skippable first-run setup** — name your device, choose your save folder, and optionally pair your first device. Existing users never see it.

### Files & Media Control
- **Direct high-speed transfers** — QUIC (`iroh 1.7.0`, `BBR3` congestion control) with `BLAKE3` verification (`iroh-blobs`), drag-and-drop on desktop, **`Ctrl+V` screenshot paste** on Windows/Linux, and Android Share-Sheet integration.
- **Manual downloads by default (both laptop & phone)** — nothing fills your storage automatically. Choose `Off — ask me`, `Under 10 MB`, `Under 50 MB`, or `Always` in Settings.
- **Open without downloading permanently** — tap **Open** to view via a temporary `preview_cache/` (auto-cleaned after 24 hours), or tap **Download** to save permanently.
- **Cancel, Retry & live progress** — stop any in-flight transfer immediately, retry cleanly, and see inline **JPEG image thumbnails** (`<= 320 px`) before downloading.
- **Custom save folders everywhere:**
  - **Windows / Linux:** choose any writable folder (even another drive like `D:\`); **Open** and **Show in folder** both work cleanly.
  - **Android:** full Scoped Storage custom folder picker (`ACTION_OPEN_DOCUMENT_TREE`) — save to any folder or SD card. Changing folders only applies to **new** files.
- **Quiet offline queueing & real Sync** — messages and files sent while the other device sleeps stay queued safely and deliver automatically on reconnect.

### Pairing, Discovery & Polish
- **One-time permanent pairing** — Ed25519 keys stored in **Windows Credential Manager** / OS keyring on desktop and **Android Keystore (AES-GCM wrapped)** on Android. Restarting never asks you to re-pair.
- **Auto-discovery that survives hotspot & router quirks** — Ed25519-signed UDP LAN discovery beacons (`42425`), mDNS, hotspot gateway fallback, and a built-in **Test Connection** diagnostic card inside Device Info.
- **Offline QR scanning** — SVG QR codes (`uqr`) with native Android ML Kit scanner plus a 100% offline in-app `jsqr` camera fallback.
- **Desktop everyday polish** — system tray with close-to-tray, optional **Start with system** (`--hidden`), unfocused desktop notifications, and single-instance protection.
- **Local-only Android OTA updates** — push signed APKs straight from your paired laptop over Wi-Fi with live `%` / `Mbps` progress and strict cert + `versionCode` checks.

---

## How It Works

```mermaid
flowchart LR
  subgraph Phone["Android Phone"]
    A_UI["Svelte 5 UI"]
    A_CORE["Rust Core (iroh QUIC BBR3)"]
    A_KS["Android Keystore"]
    A_DB["SQLite WAL + FTS5"]
    A_UI <--> A_CORE
    A_CORE --- A_KS
    A_CORE --- A_DB
  end

  subgraph Laptop["Windows / Fedora Laptop"]
    D_UI["Svelte 5 UI"]
    D_CORE["Rust Core (iroh QUIC BBR3)"]
    D_KR["OS Keyring"]
    D_DB["SQLite WAL + FTS5"]
    D_UI <--> D_CORE
    D_CORE --- D_KR
    D_CORE --- D_DB
  end

  A_CORE <== "Direct Encrypted QUIC (UDP 42424) · No Relay" ==> D_CORE
  A_CORE <-. "Signed LAN Beacon (UDP 42425)" .-> D_CORE
```

| Layer | Technology |
|---|---|
| **Desktop / Mobile Shell** | Tauri 2 (`2.13.1`) |
| **Frontend** | Svelte 5 + TypeScript + Vite |
| **Core Engine** | Rust (`crates/core`) |
| **Networking & Integrity** | `iroh 1.7.0` (`BBR3`, `RelayMode::Disabled`) + `iroh-blobs 0.103.1` (`BLAKE3`) |
| **Local Database** | SQLite (WAL mode, foreign keys, FTS5 full-text search) |
| **Identity Keys** | Ed25519 (Android Keystore / Windows Credential Manager / Secret Service) |

---

## Battery-Safe Android Modes

Older phones with Battery Saver always enabled deserve honest trade-offs — without fake cloud wake-ups:

| Mode | Default | Background Drain | How Messages Arrive |
|---|:---:|:---:|---|
| **Battery Safe** | On | **0%** | Queued safely on sender; arrives in `< 1s` when you open Super Send |
| **Sync While Charging (Wi-Fi)** | Optional | **~0% unplugged** | Android `JobScheduler` nudges sync only while plugged in on Wi-Fi |
| **Stay Connected in Background** | Off | Low–Moderate | Quiet persistent Wi-Fi listener + instant notifications (tap opens that chat) |

Settings also shows your live **Battery Saver** and **Optimization (`Unrestricted` / `Restricted`)** status, plus a 1-tap shortcut to Android Battery settings and **Clear Temp Cache**.

---

## Build & Install

### Prerequisites
- **Rust** (stable) + Cargo
- **Node.js 22+** and **`pnpm`**
- **For Android:** Android SDK / NDK (`28.2.13676358`), Java 17, and `aarch64-linux-android` Rust target

### Quick Check & Tests
```powershell
pnpm --dir ui install --frozen-lockfile
pnpm --dir ui check
pnpm --dir ui build
cargo test --workspace
```

### Windows (`.exe` + NSIS Installer)
```powershell
cd src-tauri
npx @tauri-apps/cli@2 build --bundles nsis --ci
```
Output: `target/release/bundle/nsis/Super Send_1.0.0_x64-setup.exe`

> **Firewall tip (optional):** The installer is per-user (no admin UAC prompt). If Windows Defender Firewall blocks peer discovery on your private Wi-Fi, run:
> ```powershell
> .\scripts\add-firewall-rule.ps1
> ```

### Signed Android ARM64 APK
Requires `src-tauri/gen/android/keystore.properties` pointing to your release keystore *(never committed to Git)*:
```powershell
.\scripts\release-android.ps1
```
Output: `src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk`

> **Back up your `.jks` keystore offline** — losing it prevents in-place APK / OTA upgrades.

### Fedora Linux (`.rpm` / `.AppImage`)
Both `.rpm` and `.AppImage` bundles build automatically in GitHub Actions (`.github/workflows/android-e2e.yml`).

### Dual-Boot (Windows + Fedora)
Each OS keeps its own Ed25519 identity key and SQLite database on its native filesystem. Pair your phone once with Windows and once with Fedora — both show up cleanly as separate 1-on-1 chats.

---

## Project Layout

```text
Super_send/
├── crates/
│   ├── core/          # Pure-Rust engine (iroh QUIC, LAN beacon, SQLite FTS5, thumbnails, blobs)
│   └── bench-cli/     # Headless test-peer & throughput benchmark CLI
├── src-tauri/         # Tauri 2 shell, tray/autostart/notifications, Android Kotlin bridge
├── ui/                # Svelte 5 + TypeScript doodle UI & assets
├── tests/             # Desktop WebdriverIO E2E & Android Maestro UI flows
├── scripts/           # Release APK & optional Windows firewall helper scripts
├── PRIVACY.md         # Local-only privacy guarantees
└── SECURITY.md        # Crypto, ports, OTA verification & path safety
```

---

## Security & Privacy

- **Zero cloud / zero telemetry / zero ads** — see [PRIVACY.md](PRIVACY.md).
- **Direct QUIC (`UDP 42424`)**, signed LAN discovery beacons (`UDP 42425`), **Ed25519 + 6-digit SAS** pairing, **BLAKE3** verification, and Rust-enforced path safety — see [SECURITY.md](SECURITY.md).
- Automated checks cover core unit & network E2E tests (`crates/core/tests/e2e_network.rs`), desktop WebdriverIO (`tests/desktop-e2e/`), and Android Maestro + strict R8 logcat crash gating (`.github/workflows/android-e2e.yml`).

---

<div align="center">

Licensed under **[Apache-2.0](LICENSE)** · Built for fast, private device-to-device sharing.

</div>
