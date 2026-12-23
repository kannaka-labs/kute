use crate::{KuteError, Result, Version, VocabularyId};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

/// What kind of information a payload carries. Declared by the adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modality {
    Text,
    Binary,
    Structured,
    Events,
    Other,
}

/// The two canonical shapes a tokenizer accepts (ADR-0004).
///
/// `Bytes` covers text, binary and serialized structured data. `Symbols` is an
/// ordered sequence of opaque names (events, opcodes, gates) for information
/// whose units are not bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    Bytes(Vec<u8>),
    Symbols(Vec<String>),
}

impl Payload {
    pub fn kind(&self) -> PayloadKind {
        match self {
            Payload::Bytes(_) => PayloadKind::Bytes,
            Payload::Symbols(_) => PayloadKind::Symbols,
        }
    }

    /// Number of units: bytes or symbols.
    pub fn len(&self) -> usize {
        match self {
            Payload::Bytes(b) => b.len(),
            Payload::Symbols(s) => s.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadKind {
    Bytes,
    Symbols,
}

/// Adapter output and tokenizer input: one record of canonical information.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalInput {
    pub modality: Modality,
    pub payload: Payload,
}

impl CanonicalInput {
    pub fn bytes(modality: Modality, bytes: impl Into<Vec<u8>>) -> Self {
        Self { modality, payload: Payload::Bytes(bytes.into()) }
    }

    pub fn text(text: &str) -> Self {
        Self::bytes(Modality::Text, text.as_bytes())
    }

    pub fn symbols<I, S>(symbols: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            modality: Modality::Events,
            payload: Payload::Symbols(symbols.into_iter().map(Into::into).collect()),
        }
    }
}

/// Token ids scoped to the exact vocabulary that produced them.
///
/// Ids from different vocabularies are never interchangeable, so a sequence
/// always travels with the vocabulary id, version and content digest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenSequence {
    pub vocabulary_id: VocabularyId,
    pub vocabulary_version: Version,
    pub vocabulary_digest: String,
    pub modality: Modality,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    pub ids: Vec<u32>,
    /// Symbols the vocabulary does not contain, carried literally. An id of
    /// `vocabulary length + i` stands for `escapes[i]`. Empty unless the
    /// sequence was encoded with [`UnknownPolicy::Escape`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub escapes: Vec<String>,
}

/// What an encoder does with a symbol its frozen vocabulary does not contain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownPolicy {
    /// Refuse the input.
    #[default]
    Strict,
    /// Carry the symbol literally in the sequence's escape table. The
    /// vocabulary is not changed and decoding returns the input exactly.
    Escape,
}

impl UnknownPolicy {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "strict" => Ok(Self::Strict),
            "escape" => Ok(Self::Escape),
            other => Err(KuteError::InvalidConfig(format!("unknown-symbol policy {other:?}; expected strict or escape"))),
        }
    }
}

/// Most escaped symbols one sequence may carry.
pub const MAX_ESCAPES: usize = 65_536;

#[derive(Serialize, Deserialize)]
struct ContainerHeader {
    vocabulary_id: VocabularyId,
    vocabulary_version: Version,
    vocabulary_digest: String,
    modality: Modality,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    adapter: Option<String>,
    count: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    escapes: Vec<String>,
    /// Format 2 only: width of each id in the compressed body, 1 to 4 bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id_bytes: Option<u8>,
}

/// Format 1: varint ids, nothing after them. Written by KUTE up to 0.10.
const MAGIC: &[u8; 5] = b"KUTE\x01";
/// Format 2: the ids are fixed-width little-endian integers in a zlib stream.
/// Written by KUTE up to 0.10, and still by the peer protocol.
const MAGIC_COMPRESSED: &[u8; 5] = b"KUTE\x02";
/// Format 3: format 1 followed by a checksum of everything before it.
const MAGIC_CHECKED: &[u8; 5] = b"KUTE\x03";
/// Format 4: format 2 followed by a checksum of everything before it.
const MAGIC_CHECKED_COMPRESSED: &[u8; 5] = b"KUTE\x04";
/// Bytes of checksum at the end of a format 3 or 4 container: the first
/// eight bytes of the SHA-256 of the magic, the header length, the header
/// and the ids. A change to any of them, the header's vocabulary id,
/// version and digest included, is refused unless the checksum is worked
/// out again. It is a checksum and not a signature: it is made without a
/// key, so anyone who rewrites a container on purpose can write a new one.
pub const CHECKSUM_BYTES: usize = 8;

/// Which of the four container formats some bytes claim to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ContainerFormat {
    /// 1 to 4.
    pub number: u8,
    /// The ids are in a zlib stream (formats 2 and 4).
    pub compressed: bool,
    /// The container ends in a checksum that covers its header and its ids
    /// (formats 3 and 4). A format 1 container has no check of its content
    /// at all; a format 2 container has zlib's check of its ids and none
    /// of its header.
    pub checked: bool,
}

fn checksum(covered: &[u8]) -> [u8; CHECKSUM_BYTES] {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(covered);
    let mut out = [0u8; CHECKSUM_BYTES];
    out.copy_from_slice(&digest[..CHECKSUM_BYTES]);
    out
}
/// Headers without escaped symbols stay far below this; the room is for the
/// escape table.
const MAX_HEADER: usize = 4 * 1024 * 1024;
/// DEFLATE cannot expand by more than about 1032 to 1, so a body that claims
/// more output than this for its size is rejected before any is produced.
const MAX_INFLATE_RATIO: u64 = 1040;
/// Largest buffer reserved on the word of a container header alone.
const MAX_PREALLOCATE: u64 = 1 << 20;

impl TokenSequence {
    /// Serialize to the `.kute` container (format 3): magic, little-endian
    /// header length, JSON header, LEB128 varint token ids, then a checksum
    /// of all of it ([`CHECKSUM_BYTES`]). KUTE 0.10 and earlier cannot read
    /// this; [`TokenSequence::to_bytes_unchecked`] writes what they read.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = self.plain(MAGIC_CHECKED)?;
        let sum = checksum(&out);
        out.extend_from_slice(&sum);
        Ok(out)
    }

    /// Format 1, as KUTE 0.10 and earlier wrote it: the same as
    /// [`TokenSequence::to_bytes`] without the checksum. Nothing in such a
    /// container shows that an id, or the header that names the
    /// vocabulary, was changed after it was written.
    pub fn to_bytes_unchecked(&self) -> Result<Vec<u8>> {
        self.plain(MAGIC)
    }

    fn plain(&self, magic: &[u8; 5]) -> Result<Vec<u8>> {
        let mut out = self.start_container(magic, None, self.ids.len() * 2 + CHECKSUM_BYTES)?;
        for &id in &self.ids {
            let mut v = id;
            loop {
                let byte = (v & 0x7f) as u8;
                v >>= 7;
                if v == 0 {
                    out.push(byte);
                    break;
                }
                out.push(byte | 0x80);
            }
        }
        Ok(out)
    }

    fn start_container(&self, magic: &[u8; 5], id_bytes: Option<u8>, body_hint: usize) -> Result<Vec<u8>> {
        let header = serde_json::to_vec(&ContainerHeader {
            vocabulary_id: self.vocabulary_id.clone(),
            vocabulary_version: self.vocabulary_version.clone(),
            vocabulary_digest: self.vocabulary_digest.clone(),
            modality: self.modality,
            adapter: self.adapter.clone(),
            count: self.ids.len() as u64,
            escapes: self.escapes.clone(),
            id_bytes,
        })?;
        if header.len() > MAX_HEADER || self.escapes.len() > MAX_ESCAPES {
            return Err(KuteError::LimitExceeded("token sequence header exceeds 4 MiB or carries more than 65,536 escaped symbols".into()));
        }
        let mut out = Vec::with_capacity(magic.len() + 4 + header.len() + body_hint);
        out.extend_from_slice(magic);
        out.extend_from_slice(&(header.len() as u32).to_le_bytes());
        out.extend_from_slice(&header);
        Ok(out)
    }

    /// Serialize to the compressed `.kute` container (format 4): the same
    /// header, then the ids as fixed-width little-endian integers inside one
    /// zlib stream, then a checksum of all of it ([`CHECKSUM_BYTES`]).
    /// Smaller than the plain form on anything repetitive; `from_bytes`
    /// reads every format. KUTE 0.10 and earlier cannot read this;
    /// [`TokenSequence::to_bytes_compressed_unchecked`] writes what they read.
    pub fn to_bytes_compressed(&self) -> Result<Vec<u8>> {
        let mut out = self.compressed(MAGIC_CHECKED_COMPRESSED)?;
        let sum = checksum(&out);
        out.extend_from_slice(&sum);
        Ok(out)
    }

    /// Format 2, as KUTE 0.10 and earlier wrote it, and as the peer
    /// protocol still carries it. zlib checks the ids; nothing checks the
    /// header, so the vocabulary it names can be rewritten unnoticed.
    pub fn to_bytes_compressed_unchecked(&self) -> Result<Vec<u8>> {
        self.compressed(MAGIC_COMPRESSED)
    }

    fn compressed(&self, magic: &[u8; 5]) -> Result<Vec<u8>> {
        let max = self.ids.iter().copied().max().unwrap_or(0);
        let width: usize = match max {
            0..=0xff => 1,
            0x100..=0xffff => 2,
            0x1_0000..=0xff_ffff => 3,
            _ => 4,
        };
        let mut plain = Vec::with_capacity(self.ids.len() * width);
        for &id in &self.ids {
            plain.extend_from_slice(&id.to_le_bytes()[..width]);
        }
        let out = self.start_container(magic, Some(width as u8), plain.len() / 2 + CHECKSUM_BYTES)?;
        let mut encoder = flate2::write::ZlibEncoder::new(out, flate2::Compression::best());
        encoder.write_all(&plain)?;
        Ok(encoder.finish()?)
    }

    /// Parse a `.kute` container of any format, 1 to 4. Rejects truncated,
    /// oversized or trailing data, and for formats 3 and 4 any container
    /// whose checksum does not match. Formats 1 and 2 are read as before
    /// and carry no such check: [`TokenSequence::container_format`] says
    /// which a container is.
    ///
    /// A compressed container can hold about four thousand times its own
    /// size in ids. For a container from a party you do not trust, use
    /// [`TokenSequence::from_bytes_bounded`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Self::from_bytes_bounded(bytes, u64::MAX)
    }

    /// As [`TokenSequence::from_bytes`], but a container that declares more
    /// than `max_tokens` tokens is refused before any id is read or
    /// decompressed, so the caller decides how much memory a container may
    /// claim.
    pub fn from_bytes_bounded(bytes: &[u8], max_tokens: u64) -> Result<Self> {
        Ok(Self::parse(bytes, max_tokens, true)?.0)
    }

    /// What a container says about itself, and how many ids it holds,
    /// without keeping the ids: the sequence comes back with `ids` empty,
    /// beside the count. Every check `from_bytes_bounded` makes is made,
    /// so a container this accepts is one that reads; memory does not
    /// grow with the count.
    pub fn describe_bytes(bytes: &[u8], max_tokens: u64) -> Result<(Self, u64)> {
        Self::parse(bytes, max_tokens, false)
    }

    /// Which format a container claims to be, from its first bytes alone.
    /// Nothing else is read, so this is not a check that it is valid.
    pub fn container_format(bytes: &[u8]) -> Result<ContainerFormat> {
        let (compressed, checked) = match bytes.get(..MAGIC.len()) {
            Some(m) if m == MAGIC => (false, false),
            Some(m) if m == MAGIC_COMPRESSED => (true, false),
            Some(m) if m == MAGIC_CHECKED => (false, true),
            Some(m) if m == MAGIC_CHECKED_COMPRESSED => (true, true),
            _ => return Err(KuteError::InvalidInput("not a valid .kute token sequence: missing KUTE magic".into())),
        };
        Ok(ContainerFormat { number: bytes[MAGIC.len() - 1], compressed, checked })
    }

    fn parse(bytes: &[u8], max_tokens: u64, keep: bool) -> Result<(Self, u64)> {
        let bad = |why: &str| KuteError::InvalidInput(format!("not a valid .kute token sequence: {why}"));
        if bytes.len() < MAGIC.len() + 4 {
            return Err(bad("missing KUTE magic"));
        }
        let ContainerFormat { compressed, checked, .. } = Self::container_format(bytes)?;
        // The checksum first: nothing in a container that fails it is
        // believed, its header included.
        let bytes = if checked {
            let covered = bytes.len().checked_sub(CHECKSUM_BYTES).filter(|&n| n >= MAGIC.len() + 4).ok_or_else(|| bad("too short to hold its checksum"))?;
            if checksum(&bytes[..covered]) != bytes[covered..] {
                return Err(KuteError::Integrity(
                    "token container: the checksum does not match, so the header or the ids were changed after it was written, or the file is cut short".into(),
                ));
            }
            &bytes[..covered]
        } else {
            bytes
        };
        let mut pos = MAGIC.len();
        let header_len = u32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        pos += 4;
        if header_len > MAX_HEADER {
            return Err(bad("header longer than 4 MiB"));
        }
        let header_end = pos.checked_add(header_len).filter(|&e| e <= bytes.len()).ok_or_else(|| bad("truncated header"))?;
        let header: ContainerHeader = serde_json::from_slice(&bytes[pos..header_end]).map_err(|e| bad(&format!("header: {e}")))?;
        pos = header_end;
        if header.count > max_tokens {
            return Err(KuteError::LimitExceeded(format!("the container declares {} tokens; the limit is {max_tokens}", header.count)));
        }
        if header.escapes.len() > MAX_ESCAPES || header.escapes.iter().any(|s| s.is_empty() || s.len() > crate::vocab::MAX_SYMBOL_BYTES) {
            return Err(bad("escape table too large, or an escaped symbol is empty or oversized"));
        }
        let remaining = bytes.len() - pos;
        let ids = if compressed {
            let width = match header.id_bytes {
                Some(w @ 1..=4) => w as usize,
                _ => return Err(bad("compressed container needs id_bytes between 1 and 4")),
            };
            let expected = header.count.checked_mul(width as u64).ok_or_else(|| bad("token count overflows"))?;
            if expected > (remaining as u64).saturating_mul(MAX_INFLATE_RATIO) {
                return Err(bad("declared token count exceeds what the data can hold"));
            }
            let mut decoder = flate2::read::ZlibDecoder::new(&bytes[pos..]);
            if !keep {
                // The same stream, read through a small buffer and counted.
                let mut limited = (&mut decoder).take(expected + 1);
                let mut buffer = [0u8; 1 << 16];
                let mut seen = 0u64;
                loop {
                    match limited.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(n) => seen += n as u64,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(e) => return Err(bad(&format!("compressed ids: {e}"))),
                    }
                }
                if seen != expected {
                    return Err(bad("token count does not match the header"));
                }
                if decoder.total_in() != remaining as u64 {
                    return Err(bad("data after the compressed ids"));
                }
                return Ok((Self::from_header(header, Vec::new()), expected / width as u64));
            }
            // The ids are read through a small buffer and widened as they
            // arrive, so the inflated bytes are never held whole beside the
            // ids: for one-byte ids that would be a quarter as much again.
            // The count comes from the file, so it only sizes the list up
            // to a fixed bound. Past that the list grows as real data
            // arrives; a header that claims gigabytes over a short or
            // corrupt stream costs nothing.
            let mut ids: Vec<u32> = Vec::with_capacity((header.count.min(MAX_PREALLOCATE / 4)) as usize);
            // One byte past the expected length, so a longer stream is caught
            // and the stream checksum is verified.
            let mut limited = (&mut decoder).take(expected + 1);
            let mut buffer = vec![0u8; 1 << 16];
            let (mut held, mut seen) = (0usize, 0u64);
            loop {
                match limited.read(&mut buffer[held..]) {
                    Ok(0) => break,
                    Ok(n) => {
                        seen += n as u64;
                        let filled = held + n;
                        let whole = filled - filled % width;
                        ids.extend(buffer[..whole].chunks_exact(width).map(|c| {
                            let mut le = [0u8; 4];
                            le[..width].copy_from_slice(c);
                            u32::from_le_bytes(le)
                        }));
                        buffer.copy_within(whole..filled, 0);
                        held = filled - whole;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(bad(&format!("compressed ids: {e}"))),
                }
            }
            if seen != expected {
                return Err(bad("token count does not match the header"));
            }
            if decoder.total_in() != remaining as u64 {
                return Err(bad("data after the compressed ids"));
            }
            ids
        } else {
            if header.id_bytes.is_some() {
                return Err(bad("id_bytes belongs to the compressed format only"));
            }
            Self::read_varints(&bytes[pos..], header.count, keep).map_err(bad)?
        };
        let count = header.count;
        Ok((Self::from_header(header, ids), count))
    }

    fn from_header(header: ContainerHeader, ids: Vec<u32>) -> Self {
        Self {
            vocabulary_id: header.vocabulary_id,
            vocabulary_version: header.vocabulary_version,
            vocabulary_digest: header.vocabulary_digest,
            modality: header.modality,
            adapter: header.adapter,
            ids,
            escapes: header.escapes,
        }
    }

    /// The ids, or none of them when `keep` is false; checked the same
    /// either way.
    fn read_varints(bytes: &[u8], count: u64, keep: bool) -> std::result::Result<Vec<u32>, &'static str> {
        let bad = |why: &'static str| why;
        let mut pos = 0;
        if count > bytes.len() as u64 {
            return Err(bad("declared token count exceeds the data present"));
        }
        let mut ids = Vec::with_capacity(if keep { count as usize } else { 0 });
        let mut seen = 0u64;
        while pos < bytes.len() {
            let mut value: u32 = 0;
            let mut shift = 0u32;
            loop {
                let byte = *bytes.get(pos).ok_or_else(|| bad("truncated token id"))?;
                pos += 1;
                let low = (byte & 0x7f) as u32;
                if shift == 28 && low > 0x0f {
                    return Err(bad("token id overflows 32 bits"));
                }
                value |= low << shift;
                if byte & 0x80 == 0 {
                    // One id, one encoding: a padded form such as 0x85 0x00
                    // for 5 is refused, so equal sequences have equal bytes.
                    if byte == 0 && shift > 0 {
                        return Err(bad("token id has a padded encoding"));
                    }
                    break;
                }
                shift += 7;
                if shift > 28 {
                    return Err(bad("token id overflows 32 bits"));
                }
            }
            seen += 1;
            if keep {
                ids.push(value);
            }
        }
        if seen != count {
            return Err(bad("token count does not match the header"));
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describing_a_container_agrees_with_reading_it() {
        let whole = seq((0..5000u32).map(|i| i * 7919 % 70_000).collect());
        for bytes in [whole.to_bytes().unwrap(), whole.to_bytes_compressed().unwrap(), whole.to_bytes_unchecked().unwrap(), whole.to_bytes_compressed_unchecked().unwrap()] {
            let (described, count) = TokenSequence::describe_bytes(&bytes, 5000).unwrap();
            assert_eq!(count, 5000);
            assert!(described.ids.is_empty());
            assert_eq!(described.vocabulary_digest, whole.vocabulary_digest);
            assert!(matches!(TokenSequence::describe_bytes(&bytes, 4999), Err(KuteError::LimitExceeded(_))));
            // Whatever damage reading refuses, describing refuses, in the
            // same words: a byte dropped, a byte added, each byte flipped.
            let mut damaged = vec![bytes[..bytes.len() - 1].to_vec(), [bytes.as_slice(), &[0]].concat()];
            for at in (0..bytes.len()).step_by(bytes.len() / 97 + 1) {
                let mut flipped = bytes.clone();
                flipped[at] ^= 0x40;
                damaged.push(flipped);
            }
            for d in &damaged {
                let read = TokenSequence::from_bytes_bounded(d, 5000).map(|s| s.ids.len() as u64).map_err(|e| e.to_string());
                let told = TokenSequence::describe_bytes(d, 5000).map(|(_, n)| n).map_err(|e| e.to_string());
                assert_eq!(read, told);
            }
        }
    }

    fn seq(ids: Vec<u32>) -> TokenSequence {
        TokenSequence {
            vocabulary_id: VocabularyId::parse("kute:test").unwrap(),
            vocabulary_version: Version::new(1, 0, 0),
            vocabulary_digest: "sha256:00".into(),
            modality: Modality::Text,
            adapter: Some("text".into()),
            ids,
            escapes: Vec::new(),
        }
    }

    #[test]
    fn container_round_trip() {
        let s = seq(vec![0, 1, 127, 128, 255, 16_384, 1_048_576, u32::MAX]);
        let bytes = s.to_bytes().unwrap();
        assert_eq!(TokenSequence::from_bytes(&bytes).unwrap(), s);
        let empty = seq(vec![]);
        assert_eq!(TokenSequence::from_bytes(&empty.to_bytes().unwrap()).unwrap(), empty);
    }

    /// Compressed ids are read through a buffer that is not a whole
    /// number of three-byte ids long: an id that falls across two reads
    /// comes back whole, at every width, checked or not.
    #[test]
    fn compressed_ids_longer_than_the_read_buffer_come_back_at_every_width() {
        for (width, top) in [(1u8, 200u32), (2, 60_000), (3, 16_000_000), (4, u32::MAX)] {
            let ids: Vec<u32> = (0..150_001u32).map(|i| i.wrapping_mul(2_654_435_761) % top).chain([top]).collect();
            let s = seq(ids);
            for bytes in [s.to_bytes_compressed().unwrap(), s.to_bytes_compressed_unchecked().unwrap()] {
                assert_eq!(TokenSequence::from_bytes(&bytes).unwrap(), s, "ids of {width} bytes");
                assert_eq!(TokenSequence::describe_bytes(&bytes, u64::MAX).unwrap().1, s.ids.len() as u64);
                assert!(TokenSequence::from_bytes(&bytes[..bytes.len() - 9]).is_err(), "cut short, ids of {width} bytes");
            }
        }
    }

    #[test]
    fn compressed_container_round_trip() {
        for ids in [vec![], vec![7], vec![0, 255], vec![0, 256, 65_535], vec![65_536, 3], vec![1, u32::MAX], (0..5000).map(|i| i % 97).collect()] {
            let s = seq(ids);
            let bytes = s.to_bytes_compressed().unwrap();
            assert_eq!(TokenSequence::from_bytes(&bytes).unwrap(), s);
        }
        let repetitive = seq((0..20_000).map(|i| 300 + i % 50).collect());
        assert!(repetitive.to_bytes_compressed().unwrap().len() * 10 < repetitive.to_bytes().unwrap().len());
    }

    #[test]
    fn compressed_container_rejects_damage() {
        let s = seq((0..400).map(|i| 1000 + i % 13).collect());
        let checked = s.to_bytes_compressed().unwrap();
        for cut in 0..checked.len() {
            assert!(TokenSequence::from_bytes(&checked[..cut]).is_err(), "truncated at {cut}");
        }
        // The rest is about what format 2 refuses by itself, without a
        // checksum to refuse it first.
        let bytes = s.to_bytes_compressed_unchecked().unwrap();
        for cut in 0..bytes.len() {
            assert!(TokenSequence::from_bytes(&bytes[..cut]).is_err(), "truncated at {cut}");
        }
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(TokenSequence::from_bytes(&extra).is_err());
        // A header that claims more ids than the body holds, and one that
        // claims an absurd number, are both refused.
        let text = String::from_utf8_lossy(&bytes).to_string();
        assert!(text.contains("\"count\":400"));
        for claim in ["401", "399", "999999999999"] {
            let mut forged = Vec::new();
            let header_len = u32::from_le_bytes([bytes[5], bytes[6], bytes[7], bytes[8]]) as usize;
            let header = String::from_utf8(bytes[9..9 + header_len].to_vec()).unwrap().replace("\"count\":400", &format!("\"count\":{claim}"));
            forged.extend_from_slice(&bytes[..5]);
            forged.extend_from_slice(&(header.len() as u32).to_le_bytes());
            forged.extend_from_slice(header.as_bytes());
            forged.extend_from_slice(&bytes[9 + header_len..]);
            assert!(TokenSequence::from_bytes(&forged).is_err(), "count {claim}");
        }
        // A header may claim as many ids as the ratio limit allows over a body
        // that is not a zlib stream at all. The reader must refuse it without
        // first reserving the claimed size (64 GiB here).
        let junk = 64usize << 20;
        let header = format!(
            "{{\"vocabulary_id\":\"kute:test\",\"vocabulary_version\":\"1.0.0\",\"vocabulary_digest\":\"sha256:00\",\"modality\":\"text\",\"count\":{},\"id_bytes\":1}}",
            junk as u64 * 1024
        );
        let mut bomb = Vec::with_capacity(9 + header.len() + junk);
        bomb.extend_from_slice(MAGIC_COMPRESSED);
        bomb.extend_from_slice(&(header.len() as u32).to_le_bytes());
        bomb.extend_from_slice(header.as_bytes());
        bomb.resize(bomb.len() + junk, 0xaa);
        assert!(TokenSequence::from_bytes(&bomb).is_err());
        let mut flipped = bytes.clone();
        let last = flipped.len() - 6;
        flipped[last] ^= 0x40;
        assert!(TokenSequence::from_bytes(&flipped).is_err());
    }

    #[test]
    fn escapes_survive_both_containers() {
        let mut s = seq(vec![3, 9, 10, 4]);
        s.escapes = vec!["VALVE_7_OPEN".into(), "naïve symbol".into()];
        assert_eq!(TokenSequence::from_bytes(&s.to_bytes().unwrap()).unwrap(), s);
        assert_eq!(TokenSequence::from_bytes(&s.to_bytes_compressed().unwrap()).unwrap(), s);
        s.escapes = vec![String::new()];
        assert!(TokenSequence::from_bytes(&s.to_bytes().unwrap()).is_err());
    }

    /// Malformed containers must be refused, never panic and never allocate
    /// by a forged count. Deterministic mutations stand in for a fuzzer.
    #[test]
    fn mutated_containers_never_panic() {
        let mut base = seq((0..300).map(|i| (i * 37) % 5000).collect());
        base.escapes = vec!["X".into()];
        let mut state = 0x243f6a8885a308d3u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for original in [base.to_bytes().unwrap(), base.to_bytes_compressed().unwrap(), base.to_bytes_unchecked().unwrap(), base.to_bytes_compressed_unchecked().unwrap()] {
            for _ in 0..6000 {
                let mut bytes = original.clone();
                for _ in 0..(1 + next() % 4) {
                    let at = (next() % bytes.len() as u64) as usize;
                    match next() % 4 {
                        0 => bytes[at] ^= 1 << (next() % 8),
                        1 => bytes[at] = next() as u8,
                        2 => bytes.truncate(at),
                        _ => bytes.insert(at, next() as u8),
                    }
                    if bytes.is_empty() {
                        break;
                    }
                }
                if let Ok(parsed) = TokenSequence::from_bytes(&bytes) {
                    assert!(parsed.ids.len() <= 400_000 && parsed.escapes.len() <= MAX_ESCAPES);
                }
            }
        }
    }

    #[test]
    fn container_rejects_damage() {
        for bytes in [seq(vec![1, 2, 300, 70_000]).to_bytes().unwrap(), seq(vec![1, 2, 300, 70_000]).to_bytes_unchecked().unwrap()] {
            for cut in 0..bytes.len() {
                assert!(TokenSequence::from_bytes(&bytes[..cut]).is_err(), "truncated at {cut}");
            }
            let mut extra = bytes.clone();
            extra.push(0x05);
            assert!(TokenSequence::from_bytes(&extra).is_err());
        }
        let mut overflow = seq(vec![]).to_bytes_unchecked().unwrap();
        overflow.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0x7f]);
        assert!(TokenSequence::from_bytes(&overflow).is_err());
        assert!(TokenSequence::from_bytes(b"not a kute file").is_err());
    }

    #[test]
    fn padded_token_ids_are_refused() {
        let seq = TokenSequence {
            vocabulary_id: "kute:test:pad".parse().unwrap(),
            vocabulary_version: "1.0.0".parse().unwrap(),
            vocabulary_digest: "sha256:00".into(),
            modality: Modality::Text,
            adapter: None,
            ids: vec![5],
            escapes: Vec::new(),
        };
        let mut bytes = seq.to_bytes_unchecked().unwrap();
        assert_eq!(bytes.pop(), Some(5));
        let mut exact = bytes.clone();
        exact.push(5);
        assert_eq!(TokenSequence::from_bytes(&exact).unwrap().ids, vec![5]);
        // The same id with a continuation bit and a zero byte after it.
        bytes.extend_from_slice(&[0x85, 0x00]);
        assert!(TokenSequence::from_bytes(&bytes).is_err());
    }

    /// Every way of changing one bit of a container.
    fn single_bit_changes(bytes: &[u8]) -> impl Iterator<Item = (usize, Vec<u8>)> + '_ {
        (0..bytes.len() * 8).map(move |bit| {
            let mut changed = bytes.to_vec();
            changed[bit / 8] ^= 1 << (bit % 8);
            (bit, changed)
        })
    }

    #[test]
    fn a_single_bit_change_anywhere_in_a_checked_container_is_refused() {
        let mut s = seq(vec![1, 2, 3, 300, 5, 6, 70_000, 8]);
        s.escapes = vec!["X".into()];
        for (bytes, number) in [(s.to_bytes().unwrap(), 3), (s.to_bytes_compressed().unwrap(), 4)] {
            assert_eq!(TokenSequence::from_bytes(&bytes).unwrap(), s);
            let format = TokenSequence::container_format(&bytes).unwrap();
            assert!(format.checked && format.number == number && format.compressed == (number == 4));
            for (bit, changed) in single_bit_changes(&bytes) {
                assert!(TokenSequence::from_bytes(&changed).is_err(), "format {number}: bit {bit} changed and the container was still read");
                assert!(TokenSequence::describe_bytes(&changed, u64::MAX).is_err(), "format {number}: bit {bit}");
            }
        }
    }

    /// What the checksum is for, shown on the format that has none: the
    /// same change that format 3 refuses, format 1 reads as other ids.
    #[test]
    fn an_unchecked_container_reads_a_changed_id_as_another_id() {
        let s = seq(vec![1, 2, 3, 4, 5, 6, 7, 8]);
        let old = s.to_bytes_unchecked().unwrap();
        assert_eq!(TokenSequence::from_bytes(&old).unwrap(), s);
        assert!(!TokenSequence::container_format(&old).unwrap().checked);
        assert_eq!(s.to_bytes().unwrap().len(), old.len() + CHECKSUM_BYTES);
        let mut changed = old.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        let read = TokenSequence::from_bytes(&changed).unwrap();
        assert_eq!(read.ids, vec![1, 2, 3, 4, 5, 6, 7, 9]);
        // The same bit in the checked form.
        let mut checked = s.to_bytes().unwrap();
        let at = checked.len() - CHECKSUM_BYTES - 1;
        checked[at] ^= 1;
        assert!(matches!(TokenSequence::from_bytes(&checked), Err(KuteError::Integrity(_))));
    }

    /// A header rewritten to name another vocabulary, or the same one in
    /// another version, and a container relabelled as an older format.
    #[test]
    fn a_rewritten_header_or_a_relabelled_format_is_refused() {
        let s = seq((0..50).map(|i| i % 7).collect());
        let rewrite = |bytes: &[u8], from: &str, to: &str| {
            assert_eq!(from.len(), to.len());
            let at = bytes.windows(from.len()).position(|w| w == from.as_bytes()).unwrap_or_else(|| panic!("{from} is not in the header"));
            let mut out = bytes.to_vec();
            out[at..at + to.len()].copy_from_slice(to.as_bytes());
            out
        };
        let changes = [("\"sha256:00\"", "\"sha256:ff\""), ("\"1.0.0\"", "\"1.0.1\""), ("kute:test", "kute:tesu"), ("\"text\",\"adapter\"", "\"text\",\"adaptor\"")];
        for bytes in [s.to_bytes().unwrap(), s.to_bytes_compressed().unwrap()] {
            for (from, to) in changes {
                let refused = TokenSequence::from_bytes(&rewrite(&bytes, from, to)).unwrap_err();
                assert!(matches!(refused, KuteError::Integrity(_)), "{from} to {to}: {refused}");
            }
            // Relabelled as each other format, and as the same format
            // without its checksum.
            for other in 1..=4u8 {
                let mut relabelled = bytes.clone();
                if relabelled[4] == other {
                    continue;
                }
                relabelled[4] = other;
                assert!(TokenSequence::from_bytes(&relabelled).is_err(), "relabelled as format {other}");
            }
        }
        // The formats without a checksum take the same rewrites: this is
        // what a file written by 0.10 or earlier cannot promise.
        for bytes in [s.to_bytes_unchecked().unwrap(), s.to_bytes_compressed_unchecked().unwrap()] {
            let read = TokenSequence::from_bytes(&rewrite(&bytes, "\"sha256:00\"", "\"sha256:ff\"")).unwrap();
            assert_eq!((read.vocabulary_digest.as_str(), &read.ids), ("sha256:ff", &s.ids));
            let read = TokenSequence::from_bytes(&rewrite(&bytes, "\"1.0.0\"", "\"1.0.1\"")).unwrap();
            assert_eq!(read.vocabulary_version, Version::new(1, 0, 1));
        }
    }

    #[test]
    fn a_checked_container_too_short_for_its_checksum_is_refused() {
        for magic in [MAGIC_CHECKED, MAGIC_CHECKED_COMPRESSED] {
            for length in 0..MAGIC.len() + 4 + CHECKSUM_BYTES {
                let mut bytes = magic.to_vec();
                bytes.resize(length.max(MAGIC.len()), 0);
                assert!(TokenSequence::from_bytes(&bytes).is_err(), "{length} bytes");
            }
        }
    }
}
