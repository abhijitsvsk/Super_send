use crate::error::{InboxError, Result};
use std::path::{Path, PathBuf};

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Sanitizes an untrusted remote filename into a safe single path segment
/// compatible with Windows, Linux, and Android filesystems.
pub fn sanitize_file_name(raw: &str) -> Result<String> {
    // Strip any directory components sent by a malicious or buggy peer.
    let stripped = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches(['.', ' ']);

    if stripped.is_empty() || stripped == "." || stripped == ".." {
        return Err(InboxError::InvalidPath(format!("empty or unsafe filename: {raw:?}")));
    }

    let cleaned: String = stripped
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                || (c as u32) < 0x20
            {
                '_'
            } else {
                c
            }
        })
        .collect();

    let stem = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    let final_name = if WINDOWS_RESERVED.contains(&stem.as_str()) {
        format!("_{cleaned}")
    } else {
        cleaned
    };

    // Cap overly long names while keeping extension intact.
    if final_name.len() > 200 {
        if let Some((base, ext)) = final_name.rsplit_once('.') {
            if ext.len() <= 16 {
                let keep = 200 - ext.len() - 1;
                let truncated: String = base.chars().take(keep).collect();
                return Ok(format!("{truncated}.{ext}"));
            }
        }
        return Ok(final_name.chars().take(200).collect());
    }

    Ok(final_name)
}

/// Resolves a collision-free output path inside `base_dir` (e.g. `video (1).mp4`).
pub fn unique_destination_path(base_dir: &Path, raw_file_name: &str) -> Result<PathBuf> {
    let safe = sanitize_file_name(raw_file_name)?;
    let candidate = base_dir.join(&safe);
    if !candidate.exists() {
        return Ok(candidate);
    }

    let (stem, ext) = match safe.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (safe.clone(), String::new()),
    };

    for idx in 1..10_000u32 {
        let next = base_dir.join(format!("{stem} ({idx}){ext}"));
        if !next.exists() {
            return Ok(next);
        }
    }

    Err(InboxError::InvalidPath(format!(
        "too many colliding filenames for {safe}"
    )))
}

/// Strips Windows verbatim prefixes (`\\?\C:\...` -> `C:\...`, `\\?\UNC\...` -> `\\...`)
/// so persisted paths, UI labels, and Tauri asset scopes stay clean.
pub fn strip_windows_verbatim(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Returns `true` when `path` is directly inside Android's `shared_incoming/` staging directory.
pub fn is_shared_incoming_path(path: &Path) -> bool {
    path.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|n| n == "shared_incoming")
        .unwrap_or(false)
}

/// Returns `true` when `path` is directly inside the temporary `pasted_tmp/` staging directory.
pub fn is_pasted_tmp_path(path: &Path) -> bool {
    path.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|n| n == "pasted_tmp")
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_traversal_and_bad_chars() {
        assert_eq!(sanitize_file_name("../../evil/report:2026?.pdf").unwrap(), "report_2026_.pdf");
        assert_eq!(sanitize_file_name(r"C:\Windows\System32\cmd.exe").unwrap(), "cmd.exe");
        assert_eq!(sanitize_file_name("CON.txt").unwrap(), "_CON.txt");
        assert!(sanitize_file_name("..").is_err());
        assert!(sanitize_file_name("   ").is_err());
    }

    #[test]
    fn avoids_overwrite_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let p1 = unique_destination_path(dir.path(), "notes.pdf").unwrap();
        std::fs::write(&p1, b"a").unwrap();
        let p2 = unique_destination_path(dir.path(), "notes.pdf").unwrap();
        assert_eq!(p2.file_name().unwrap(), "notes (1).pdf");
    }
}
