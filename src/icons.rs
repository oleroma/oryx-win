//! App icons as pixels, and the cache file that keeps them between runs, so no icon has to be
//! extracted (slow) before the launcher can show it.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::Path;

/// An icon's pixels: BGRA with straight (not premultiplied) alpha, as GPUI draws them.
#[derive(Clone, Debug, PartialEq)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

const MAGIC: &[u8; 8] = b"ORYXICO1";

/// Reads every cached icon by app id. A missing or damaged file is an empty cache.
pub fn read(path: &Path) -> HashMap<String, IconPixels> {
    std::fs::read(path).ok().and_then(|bytes| parse(&bytes).ok()).unwrap_or_default()
}

fn parse(mut bytes: &[u8]) -> io::Result<HashMap<String, IconPixels>> {
    let mut magic = [0u8; 8];
    bytes.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let count = read_u32(&mut bytes)?;
    let mut icons = HashMap::with_capacity(count as usize);
    for _ in 0..count {
        let id_len = read_u32(&mut bytes)? as usize;
        let id = String::from_utf8(take(&mut bytes, id_len)?.to_vec()).map_err(|_| io::ErrorKind::InvalidData)?;
        let width = read_u32(&mut bytes)?;
        let height = read_u32(&mut bytes)?;
        if width > 1024 || height > 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let bgra = take(&mut bytes, (width * height * 4) as usize)?.to_vec();
        icons.insert(id, IconPixels { width, height, bgra });
    }
    Ok(icons)
}

/// Writes the icons atomically, so a crash mid-write leaves the old cache.
pub fn write<'a>(path: &Path, icons: impl IntoIterator<Item = (&'a String, &'a IconPixels)>) -> io::Result<()> {
    let icons: Vec<_> = icons.into_iter().collect();
    let mut out = Vec::new();
    out.write_all(MAGIC)?;
    out.write_all(&(icons.len() as u32).to_le_bytes())?;
    for (id, icon) in icons {
        out.write_all(&(id.len() as u32).to_le_bytes())?;
        out.write_all(id.as_bytes())?;
        out.write_all(&icon.width.to_le_bytes())?;
        out.write_all(&icon.height.to_le_bytes())?;
        out.write_all(&icon.bgra)?;
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, out)?;
    std::fs::rename(temp, path)
}

fn read_u32(bytes: &mut &[u8]) -> io::Result<u32> {
    Ok(u32::from_le_bytes(take(bytes, 4)?.try_into().unwrap()))
}

fn take<'a>(bytes: &mut &'a [u8], len: usize) -> io::Result<&'a [u8]> {
    if bytes.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let (head, rest) = bytes.split_at(len);
    *bytes = rest;
    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_survives_damage() {
        let dir = std::env::temp_dir().join(format!("oryx-test-icons-{}", std::process::id()));
        let path = dir.join("icons.bin");
        let icon = IconPixels { width: 2, height: 1, bgra: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        let id = "shell:AppsFolder\\x".to_string();
        write(&path, [(&id, &icon)]).unwrap();
        assert_eq!(read(&path).get(&id), Some(&icon));

        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() - 3]).unwrap();
        assert!(read(&path).is_empty());
        assert!(read(&dir.join("missing.bin")).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
