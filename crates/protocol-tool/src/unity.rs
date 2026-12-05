//! The text files (`TextAsset`s) in a Unity asset bundle, like the client's
//! `xml_assets_all.bundle`.
//!
//! A bundle (`UnityFS`) is a header, a table of blocks and files (`blocks info`), then the
//! blocks, each compressed on its own (LZ4 here); the blocks together hold the files. A
//! `TextAsset` is stored as its name and then its text, each a 4-byte little-endian length and
//! the bytes, the name padded to 4 bytes. Rather than read Unity's serialized-file format, the
//! texts are found by that shape: a name, then text that starts as XML does.

use anyhow::{Context, Result, bail, ensure};

/// The data of every file in the bundle, one after another.
pub fn unpack(bundle: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader {
        data: bundle,
        at: 0,
    };
    ensure!(r.cstr()? == "UnityFS", "not a UnityFS bundle");
    let version = r.u32()?;
    ensure!((6..=8).contains(&version), "UnityFS version {version}");
    r.cstr()?; // `5.x.x`
    r.cstr()?; // the Unity version
    r.take(8)?; // the bundle's size
    let packed = r.u32()? as usize;
    let size = r.u32()? as usize;
    let flags = r.u32()?;
    if version >= 7 {
        r.at = r.at.next_multiple_of(16);
    }
    let info = if flags & 0x80 != 0 {
        // The blocks info at the end.
        let start = bundle
            .len()
            .checked_sub(packed)
            .context("bundle too short")?;
        let info = &bundle[start..];
        r.data = &bundle[..start];
        info
    } else {
        r.take(packed)?
    };
    let info = decompress(info, size, flags)?;
    if flags & 0x200 != 0 {
        r.at = r.at.next_multiple_of(16);
    }
    let mut i = Reader {
        data: &info,
        at: 16, // a hash
    };
    let blocks = i.u32()?;
    let mut out = Vec::new();
    for _ in 0..blocks {
        let size = i.u32()? as usize;
        let packed = i.u32()? as usize;
        let flags = u32::from(i.u16()?);
        out.extend(decompress(r.take(packed)?, size, flags)?);
    }
    Ok(out)
}

fn decompress(data: &[u8], size: usize, flags: u32) -> Result<Vec<u8>> {
    match flags & 0x3f {
        0 => Ok(data.to_vec()),
        2 | 3 => lz4_flex::block::decompress(data, size).context("an LZ4 block"),
        other => bail!("compression {other} (only LZ4 and none)"),
    }
}

/// The text of the `TextAsset` named `name` in a bundle's files, if it's XML; an error if more
/// than one is.
pub fn text_asset<'a>(files: &'a [u8], name: &str) -> Result<Option<&'a str>> {
    let mut key = u32::try_from(name.len())?.to_le_bytes().to_vec();
    key.extend(name.as_bytes());
    let mut found = None;
    let mut from = 0;
    while let Some(at) = find(&files[from..], &key) {
        let start = from + at + key.len();
        from = from + at + 1;
        let text = Reader {
            data: files,
            at: start.next_multiple_of(4),
        }
        .string();
        let Ok(text) = text else { continue };
        let xml = text.trim_start_matches('\u{feff}').trim_start();
        if !xml.starts_with('<') {
            continue;
        }
        ensure!(found.is_none(), "more than one text named {name}");
        found = Some(text);
    }
    Ok(found)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).context("too long")?;
        let bytes = self.data.get(self.at..end).context("past the end")?;
        self.at = end;
        Ok(bytes)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into()?))
    }

    fn cstr(&mut self) -> Result<&'a str> {
        let len = (self.data[self.at..].iter())
            .position(|&b| b == 0)
            .context("an unended string")?;
        let s = std::str::from_utf8(self.take(len)?)?;
        self.at += 1;
        Ok(s)
    }

    /// A serialized string: its length (4 bytes, little-endian) and UTF-8.
    fn string(&mut self) -> Result<&'a str> {
        let len = u32::from_le_bytes(self.take(4)?.try_into()?) as usize;
        Ok(std::str::from_utf8(self.take(len)?)?)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A serialized `TextAsset`: its name and text, each with its length, padded to 4 bytes.
    fn text_asset_bytes(name: &str, text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for s in [name, text] {
            out.extend(u32::try_from(s.len()).unwrap().to_le_bytes());
            out.extend(s.as_bytes());
            out.resize(out.len().next_multiple_of(4), 0);
        }
        out
    }

    /// A UnityFS bundle of `files`, as Unity 2022 writes them: LZ4 blocks of at most 64 bytes.
    pub fn bundle(files: &[u8]) -> Vec<u8> {
        let blocks: Vec<&[u8]> = files.chunks(64).collect();
        let mut info = vec![0; 16];
        info.extend(u32::try_from(blocks.len()).unwrap().to_be_bytes());
        let mut data = Vec::new();
        for block in &blocks {
            let packed = lz4_flex::block::compress(block);
            info.extend(u32::try_from(block.len()).unwrap().to_be_bytes());
            info.extend(u32::try_from(packed.len()).unwrap().to_be_bytes());
            info.extend(3u16.to_be_bytes());
            data.extend(packed);
        }
        info.extend(1u32.to_be_bytes()); // one file
        info.extend(0u64.to_be_bytes());
        info.extend(u64::try_from(files.len()).unwrap().to_be_bytes());
        info.extend(4u32.to_be_bytes());
        info.extend(b"CAB-test\0");
        let packed_info = lz4_flex::block::compress(&info);
        let mut out = b"UnityFS\0".to_vec();
        out.extend(8u32.to_be_bytes());
        out.extend(b"5.x.x\x002022.3.58f1\0");
        out.extend(0u64.to_be_bytes());
        out.extend(u32::try_from(packed_info.len()).unwrap().to_be_bytes());
        out.extend(u32::try_from(info.len()).unwrap().to_be_bytes());
        out.extend((0x200u32 | 0x40 | 3).to_be_bytes());
        out.resize(out.len().next_multiple_of(16), 0);
        out.extend(packed_info);
        out.resize(out.len().next_multiple_of(16), 0);
        out.extend(data);
        out
    }

    pub fn sample(texts: &[(&str, &str)]) -> Vec<u8> {
        // Objects start aligned to 8 bytes, so the padding is the file's too.
        let mut files = b"a serialized file's head".to_vec();
        for (name, text) in texts {
            files.extend(text_asset_bytes(name, text));
        }
        bundle(&files)
    }

    #[test]
    fn finds_a_text_in_a_bundle() {
        let game = "<?xml version=\"1.0\"?>\n<game><npcs/></game>";
        let bundle = sample(&[
            ("config", "<config/>"),
            ("game", game),
            ("gamex", "<other/>"),
        ]);
        let files = unpack(&bundle).unwrap();
        assert_eq!(text_asset(&files, "game").unwrap(), Some(game));
        assert_eq!(text_asset(&files, "config").unwrap(), Some("<config/>"));
        assert_eq!(text_asset(&files, "nothing").unwrap(), None);
        assert!(unpack(b"UnityWeb\0").is_err());
    }
}
