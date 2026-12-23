# Super Send

Fast, local-only, encrypted personal inbox for Android, Windows, and Fedora Linux.

- **Zero cloud, zero accounts, zero mobile data** (strict `RelayMode::Disabled`).
- **Phone hotspot first-class support** (direct default-gateway probing + manual IP + one-time pairing ticket with 6-digit SAS code).
- **One-time permanent pairing** tied to each device's Ed25519 `NodeId` (each dual-boot OS gets its own `NodeId` and SQLite DB).
- **Persistent local history** in SQLite (`WAL` + `FTS5` instant search).
- **Fast resumable transfers** over QUIC (`BBR3` on both desktop and Android) + `iroh-blobs` (BLAKE3 verified streaming, chunk-range resume, `TryReference` zero-copy export).
- **Android phone extras**: Share-Sheet (`ACTION_SEND` / `ACTION_SEND_MULTIPLE`), `connectedDevice` foreground keep-alive service (`WifiLock` + partial `WakeLock` held only while transferring), Android Keystore-wrapped identity key, and `allowBackup="false"`.

## Repository Layout

1. `crates/core` — Shared pure-Rust engine (DB, offline `iroh` endpoint, pairing, sync protocol, resumable transfers).
2. `crates/bench-cli` — Headless CLI for loopback / LAN / hotspot testing and speed benchmarking.
3. `src-tauri` — Thin Tauri 2 desktop (Windows/Linux) + Android shell.
4. `ui-test` — Minimal barebones HTML test UI (polished WhatsApp-style UI deferred until core + real-device hotspot testing are finished).

## Build & Test

```powershell
# Run core tests
cargo test --workspace

# Run headless 100 MiB encrypted loopback benchmark
cargo run --release -p bench-cli -- loopback --size-mb 100 --runs 3 --mode bbr3

# Build Windows app (embeds ui-test with Tauri custom-protocol)
cd src-tauri
npx --yes @tauri-apps/cli@2 build --no-bundle

# Build stripped Android ARM64 release APK
npx --yes @tauri-apps/cli@2 android build --apk --target aarch64 --ci
```

*Note: internal crate/package identifiers (`local-inbox-core`, `dev.localinbox.app`) and the pairing URI prefix (`localinbox://pair/...`) are kept unchanged for compatibility during active development.*

Licensed under Apache-2.0.
