use crate::error::{InboxError, Result};
use iroh::SecretKey;
use std::fs;
use std::path::Path;

#[cfg(not(target_os = "android"))]
const KEYRING_SERVICE: &str = "dev.localinbox.device";
#[cfg(not(target_os = "android"))]
const KEYRING_ACCOUNT: &str = "ed25519-identity";

/// Loads or creates the device's permanent Ed25519 identity key.
///
/// Trust for one-time pairing is bound to the public key (`EndpointId` / `NodeId`),
/// NOT to any IP address — so switching Wi-Fi, turning hotspot on/off, or rebooting
/// never requires re-pairing.
///
/// - On Windows/Linux/macOS: stores in the OS keyring (`keyring` crate) with a
///   restricted-permission file fallback if no secret-service daemon is running.
/// - On Android: callers should pass a key backed by Android Keystore via the
///   platform Kotlin bridge, or use the app-private internal storage fallback.
pub fn load_or_create_secret_key(fallback_path: &Path) -> Result<(SecretKey, bool)> {
    #[cfg(not(target_os = "android"))]
    {
        return load_or_create_secret_key_for(KEYRING_SERVICE, KEYRING_ACCOUNT, fallback_path);
    }

    #[cfg(target_os = "android")]
    {
        if let Some(key) = load_fallback_key(fallback_path)? {
            return Ok((key, false));
        }
        let key = SecretKey::generate();
        write_fallback_key(fallback_path, &key)?;
        Ok((key, false))
    }
}

#[cfg(not(target_os = "android"))]
fn load_or_create_secret_key_for(
    service: &str,
    account: &str,
    fallback_path: &Path,
) -> Result<(SecretKey, bool)> {
    if let Ok(entry) = keyring::Entry::new(service, account) {
        if let Ok(hex_key) = entry.get_password() {
            if let Ok(bytes) = decode_key_hex(&hex_key) {
                // Clean up any leftover plaintext fallback key that matches the keyring key.
                if fallback_path.exists() {
                    if let Ok(Some(legacy)) = load_fallback_key(fallback_path) {
                        if legacy.to_bytes() == bytes {
                            if let Err(err) = fs::remove_file(fallback_path) {
                                tracing::warn!(%err, "failed to delete migrated plaintext key file");
                            }
                        }
                    }
                }
                return Ok((SecretKey::from_bytes(&bytes), true));
            }
        }
        // Try migrating an existing fallback file if present, otherwise generate new.
        let had_fallback = fallback_path.exists();
        let key = load_fallback_key(fallback_path)?.unwrap_or_else(SecretKey::generate);
        let hex_key = hex::encode(key.to_bytes());
        if entry.set_password(&hex_key).is_ok() {
            // Read back immediately to verify the credential store actually persisted it
            // (prevents silent key loss if a platform backend is unavailable/ephemeral).
            if let Ok(roundtrip) = entry.get_password() {
                if roundtrip.trim().eq_ignore_ascii_case(&hex_key) {
                    if had_fallback {
                        match fs::remove_file(fallback_path) {
                            Ok(()) => tracing::info!("removed legacy plaintext device.key after verified keyring migration"),
                            Err(err) => tracing::warn!(%err, "failed to delete legacy plaintext device.key after keyring migration"),
                        }
                    }
                    return Ok((key, true));
                }
            }
            tracing::warn!("OS keyring write did not persist on read-back; using fallback key file");
        }
        write_fallback_key(fallback_path, &key)?;
        return Ok((key, false));
    }

    if let Some(key) = load_fallback_key(fallback_path)? {
        return Ok((key, false));
    }
    let key = SecretKey::generate();
    write_fallback_key(fallback_path, &key)?;
    Ok((key, false))
}

/// Loads or creates a key directly from a specific file (used by headless CLI / tests
/// so multiple virtual devices can run on the same PC without colliding in OS keyring).
pub fn load_or_create_file_key(path: &Path) -> Result<SecretKey> {
    if let Some(key) = load_fallback_key(path)? {
        return Ok(key);
    }
    let key = SecretKey::generate();
    write_fallback_key(path, &key)?;
    Ok(key)
}

/// Decodes a 32-byte Ed25519 secret key from hex (used by the Android Keystore bridge).
pub fn secret_key_from_hex(s: &str) -> Result<SecretKey> {
    let bytes = decode_key_hex(s)?;
    Ok(SecretKey::from_bytes(&bytes))
}

/// Reads an existing plaintext fallback key file as validated hex for one-time migration
/// into Android Keystore (returns `None` if absent or malformed).
pub fn read_legacy_key_hex(path: &Path) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let trimmed = content.trim();
    if decode_key_hex(trimmed).is_ok() {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn decode_key_hex(s: &str) -> Result<[u8; 32]> {
    let raw = hex::decode(s.trim()).map_err(|e| InboxError::KeyStore(e.to_string()))?;
    let arr: [u8; 32] = raw
        .try_into()
        .map_err(|_| InboxError::KeyStore("invalid Ed25519 key length".into()))?;
    Ok(arr)
}

fn load_fallback_key(path: &Path) -> Result<Option<SecretKey>> {
    if !path.exists() {
        return Ok(None);
    }
    let content = fs::read_to_string(path)?;
    let bytes = decode_key_hex(&content)?;
    Ok(Some(SecretKey::from_bytes(&bytes)))
}

fn write_fallback_key(path: &Path, key: &SecretKey) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let encoded = hex::encode(key.to_bytes());
    fs::write(path, encoded)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o600);
        fs::set_permissions(path, perms)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_key_persists_identically() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("node.key");
        let k1 = load_or_create_file_key(&p).unwrap();
        let k2 = load_or_create_file_key(&p).unwrap();
        assert_eq!(k1.to_bytes(), k2.to_bytes());
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn os_keyring_identity_persists_across_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("fallback.key");
        let svc = format!("dev.localinbox.test.{}", ulid::Ulid::new());
        let acc = "identity-test";

        let (k1, used_keyring_1) = load_or_create_secret_key_for(&svc, acc, &p).unwrap();
        let (k2, used_keyring_2) = load_or_create_secret_key_for(&svc, acc, &p).unwrap();
        assert_eq!(k1.to_bytes(), k2.to_bytes(), "identity key changed across reload");
        assert_eq!(used_keyring_1, used_keyring_2);
        #[cfg(target_os = "windows")]
        assert!(used_keyring_1, "Windows must persist identity key in Windows Credential Manager");

        if let Ok(entry) = keyring::Entry::new(&svc, acc) {
            let _ = entry.delete_credential();
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn os_keyring_migration_deletes_legacy_plaintext_key() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("device.key");
        let original = load_or_create_file_key(&p).unwrap();
        assert!(p.exists());
        let svc = format!("dev.localinbox.test.mig.{}", ulid::Ulid::new());
        let acc = "identity-mig";

        let (k1, used_keyring) = load_or_create_secret_key_for(&svc, acc, &p).unwrap();
        assert_eq!(k1.to_bytes(), original.to_bytes());
        if used_keyring {
            assert!(!p.exists(), "legacy plaintext device.key must be deleted after verified keyring migration");
            let (k2, _) = load_or_create_secret_key_for(&svc, acc, &p).unwrap();
            assert_eq!(k2.to_bytes(), original.to_bytes());
        }

        if let Ok(entry) = keyring::Entry::new(&svc, acc) {
            let _ = entry.delete_credential();
        }
    }
}
