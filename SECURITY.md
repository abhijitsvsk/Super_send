# Security Architecture — Super Send

## Transport & Cryptography
- **Protocol:** Direct QUIC (`iroh 1.7.0`) with **`RelayMode::Disabled`** and `BBR3` congestion control.
- **Device Identity:** Ed25519 keypairs stored in Android Keystore (AES-GCM wrapped) on Android and the OS keyring on desktop.
- **Integrity:** All transferred files and Android OTA update APKs are verified with **BLAKE3** content hashes (`iroh-blobs`).
- **Pairing:** One-time pairing tickets contain single-use expiring nonces; both screens display a symmetric 6-digit SAS code derived from both Ed25519 identities and the nonce. Unsolicited pairing requests and untrusted peers are rejected.

## Local Network Ports
- **UDP `42424`:** Direct encrypted QUIC sync & file transfer port.
- **UDP `42425`:** Ed25519-signed local LAN discovery beacon (rejects oversized frames, invalid signatures, non-local IPs, clock skew >120 s, and untrusted peers; uses OS-observed source IP).

## Android OTA Updates
- Signed APKs pushed over local Wi-Fi are verified against:
  - Package name match (`dev.localinbox.app`)
  - Strictly increasing `versionCode` (no downgrade/replay)
  - Matching signing certificate SHA-256 against the currently installed app
  - Path containment inside `cacheDir/updates`

## File Access & Path Safety
- Remote filenames are sanitized against path traversal, invalid characters, and Windows reserved names (`CON`, `PRN`, `AUX`, etc.).
- Desktop and Android **Open** / **Show in folder** commands run through Rust containment checks (`has_attachment_path` / `persisted_uris` / active & legacy download directories).
- Android custom folder picker uses Scoped Storage (`ACTION_OPEN_DOCUMENT_TREE` + `DocumentsContract`) with persistable permissions and safe fallback to app-private Downloads if access is revoked.

## Reporting Issues
Please open an issue at https://github.com/abhijitsvsk/Super_send/issues. Do **not** attach private keystores (`*.jks`), `keystore.properties`, or personal database files (`*.db`).
