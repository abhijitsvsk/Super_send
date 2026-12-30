<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="ui/src/assets/runner-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="ui/src/assets/runner-light.png" />
  <img alt="Super Send Logo" src="ui/src/assets/runner-dark.png" width="124" />
</picture>

# Super Send

**Send files, links, and messages straight between your phone, laptop, and other devices on the same Wi-Fi or hotspot.**

Encrypted peer-to-peer over direct QUIC (`BBR3`, `RelayMode::Disabled`). No cloud, no accounts, no mobile data.

<p>
  <a href="https://github.com/abhijitsvsk/Super_send/actions"><img alt="CI Status" src="https://img.shields.io/github/actions/workflow/status/abhijitsvsk/Super_send/android-e2e.yml?style=flat-square&label=CI&color=111111" /></a>
  <img alt="Version" src="https://img.shields.io/badge/version-1.0.0%20(vCode%201013)-111111?style=flat-square" />
  <img alt="Platforms" src="https://img.shields.io/badge/Android%20%26%20Windows%20tested-Fedora%20CI%20build-1f1f24?style=flat-square" />
  <img alt="Transport" src="https://img.shields.io/badge/QUIC-BBR3%20%C2%B7%20Relay%20Disabled-27272a?style=flat-square" />
  <img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-3f3f46?style=flat-square" />
</p>

<p>
  <a href="#why-i-built-it">Why</a> ·
  <a href="#download--use">Download & Use</a> ·
  <a href="#features">Features</a> ·
  <a href="#how-it-works">How It Works</a> ·
  <a href="#battery-safe-android-modes">Battery Safe</a> ·
  <a href="#build--install">Build & Install</a> ·
  <a href="#scripts">Scripts</a> ·
  <a href="#security--privacy">Security</a>
</p>

<br />

<img src="docs/preview.png" alt="Super Send running on Windows and Android over the same Wi-Fi" width="900" />

</div>

---

## Why I built it

I got tired of opening heavy desktop WhatsApp or web chat just to move a PDF, screenshot, or link from my phone to my laptop right before an exam or meeting. Cloud apps bounce local files through remote servers and compress photos. Quick browser drop tools forget history the second you close the tab.

Super Send treats each of your own devices as a normal 1-on-1 chat over your local Wi-Fi or phone hotspot.

| | Super Send | Cloud Messengers | Quick LAN Drop Tools |
|---|:---:|:---:|:---:|
| Works with zero internet (`RelayMode::Disabled`) | Yes | No | Usually |
| Saved 1-on-1 chat history + FTS5 search | Yes | Yes | No |
| Permanent encrypted pairing (Ed25519 + 6-digit SAS) | Yes | Account-based | One-off |
| Manual download + 24h temporary `Open` | Yes | Partial | No |
| Battery-safe default for older phones | Yes | Cloud push | Often kills transfers |
| Local Wi-Fi Android app updates (OTA) | Yes | Store-only | No |

**Platform status:** Tested on real **Windows** and **Android** devices. **Fedora Linux** `.rpm` and `.AppImage` bundles build in CI on every push, but are not yet verified on real Fedora hardware.

---

## Download & Use

### 1. Download the app

| Platform | Where to get it | Status |
|---|---|---|
| **Windows (x64)** | Open the latest green run in [GitHub Actions](https://github.com/abhijitsvsk/Super_send/actions) and download `super-send-windows-x64` (`Super Send_1.0.0_x64-setup.exe`), or check [Releases](https://github.com/abhijitsvsk/Super_send/releases) once published. | Tested on real hardware |
| **Android (ARM64)** | Download the signed release `.apk` from [Releases](https://github.com/abhijitsvsk/Super_send/releases) once published, or build your own locally with `.\scripts\release-android.ps1` (CI only builds an `x86_64` emulator APK). | Tested on real hardware |
| **Fedora Linux (x64)** | Open the latest green run in [GitHub Actions](https://github.com/abhijitsvsk/Super_send/actions) and download `super-send-fedora-linux-x64` (`.rpm` or `.AppImage`). | CI build (untested on hardware) |

*Note: GitHub requires being signed in to download files from Actions artifacts.*

### 2. First-time setup (takes ~1 minute)

1. Connect both devices to the **same Wi-Fi** (or turn on your **phone's hotspot** and connect your laptop to it). No internet is needed.
2. Open **Super Send**. On first launch, a skippable 3-step setup lets you:
   - **Name this device** (how your other devices see it in chats).
   - **Choose save folder** (optional; Android also has a button for **Allow Unrestricted Battery**).
   - **Pair your first device.**
3. **Pair once:**
   - On device A, stay on **Show QR / Ticket**. *(You can also reopen this anytime via **Pair Device** in the sidebar.)*
   - On device B, switch to **Scan / Paste Ticket**, tap **Scan QR Code** (or **Use Offline Camera Scanner**), and scan device A's screen. You can also copy and paste the `localinbox://pair/...` ticket manually.
   - Confirm the **6-digit code** matches on both screens, and tap **Approve** if prompted. You only have to pair once.

### 3. Send & receive

- **Messages & links:** pick the paired device chat and send normally. Use **Send Clipboard** to push copied text or files in one tap.
- **Files & folders:** drag-and-drop on desktop, paste screenshots or files with `Ctrl+V`, pick a folder (auto-zipped), or share straight from Android's **Share** menu. Files wait in a staging bar until you press **Send**.
- **Receiving:** nothing fills your storage automatically. Tap **Open** to view via a temporary 24-hour cache, or **Download** to save into your chosen folder.
- **Updating Android later:** once paired, push a newer signed APK straight from your laptop over Wi-Fi inside Device Info (**Send Update to Phone**).

> **Devices not finding each other?** Make sure both are on the same Wi-Fi/hotspot and not on a guest network with client isolation. On Windows, run `.\scripts\add-firewall-rule.ps1` as Administrator (on Fedora, run `./scripts/add-firewalld-rule.sh`). You can also press **Sync** in the chat header or **Test Connection** inside Device Info.

---

## Features

### Chat and search
- **1-on-1 device chats:** collapsible sidebar sorted by latest message, with unread counts, last-message previews, online indicators, and `Re-pair` alerts.
- **Find anything offline:** `All | Links | Files | Media` filter tabs, SQLite FTS5 search, `Load older` pagination, and 5-second `Undo` on delete.
- **Dark and light sketch UI:** obsidian dark default with a one-tap light toggle and a 3-step skippable first-run setup (device name, save folder, optional pairing).
- **Backup export and import:** export conversations to a local `.json` file and import them back from Settings.
- **Multi-device send & clipboard:** pick which paired device receives shared content, or tap **Send Clipboard** to push copied text or files in one step.

### Files, folders, and media
- **Copy, paste, and stage before sending:** drag-and-drop on desktop, screenshot paste, native Windows `Ctrl+C`/`Ctrl+V` file paste (`CF_HDROP`), Linux `text/uri-list` paste, and Android Share-Sheet support. Pasted, attached, and dropped files land in a draft staging tray until you hit Send.
- **Send whole folders:** packs folders into an uncompressed ZIP in pure Rust so they transfer as a single verified file.
- **Manual downloads by default:** both laptop and phone wait for you to click **Download**. Override globally or per device (`Off`, `Under 10 MB`, `Under 50 MB`, or `Always`).
- **Open without saving permanently:** **Open** fetches into a temporary `preview_cache/` that clears automatically after 24 hours.
- **Compact mobile cards & desktop lightbox:** 2-row file cards on phones, consecutive photo album grids, JPEG thumbnails (`<= 320 px`), optional desktop video poster frames (when system `ffmpeg` is installed), and a desktop image viewer with fit-to-screen, `-` / `Fit` / `+` zoom, `Ctrl+Wheel`, `←` / `→` navigation, and `Esc` to close.
- **Custom save folders:** pick any writable folder on Windows or Linux (including another drive). On Android, use Scoped Storage (`ACTION_OPEN_DOCUMENT_TREE`) for any folder or SD card. Changing the folder only affects new files.
- **Storage cleanup:** `Reclaim Space` runs race-safe `iroh-blobs` garbage collection (`temp_tag` + `gc_dirty`) and frees deleted message blobs. `Clear Temp Cache` wipes `preview_cache/`.

### Reliability, pairing, and discovery
- **Direct encrypted transfers:** `iroh 1.7.0` QUIC with `BBR3` congestion control, `BLAKE3` checks (`iroh-blobs 0.103.1`), free-disk-space preflight, `Cancel` and `Retry`, sender upload progress, and `Saved on ...` confirmation receipts.
- **Ordered offline queueing:** messages and files sent while the other device sleeps stay queued in order (`last_sent_seq`) and flush when you reconnect or press **Sync**.
- **Permanent pairing with mutual approval:** Ed25519 keys live in Windows Credential Manager / OS keyring on desktop and Android Keystore (AES-GCM wrapped) on Android. Pairing uses expiring QR tickets (`uqr` + native ML Kit scanner + offline `jsqr` fallback), matching 6-digit SAS codes on both screens, a 30-second **Approve** prompt, and automatic stale-QR regeneration.
- **Resilient LAN discovery:** Ed25519-signed UDP beacons (`42425`) with subnet-accurate IPv4 directed broadcasts, optional dual-stack IPv6 link-local binding, mDNS, hotspot gateway fallback, parallel reconnect racing, and a **Test Connection** card in Device Info. Device renames sync automatically via `SyncFrame::Hello`.

### Everyday polish
- **Private notifications:** optional **Hide message text in notifications** toggle, Android tap-to-open chat deep-links, and Android transfer progress notifications with **Cancel** and **Share**.
- **Android Quick Settings tile:** add **Super Send Sync** to your shade to trigger a quick sync without opening Settings.
- **Desktop tray & autostart:** close-to-tray with graceful Quit, optional **Start with system** (`--hidden`), unfocused notifications, and single-instance locking.
- **Local Wi-Fi Android OTA updates:** push signed APKs from a paired laptop with sidecar `.json` metadata, live `%` / `Mbps` progress, and strict cert + `versionCode` verification.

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
| App shell | Tauri `2.13.1` |
| UI | Svelte 5, TypeScript `5.8`, Vite `6` |
| Core engine | Rust (`crates/core`) |
| Networking & blobs | `iroh 1.7.0` (`BBR3`, `RelayMode::Disabled`), `iroh-blobs 0.103.1` (`BLAKE3`), `iroh-mdns-address-lookup 0.4.0` |
| Database | SQLite via `sqlx 0.8.6` (WAL mode, foreign keys, FTS5) |
| Identity keys | Ed25519 (Android Keystore / Windows Credential Manager / Secret Service) |

---

## Battery-Safe Android Modes

Older phones with Battery Saver on all day need honest trade-offs:

| Mode | Default | Background behavior | How messages arrive |
|---|:---:|---|---|
| **Battery Safe** | On | No idle polling | Queued on sender; arrives when you open Super Send |
| **Sync While Charging (Wi-Fi)** | Optional | Only runs while plugged in on Wi-Fi | Android `JobScheduler` triggers background sync while charging |
| **Stay Connected in Background** | Off | Low–moderate persistent Wi-Fi listener | Instant notifications (tap jumps straight to that chat) |

Transfers acquire a `wifiLock` only while active. Settings shows your live Battery Saver and Android optimization (`Unrestricted` / `Restricted`) status with a shortcut to system battery settings.

---

## Build & Install

### Prerequisites
- Rust (stable) + Cargo
- Node.js 22+ and `pnpm`
- For Android: Android SDK, NDK `28.2.13676358`, Java 17, and the `aarch64-linux-android` Rust target

### Check & test
```powershell
pnpm --dir ui install --frozen-lockfile
pnpm --dir ui check
pnpm --dir ui build
cargo test --workspace
```

### Windows (`.exe` + NSIS installer)
```powershell
cd src-tauri
npx @tauri-apps/cli@2 build --bundles nsis --ci
```
Output: `target/release/bundle/nsis/Super Send_1.0.0_x64-setup.exe`

The installer is per-user (no UAC prompt).

### Signed Android ARM64 APK
Requires `src-tauri/gen/android/keystore.properties` pointing to your release keystore (never committed to Git):
```powershell
.\scripts\release-android.ps1
```
Output: `src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk`

Back up your `.jks` keystore offline. Losing it prevents in-place APK and OTA upgrades.

### Fedora Linux (`.rpm` / `.AppImage`)
GitHub Actions builds both `.rpm` and `.AppImage` bundles in [`.github/workflows/android-e2e.yml`](.github/workflows/android-e2e.yml). Those artifacts are CI-built and have not yet been tested on real Fedora hardware.

### Dual-boot (Windows + Fedora)
Each OS keeps its own Ed25519 key and SQLite database on its native filesystem. Pair your phone once with Windows and once with Fedora so each appears as its own chat.

---

## Scripts

| Script | Purpose |
|---|---|
| `scripts/release-android.ps1` | Builds the signed Android release APK |
| `scripts/run-android-e2e.ps1` | Runs Maestro flows, cold-start share intent, and strict R8 logcat crash gate |
| `scripts/verify-local-env.ps1` | Checks Windows process count, UDP `42424`/`42425`, firewall rules, and SQLite peer state |
| `scripts/add-firewall-rule.ps1` | Optional elevated Windows Firewall rules (Private networks only, UDP `42424`/`42425`) |
| `scripts/add-firewalld-rule.sh` | Optional Fedora `firewalld` rules (UDP `42424`/`42425` + `mdns`) |
| `scripts/install-context-menu.ps1` | Optional Windows Explorer right-click **Send to Super Send** entry (`-Uninstall` to remove) |

---

## Project Layout

```text
Super_send/
├── crates/
│   ├── core/          # Rust engine (iroh QUIC, LAN beacon, folder ZIP, SQLite FTS5, thumbnails, blobs)
│   └── bench-cli/     # Headless test-peer & throughput benchmark CLI
├── src-tauri/         # Tauri 2 shell, tray/autostart/notifications, Android Kotlin bridge & Sync tile
├── ui/                # Svelte 5 + TypeScript sketch UI & assets
├── tests/             # Desktop WebdriverIO E2E & Android Maestro flows
├── scripts/           # Android release, E2E gate, firewall, context menu & diagnostics helpers
├── docs/              # README preview image
├── PRIVACY.md         # Local-only privacy guarantees
└── SECURITY.md        # Crypto, ports, OTA verification & path safety
```

---

## Security & Privacy

- **Local-only:** no cloud backend, relays, telemetry, or ads. See [PRIVACY.md](PRIVACY.md).
- **Hardened transport & paths:** direct QUIC (`UDP 42424`), signed LAN beacons (`UDP 42425`), Ed25519 + 6-digit SAS pairing, `BLAKE3` checks, revoked/untrusted peer checks, and Rust-enforced path containment. See [SECURITY.md](SECURITY.md).
- **CI checks** (`.github/workflows/android-e2e.yml`): `cargo test --workspace`, ARM64 compilation, Android Maestro flows + strict R8 logcat crash gate + in-place upgrade smoke, Windows WebdriverIO E2E, and Fedora `.rpm`/`.AppImage` bundling.

---

<div align="center">

Licensed under **[Apache-2.0](LICENSE)**

</div>
