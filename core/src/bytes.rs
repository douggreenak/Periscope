//! Reading numbers out of a file held in memory, without ever running past it.

pub(crate) trait Bytes {
    fn part(&self, at: usize, size: usize) -> Option<&[u8]>;

    fn u8(&self, at: usize) -> Option<u8> {
        self.part(at, 1).map(|b| b[0])
    }
    fn le16(&self, at: usize) -> Option<u16> {
        self.part(at, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn be16(&self, at: usize) -> Option<u16> {
        self.le16(at).map(u16::swap_bytes)
    }
    fn le32(&self, at: usize) -> Option<u32> {
        let b = self.part(at, 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn be32(&self, at: usize) -> Option<u32> {
        self.le32(at).map(u32::swap_bytes)
    }
    fn le64(&self, at: usize) -> Option<u64> {
        Some(u64::from(self.le32(at)?) | u64::from(self.le32(at.checked_add(4)?)?) << 32)
    }
    fn be64(&self, at: usize) -> Option<u64> {
        self.le64(at).map(u64::swap_bytes)
    }
    fn f32(&self, at: usize) -> Option<f32> {
        self.le32(at).map(f32::from_bits)
    }
    fn f64(&self, at: usize) -> Option<f64> {
        self.le64(at).map(f64::from_bits)
    }
    fn n16(&self, at: usize, big: bool) -> Option<u16> {
        if big {
            self.be16(at)
        } else {
            self.le16(at)
        }
    }
    fn n32(&self, at: usize, big: bool) -> Option<u32> {
        if big {
            self.be32(at)
        } else {
            self.le32(at)
        }
    }
    /// Latin text of a fixed size, up to the first zero.
    fn words(&self, at: usize, size: usize) -> Option<String> {
        let b = self.part(at, size)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Some(
            b[..end]
                .iter()
                .map(|&c| c as char)
                .collect::<String>()
                .trim()
                .to_string(),
        )
    }
}

impl Bytes for [u8] {
    fn part(&self, at: usize, size: usize) -> Option<&[u8]> {
        self.get(at..at.checked_add(size)?)
    }
}
