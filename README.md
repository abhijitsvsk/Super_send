# Super Send

A fast, **local-only**, encrypted personal inbox and large-file transfer app for **Android**, **Windows**, and **Fedora Linux**.

No cloud servers. No relays. No mobile data needed. Everything travels directly between your paired devices over local Wi-Fi or your phone's hotspot.

## Features

- **Left-side collapsible chat list** (inspired by WhatsApp's desktop layout) where every conversation is a direct 1-on-1 chat between paired devices — no fake "Saved Notes" room.
- **Obsidian & Monochrome dark theme** (default dark mode, with Light / Dark toggle in Settings — matched to the custom speedster silhouette logo).
- **Organized personal inbox:** sliding `All | Links | Files | Media` filter tabs plus instant SQLite FTS5 search.
- **Fast direct transfers:** QUIC (`BBR3`), `RelayMode::Disabled`, BLAKE3 integrity verification, drag-and-drop on desktop, Android Share-Sheet integration, and live Mbps progress bars.
- **One-time permanent pairing:** Ed25519 keys (Android Keystore + OS keyring on desktop), offline SVG QR codes, Android camera QR scan, and 6-digit SAS verification.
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

### Windows Release
```powershell
cd src-tauri
npx @tauri-apps/cli@2 build --no-bundle --ci
```

### Signed Android ARM64 APK
Requires `src-tauri/gen/android/keystore.properties` pointing to your release keystore (never committed):
```powershell
.\scripts\release-android.ps1
```

### Fedora Linux (`.rpm` / `.AppImage`)
CI builds both `.rpm` and `.AppImage` automatically in GitHub Actions (`.github/workflows/android-e2e.yml`).

## License

Apache-2.0
