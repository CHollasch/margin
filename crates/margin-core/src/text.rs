//! Decoding files, and converting between Rust byte offsets and JavaScript UTF-16 offsets.

/// Turns file bytes into text. Handles UTF-8 and UTF-16 with a byte order mark; anything
/// undecodable becomes a replacement character so that a file always opens.
pub fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => decode_utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => decode_utf16(rest, u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn decode_utf16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| read([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

/// Largest char boundary at or below `i`.
pub fn floor_boundary(s: &str, i: usize) -> usize {
    let mut i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Converts offsets in one string between bytes and UTF-16 code units.
pub struct Utf16Map<'a> {
    source: &'a str,
    /// (byte, utf16) position just after each non-ASCII character.
    steps: Vec<(usize, u32)>,
}

impl<'a> Utf16Map<'a> {
    pub fn new(source: &'a str) -> Self {
        let mut steps = Vec::new();
        if !source.is_ascii() {
            let mut units = 0;
            for (i, c) in source.char_indices() {
                units += c.len_utf16() as u32;
                if !c.is_ascii() {
                    steps.push((i + c.len_utf8(), units));
                }
            }
        }
        Self { source, steps }
    }

    pub fn to_utf16(&self, byte: usize) -> u32 {
        let i = self.steps.partition_point(|s| s.0 <= byte);
        let (b, u) = if i == 0 { (0, 0) } else { self.steps[i - 1] };
        u + (byte - b) as u32
    }

    /// Clamps to the text and never lands inside a character.
    pub fn to_byte(&self, unit: u32) -> usize {
        let i = self.steps.partition_point(|s| s.1 <= unit);
        let (b, u) = if i == 0 { (0, 0) } else { self.steps[i - 1] };
        floor_boundary(self.source, b + (unit - u) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_convert_both_ways() {
        let s = "aé😀b漢c";
        let map = Utf16Map::new(s);
        for (i, _) in s.char_indices().chain([(s.len(), ' ')]) {
            let units = s[..i].encode_utf16().count() as u32;
            assert_eq!(map.to_utf16(i), units);
            assert_eq!(map.to_byte(units), i);
        }
        assert_eq!(map.to_byte(3), 3, "inside the emoji rounds down to its start");
        assert_eq!(map.to_byte(9999), s.len());
    }

    #[test]
    fn decodes_byte_order_marks() {
        assert_eq!(decode(b"\xEF\xBB\xBF# Hi"), "# Hi");
        assert_eq!(decode(&[0xFF, 0xFE, b'H', 0, b'i', 0]), "Hi");
        assert_eq!(decode(&[0xFE, 0xFF, 0, b'H', 0, b'i']), "Hi");
        assert_eq!(decode(b"a\xFFb"), "a\u{FFFD}b");
    }
}
