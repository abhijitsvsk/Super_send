//! Minimal pure-Rust ZIP32 `STORE` (zero-compression) archive writer for fast local folder sends.
//!
//! Zero external dependencies and zero CPU-heavy deflate overhead: photos, videos, PDFs, and
//! archives already compress poorly, so `STORE` streams straight at full Wi-Fi/hotspot speed.

use crate::error::{InboxError, Result};
use crate::security::sanitize::sanitize_file_name;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Safety limit matching standard ZIP32 offsets (~2 GiB) and file-count hygiene.
pub const MAX_FOLDER_ZIP_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_FOLDER_ZIP_FILES: usize = 10_000;

struct CentralEntry {
    name_bytes: Vec<u8>,
    crc32: u32,
    size: u32,
    local_header_offset: u32,
}

fn crc32_update(mut crc: u32, buf: &[u8]) -> u32 {
    for &byte in buf {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf, u64)>, total: &mut u64) -> Result<()> {
    let entries = fs::read_dir(dir)?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            // Never traverse symlinks out of the chosen folder.
            continue;
        }
        if meta.is_dir() {
            collect_files(root, &path, out, total)?;
        } else if meta.is_file() {
            if out.len() >= MAX_FOLDER_ZIP_FILES {
                return Err(InboxError::InvalidPath(format!(
                    "folder exceeds {MAX_FOLDER_ZIP_FILES} files limit"
                )));
            }
            let size = meta.len();
            *total = total.saturating_add(size);
            if *total > MAX_FOLDER_ZIP_BYTES {
                return Err(InboxError::InvalidPath(
                    "folder exceeds 2 GiB ZIP32 archive limit".into(),
                ));
            }
            let rel = path
                .strip_prefix(root)
                .map_err(|_| InboxError::InvalidPath("invalid relative folder path".into()))?;
            let zip_name = rel
                .components()
                .filter_map(|c| c.as_os_str().to_str())
                .collect::<Vec<_>>()
                .join("/");
            if !zip_name.is_empty() {
                out.push((zip_name, path, size));
            }
        }
    }
    Ok(())
}

/// Bundles `folder` into a valid ZIP32 `STORE` file inside `temp_dir`, returning `(zip_path, folder_zip_name)`.
pub fn zip_folder_to_temp(folder: &Path, temp_dir: &Path) -> Result<(PathBuf, String)> {
    let abs = fs::canonicalize(folder)?;
    let meta = fs::metadata(&abs)?;
    if !meta.is_dir() {
        return Err(InboxError::InvalidPath(format!(
            "not a folder: {}",
            folder.display()
        )));
    }
    let raw_name = abs
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("folder");
    let safe_base = sanitize_file_name(raw_name)?;
    let zip_file_name = format!("{safe_base}.zip");

    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    collect_files(&abs, &abs, &mut files, &mut total_bytes)?;
    if files.is_empty() {
        return Err(InboxError::InvalidPath("folder is empty".into()));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    fs::create_dir_all(temp_dir)?;
    let zip_path = temp_dir.join(format!("folder-{}-{zip_file_name}", ulid::Ulid::new()));
    let write_res = write_store_zip(&zip_path, &safe_base, &files);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&zip_path);
        return Err(err);
    }
    Ok((zip_path, zip_file_name))
}

fn write_store_zip(
    out_path: &Path,
    root_folder: &str,
    files: &[(String, PathBuf, u64)],
) -> Result<()> {
    let mut out = io::BufWriter::new(File::create(out_path)?);
    let mut offset: u64 = 0;
    let mut entries = Vec::with_capacity(files.len());
    let mut buf = vec![0u8; 64 * 1024];

    for (rel_name, disk_path, expected_size) in files {
        if offset > u32::MAX as u64 {
            return Err(InboxError::InvalidPath("ZIP32 offset overflow".into()));
        }
        let local_offset = offset as u32;
        let entry_name = format!("{root_folder}/{rel_name}");
        let name_bytes = entry_name.as_bytes().to_vec();
        if name_bytes.len() > u16::MAX as usize {
            return Err(InboxError::InvalidPath("archive entry name too long".into()));
        }

        // First pass CRC-32 so headers are valid without data descriptors (maximum compatibility).
        let mut f = File::open(disk_path)?;
        let mut crc = 0xFFFF_FFFFu32;
        let mut actual_size: u64 = 0;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            actual_size = actual_size.saturating_add(n as u64);
            crc = crc32_update(crc, &buf[..n]);
        }
        crc = !crc;
        if actual_size > u32::MAX as u64 {
            return Err(InboxError::InvalidPath("single file exceeds 4 GiB ZIP32 limit".into()));
        }
        let size32 = actual_size as u32;
        let _ = expected_size;

        // Local file header (30 bytes + name_bytes)
        out.write_all(&0x0403_4b50u32.to_le_bytes())?; // signature
        out.write_all(&20u16.to_le_bytes())?; // version needed (2.0)
        out.write_all(&0x0800u16.to_le_bytes())?; // UTF-8 filename flag
        out.write_all(&0u16.to_le_bytes())?; // method = STORE
        out.write_all(&0u16.to_le_bytes())?; // mod time
        out.write_all(&0x5421u16.to_le_bytes())?; // mod date (2022-01-01)
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&size32.to_le_bytes())?; // compressed size
        out.write_all(&size32.to_le_bytes())?; // uncompressed size
        out.write_all(&(name_bytes.len() as u16).to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?; // extra len
        out.write_all(&name_bytes)?;
        offset = offset.saturating_add(30 + name_bytes.len() as u64);

        // Second pass copy bytes.
        let mut f2 = File::open(disk_path)?;
        loop {
            let n = f2.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
        }
        offset = offset.saturating_add(actual_size);

        entries.push(CentralEntry {
            name_bytes,
            crc32: crc,
            size: size32,
            local_header_offset: local_offset,
        });
    }

    if offset > u32::MAX as u64 {
        return Err(InboxError::InvalidPath("ZIP32 central directory offset overflow".into()));
    }
    let cd_offset = offset as u32;
    let mut cd_size: u32 = 0;

    for e in &entries {
        out.write_all(&0x0201_4b50u32.to_le_bytes())?; // central header sig
        out.write_all(&20u16.to_le_bytes())?; // version made by
        out.write_all(&20u16.to_le_bytes())?; // version needed
        out.write_all(&0x0800u16.to_le_bytes())?; // UTF-8 flag
        out.write_all(&0u16.to_le_bytes())?; // method = STORE
        out.write_all(&0u16.to_le_bytes())?; // mod time
        out.write_all(&0x5421u16.to_le_bytes())?; // mod date
        out.write_all(&e.crc32.to_le_bytes())?;
        out.write_all(&e.size.to_le_bytes())?;
        out.write_all(&e.size.to_le_bytes())?;
        out.write_all(&(e.name_bytes.len() as u16).to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?; // extra len
        out.write_all(&0u16.to_le_bytes())?; // comment len
        out.write_all(&0u16.to_le_bytes())?; // disk start
        out.write_all(&0u16.to_le_bytes())?; // internal attrs
        out.write_all(&0u32.to_le_bytes())?; // external attrs
        out.write_all(&e.local_header_offset.to_le_bytes())?;
        out.write_all(&e.name_bytes)?;
        cd_size = cd_size.saturating_add(46 + e.name_bytes.len() as u32);
    }

    // End of central directory (22 bytes)
    out.write_all(&0x0605_4b50u32.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?; // disk num
    out.write_all(&0u16.to_le_bytes())?; // disk start
    out.write_all(&(entries.len() as u16).to_le_bytes())?;
    out.write_all(&(entries.len() as u16).to_le_bytes())?;
    out.write_all(&cd_size.to_le_bytes())?;
    out.write_all(&cd_offset.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?; // comment len
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zips_nested_folder_with_valid_headers_and_rejects_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("my_album");
        let empty = tmp.path().join("empty_dir");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(&empty).unwrap();
        fs::write(src.join("hello.txt"), b"hello world").unwrap();
        fs::write(src.join("sub/data.bin"), vec![42u8; 4096]).unwrap();

        assert!(zip_folder_to_temp(&empty, &tmp.path().join("out")).is_err());

        let (zip_path, zip_name) = zip_folder_to_temp(&src, &tmp.path().join("out")).unwrap();
        assert_eq!(zip_name, "my_album.zip");
        let raw = fs::read(&zip_path).unwrap();
        assert!(raw.starts_with(&0x0403_4b50u32.to_le_bytes()));
        assert!(raw.len() > 4096 + 100);
        let eocd_pos = raw.len() - 22;
        assert_eq!(
            &raw[eocd_pos..eocd_pos + 4],
            &0x0605_4b50u32.to_le_bytes(),
            "EOCD signature missing"
        );
        let entry_count = u16::from_le_bytes([raw[eocd_pos + 10], raw[eocd_pos + 11]]);
        assert_eq!(entry_count, 2);
    }
}
