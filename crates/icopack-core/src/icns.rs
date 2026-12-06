//! macOS `.icns` writing.
//!
//! The container is written by hand so PNGs optimized by oxipng can be
//! embedded verbatim. The chunk set mirrors Apple's Retina-aware icon set.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::{validate_icns_sizes, write_bytes};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAGIC: &[u8; 4] = b"icns";
const HEADER_LEN: u32 = 8;

/// The ICNS OSType slots, in a stable order, with their pixel dimensions.
///
/// `icp5`/`icp6` are the 1x 32/64 slots and `ic11`/`ic12` are their `@2x`
/// aliases; the same optimized PNG is reused for both.
pub const ICNS_CHUNKS: &[([u8; 4], u32)] = &[
    (*b"icp4", 16),
    (*b"icsb", 18),
    (*b"sb24", 24),
    (*b"icp5", 32),
    (*b"ic11", 32),
    (*b"icsB", 36),
    (*b"SB24", 48),
    (*b"icp6", 64),
    (*b"ic12", 64),
    (*b"ic07", 128),
    (*b"ic08", 256),
    (*b"ic13", 256),
    (*b"ic09", 512),
    (*b"ic14", 512),
    (*b"ic10", 1024),
];

/// Write an ICNS file from a map of `pixel size -> optimized PNG bytes`.
///
/// Missing sizes are skipped, so a caller can produce a partial icon set. The
/// file is written atomically enough for normal use: the full buffer is built
/// before the destination is touched.
pub fn write(path: &Path, pngs: &BTreeMap<u32, Vec<u8>>) -> Result<u64> {
    ensure!(!pngs.is_empty(), "refusing to write an empty ICNS");
    validate_icns_sizes(&pngs.keys().copied().collect::<Vec<_>>())?;

    let mut body = Vec::new();
    for &(ostype, size) in ICNS_CHUNKS {
        let Some(png) = pngs.get(&size) else {
            continue;
        };
        ensure!(
            png.starts_with(PNG_SIGNATURE),
            "ICNS chunk {ostype:?} for {size}px is not a PNG"
        );
        let chunk_len =
            u32::try_from(HEADER_LEN as usize + png.len()).context("ICNS chunk exceeds 4 GiB")?;
        body.extend_from_slice(&ostype);
        body.extend_from_slice(&chunk_len.to_be_bytes());
        body.extend_from_slice(png);
    }
    ensure!(!body.is_empty(), "no supported ICNS sizes were rendered");

    let total =
        u32::try_from(HEADER_LEN as usize + body.len()).context("ICNS file exceeds 4 GiB")?;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&total.to_be_bytes());
    out.extend_from_slice(&body);
    return write_bytes(path, &out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ICNS_DEFAULT_SIZES, ICNS_SUPPORTED_SIZES};

    fn fake_png(size: u32) -> Vec<u8> {
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&size.to_le_bytes());
        return png;
    }

    #[test]
    fn writes_all_standard_chunks_and_a_valid_total_length() {
        let directory = crate::test_support::TempDir::new();
        let path = directory.path().join("icon.icns");
        let mut pngs = BTreeMap::new();
        for &size in ICNS_DEFAULT_SIZES {
            pngs.insert(size, fake_png(size));
        }
        write(&path, &pngs).unwrap();

        let data = fs_read(&path);
        assert_eq!(&data[..4], MAGIC);
        assert_eq!(
            u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize,
            data.len()
        );

        let mut position = 8;
        let mut types = Vec::new();
        while position < data.len() {
            let ostype = &data[position..position + 4];
            let chunk_len =
                u32::from_be_bytes(data[position + 4..position + 8].try_into().unwrap()) as usize;
            assert!(chunk_len >= 8);
            types.push(String::from_utf8_lossy(ostype).into_owned());
            position += chunk_len;
        }
        assert_eq!(
            types,
            vec![
                "icp4", "icp5", "ic11", "icp6", "ic12", "ic07", "ic08", "ic13", "ic09", "ic14",
                "ic10",
            ]
        );
    }

    #[test]
    fn writes_extended_menu_bar_and_notification_slots() {
        let directory = crate::test_support::TempDir::new();
        let path = directory.path().join("extended.icns");
        let mut pngs = BTreeMap::new();
        for &size in ICNS_SUPPORTED_SIZES {
            pngs.insert(size, fake_png(size));
        }
        write(&path, &pngs).unwrap();

        let data = fs_read(&path);
        let mut position = 8;
        let mut types = Vec::new();
        while position < data.len() {
            let ostype = &data[position..position + 4];
            let chunk_len =
                u32::from_be_bytes(data[position + 4..position + 8].try_into().unwrap()) as usize;
            types.push(String::from_utf8_lossy(ostype).into_owned());
            position += chunk_len;
        }
        assert!(types.contains(&"icsb".to_string()));
        assert!(types.contains(&"sb24".to_string()));
        assert!(types.contains(&"icsB".to_string()));
        assert!(types.contains(&"SB24".to_string()));
    }

    #[test]
    fn rejects_sizes_without_an_icns_slot() {
        let directory = crate::test_support::TempDir::new();
        let path = directory.path().join("unused.icns");
        let mut pngs = BTreeMap::new();
        pngs.insert(20, fake_png(20));
        assert!(write(&path, &pngs).is_err());
        assert!(!path.exists());
    }

    fn fs_read(path: &Path) -> Vec<u8> {
        return std::fs::read(path).unwrap();
    }
}
