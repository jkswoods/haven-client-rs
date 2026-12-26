//! Only explicit, self-contained containers may be passed to a decoder.
//! In particular, a playlist renamed to .mp4 is never a media source.
use super::UNSUPPORTED;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Mp4,
    Matroska,
    Ogg,
}

fn number(src: &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(src.get(..4)?.try_into().ok()?) as usize)
}
struct Boxes<'a> {
    bytes: &'a [u8],
    budget: usize,
}
impl<'a> Boxes<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            budget: 4096,
        }
    }
    fn take(&mut self) -> Option<(&'a [u8], &'a [u8])> {
        self.budget = self.budget.checked_sub(1)?;
        let b = self.bytes;
        let tag = b.get(4..8)?;
        let (size, head) = match number(b)? {
            0 => (b.len(), 8),
            1 => (
                usize::try_from(u64::from_be_bytes(b.get(8..16)?.try_into().ok()?)).ok()?,
                16,
            ),
            n => (n, 8),
        };
        let data = b.get(head..size)?;
        self.bytes = &b[size..];
        Some((tag, data))
    }
    fn one(mut self, key: &[u8]) -> Option<&'a [u8]> {
        let mut found = None;
        while !self.bytes.is_empty() {
            let (tag, payload) = self.take()?;
            if tag == key && found.replace(payload).is_some() {
                return None;
            }
        }
        found
    }
}
fn self_contained(data: &[u8]) -> Option<()> {
    let movie = Boxes::new(data).one(b"moov")?;
    let mut items = Boxes::new(movie);
    let mut tracks = 0;
    while !items.bytes.is_empty() {
        let (tag, track) = items.take()?;
        if tag == b"rmra" {
            return None;
        }
        if tag != b"trak" {
            continue;
        }
        tracks += 1;
        if tracks > 16 {
            return None;
        }
        let media = Boxes::new(track).one(b"mdia")?;
        let info = Boxes::new(media).one(b"minf")?;
        let data = Boxes::new(info).one(b"dinf")?;
        let refs = Boxes::new(data).one(b"dref")?;
        let n = number(refs.get(4..)?)?;
        if !(1..=16).contains(&n) {
            return None;
        }
        let mut refs = Boxes::new(refs.get(8..)?);
        for _ in 0..n {
            let (kind, flags) = refs.take()?;
            if !matches!(kind, b"url " | b"alis") || number(flags)? & 1 == 0 {
                return None;
            }
        }
        if !refs.bytes.is_empty() {
            return None;
        }
    }
    (tracks > 0).then_some(())
}

pub(super) fn identify(bytes: &[u8]) -> Result<Format, &'static str> {
    if bytes.len() < 16 || bytes.len() > 32 * 1024 * 1024 {
        return Err(UNSUPPORTED);
    }
    match &bytes[..4] {
        b"OggS" => Ok(Format::Ogg),
        [0x1a, 0x45, 0xdf, 0xa3] => Ok(Format::Matroska),
        _ if bytes[4..8] == *b"ftyp" && self_contained(bytes).is_some() => Ok(Format::Mp4),
        _ => Err(UNSUPPORTED),
    }
}
#[test]
fn a_filename_cannot_authorise_a_playlist_remote_data_or_oversized_boxes() {
    assert!(identify(b"#EXTM3U\nhttps://example.invalid/video.ts").is_err());
    assert!(identify(b"\0\0\0\x10ftypisom1234\xff\xff\xff\xffmoov").is_err());
    fn atom(key: &[u8], data: &[u8]) -> Vec<u8> {
        [
            ((data.len() + 8) as u32).to_be_bytes().as_slice(),
            key,
            data,
        ]
        .concat()
    }
    fn mp4(flag: u8) -> Vec<u8> {
        let url = atom(b"url ", &[0, 0, 0, flag]);
        let dref = atom(b"dref", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &url].concat());
        let moov = [b"dinf", b"minf", b"mdia", b"trak", b"moov"]
            .into_iter()
            .fold(dref, |payload, k| atom(k, &payload));
        [atom(b"ftyp", b"isom0000"), moov].concat()
    }
    assert_eq!(identify(&mp4(1)), Ok(Format::Mp4));
    assert!(identify(&mp4(0)).is_err());
    let valid = mp4(1);
    for i in 0..valid.len() {
        assert!(identify(&valid[..i]).is_err());
    }
}
