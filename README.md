# Super Send

A fast, **local-only**, encrypted personal inbox and large-file transfer app for **Android**, **Windows**, and **Fedora Linux**.

No cloud servers. No relays. No mobile data needed. Everything travels directly between your paired devices over local Wi-Fi or your phone's hotspot.

## Features

- **Left-side collapsible chat list** (inspired by WhatsApp's desktop layout) where every conversation is a direct 1-on-1 chat between paired devices — no fake "Saved Notes" room.
- **Pencil doodle UI & dark/light theme** (default dark mode, matched to the custom speedster silhouette logo).
- **3-step skippable first-run setup:** name your device, choose where new files are saved (+ optional Android battery shortcut), and optionally pair your first device. Existing users never see it.
- **Custom save folder:**
  - **Windows / Linux:** choose any writable folder in Settings (or during setup). Open and Show in folder work cleanly on custom drives. *Note on Windows:* saving to a different drive than app data (for example `D:\` while app data is on `C:\`) keeps a backup copy inside the local blob store.
  - **Android:** choose any folder or SD card using Android's system folder picker (`ACTION_OPEN_DOCUMENT_TREE`). Changing folders only affects **new** received files — existing files stay where they are.
- **Organized personal inbox:** sliding `All | Links | Files | Media` filter tabs plus instant SQLite FTS5 search and offline **Export Chat History (.json)**.
- **Fast direct transfers:** QUIC (`BBR3`), `RelayMode::Disabled`, BLAKE3 integrity verification, drag-and-drop on desktop, Android Share-Sheet integration (with safe auto-cleanup of temp staging files), and live Mbps progress bars.
- **Everyday polish:** desktop system tray & close-to-tray, optional autostart (`--hidden`), desktop notifications when unfocused, 1-tap Android Battery Saver shortcut, and optional Windows Firewall helper (`scripts/add-firewall-rule.ps1`).
- **One-time permanent pairing:** Ed25519 keys (Android Keystore + OS keyring on desktop), Ed25519-signed UDP LAN discovery beacons (`42425`), offline SVG QR codes, Android camera QR scan (ML Kit with 100% offline `jsqr` fallback), and 6-digit SAS verification.
- **Local-only Android OTA updates:** Push signed APKs directly from your paired laptop to your phone over Wi-Fi (`PackageInstaller` Session API with cert verification).

## Build & Run

### Prerequisites
- Rust (stable) + Cargo
- Node.js 22+ and `pnpm`
- For Android: Android SDK/NDK (`28.2.13676358`) and `aarch64-linux-android` / `x86_64-linux-android` Rust targets

### Frontend (`ui/`)
```powershell
pnpm --dir ui install --frozen-lockfile
pnpm --dir ui check
pnpm --dir ui build
```

### Tests
```powershell
cargo test --workspace
```

### Windows Release (Executable + NSIS Installer)
```powershell
cd src-tauri
npx @tauri-apps/cli@2 build --bundles nsis --ci
```

If Windows Defender Firewall blocks peer discovery on your private Wi-Fi network, run the optional helper in an elevated PowerShell window:
```powershell
.\scripts\add-firewall-rule.ps1
```

### Signed Android ARM64 APK
Requires `src-tauri/gen/android/keystore.properties` pointing to your release keystore (never committed):
```powershell
.\scripts\release-android.ps1
```

### Fedora Linux (`.rpm` / `.AppImage`)
CI builds both `.rpm` and `.AppImage` automatically in GitHub Actions (`.github/workflows/android-e2e.yml`).

### Dual-Boot (Windows + Fedora) Note
Each OS stores its own Ed25519 identity key and SQLite database separately, so pair your phone once with Windows and once with Fedora — both appear as separate 1-on-1 chats.

## Privacy & Security

See [PRIVACY.md](PRIVACY.md) and [SECURITY.md](SECURITY.md).

## License

Apache-2.0
