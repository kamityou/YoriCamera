use std::fs;
use std::io::{self, Cursor};
use std::path::{Component, Path, PathBuf};

pub const FOOTER_MAGIC: &[u8; 8] = b"YORIPKG1";
pub const FOOTER_LEN: usize = 24; // offset: u64 LE + len: u64 LE + magic: [u8; 8]

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadSpan {
    pub offset: usize,
    pub len: usize,
}

/// Parses the 24-byte `YORIPKG1` SFX footer appended at the end of `YoriCamera-Setup.exe`.
pub fn parse_footer(file_bytes: &[u8]) -> Option<PayloadSpan> {
    if file_bytes.len() < FOOTER_LEN {
        return None;
    }
    let footer_start = file_bytes.len() - FOOTER_LEN;
    let footer = &file_bytes[footer_start..];
    if &footer[16..24] != FOOTER_MAGIC {
        return None;
    }
    let offset = u64::from_le_bytes(footer[0..8].try_into().ok()?) as usize;
    let len = u64::from_le_bytes(footer[8..16].try_into().ok()?) as usize;
    if offset.checked_add(len)? != footer_start {
        return None;
    }
    Some(PayloadSpan { offset, len })
}

pub fn sanitize_relative_path(rel: &str) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

/// Extracts all entries from a ZIP buffer into `dest_dir`, optionally stripping a leading directory prefix.
pub fn extract_zip_to_dir(
    zip_bytes: &[u8],
    dest_dir: &Path,
    strip_prefix: Option<&str>,
) -> Result<Vec<PathBuf>, String> {
    extract_zip_to_dir_with_writer(zip_bytes, dest_dir, strip_prefix, |out_path, data| {
        fs::write(out_path, data)
            .map_err(|e| format!("ファイル書き込み失敗 ({}): {e}", out_path.display()))
    })
}

/// Extracts all entries from a ZIP buffer into `dest_dir` using a custom file writer callback
/// (allowing Windows installers to safely replace locked DLLs via FrameServer stop + rename-aside).
pub fn extract_zip_to_dir_with_writer<F>(
    zip_bytes: &[u8],
    dest_dir: &Path,
    strip_prefix: Option<&str>,
    mut write_file: F,
) -> Result<Vec<PathBuf>, String>
where
    F: FnMut(&Path, &[u8]) -> Result<(), String>,
{
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("ZIP アーカイブの解析に失敗しました: {e}"))?;
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("展開先フォルダを作成できませんでした: {e}"))?;

    let mut extracted = Vec::new();
    let mut buf = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP エントリの読み込みに失敗しました: {e}"))?;
        let raw_name = entry.name().replace('\\', "/");
        let rel_str = match strip_prefix {
            Some(prefix) => raw_name.strip_prefix(prefix).unwrap_or(&raw_name),
            None => &raw_name,
        };
        if rel_str.is_empty() {
            continue;
        }
        let rel_path = sanitize_relative_path(rel_str)
            .ok_or_else(|| format!("不正な ZIP パスを検出しました: {raw_name}"))?;
        let out_path = dest_dir.join(rel_path);

        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("フォルダ作成に失敗しました: {e}"))?;
        } else {
            if let Some(p) = out_path.parent() {
                fs::create_dir_all(p)
                    .map_err(|e| format!("親フォルダ作成に失敗しました: {e}"))?;
            }
            buf.clear();
            io::copy(&mut entry, &mut buf)
                .map_err(|e| format!("ファイル展開失敗 ({}): {e}", out_path.display()))?;
            write_file(&out_path, &buf)?;
            extracted.push(out_path);
        }
    }
    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn round_trip_sfx_footer_and_zip_extract() {
        let stub = b"MZ_FAKE_PE_STUB_HEADER_BYTES";
        let mut zip_buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut zip_buf);
            zw.start_file("yoricamera-gui.exe", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"GUI_BIN").unwrap();
            zw.start_file("YoriCameraVcam.dll", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"DLL_BIN").unwrap();
            zw.finish().unwrap();
        }
        let zip_bytes = zip_buf.into_inner();

        let mut sfx = Vec::new();
        sfx.extend_from_slice(stub);
        let offset = sfx.len() as u64;
        sfx.extend_from_slice(&zip_bytes);
        let len = zip_bytes.len() as u64;
        sfx.extend_from_slice(&offset.to_le_bytes());
        sfx.extend_from_slice(&len.to_le_bytes());
        sfx.extend_from_slice(FOOTER_MAGIC);

        let span = parse_footer(&sfx).expect("valid footer");
        assert_eq!(span.offset, stub.len());
        assert_eq!(span.len, zip_bytes.len());
        assert_eq!(&sfx[..span.offset], stub);

        let tmp = std::env::temp_dir().join(format!("yoricamera-sfx-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let files = extract_zip_to_dir(&sfx[span.offset..span.offset + span.len], &tmp, None)
            .expect("extract ok");
        assert_eq!(files.len(), 2);
        assert_eq!(fs::read(tmp.join("yoricamera-gui.exe")).unwrap(), b"GUI_BIN");
        assert_eq!(fs::read(tmp.join("YoriCameraVcam.dll")).unwrap(), b"DLL_BIN");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_invalid_footer() {
        assert!(parse_footer(b"short").is_none());
        assert!(parse_footer(&[0u8; 64]).is_none());
    }
}
