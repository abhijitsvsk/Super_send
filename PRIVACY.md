# Privacy Policy — Super Send

Super Send is designed to be **100% local-only**.

- **Zero cloud servers:** Super Send does not operate any backend, relay, telemetry, analytics, crash-reporting, or account server.
- **Zero internet required:** `RelayMode::Disabled` is enforced in the networking engine. All messages, links, files, and local Android app updates travel directly between devices you explicitly pair on your local Wi-Fi or phone hotspot.
- **Local storage only:**
  - Conversations, metadata, and settings are stored locally in SQLite (WAL + FTS5) on your device.
  - Files are saved directly to your chosen save folder (or default app Downloads folder).
  - Android Share-Sheet staging copies are deleted after import into the local blob store, and leftover temp files older than 24 hours are cleaned automatically on startup.
- **No tracking or ads:** There are no third-party ad SDKs, trackers, or cookies.
- **Camera & QR scanning:** Camera access is only requested when you tap **Scan QR Code** or **Use Offline Camera Scanner**. The native scanner uses Android ML Kit (optional); the built-in `jsqr` fallback runs 100% offline inside the app WebView.
- **Backups:** Chat history export (`.json`) stays strictly on the local file path you select.
