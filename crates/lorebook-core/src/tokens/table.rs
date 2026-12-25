//! The table of a vocabulary: bytes that are asked where they lie, with nothing to load. The
//! build script writes it and the library reads it.
//!
//! All numbers are little-endian `u32`: the number of tokens, the number of slots (a power of
//! two), the end of each token in the text of all tokens by rank, the slots (rank + 1, or 0
//! for a free one; a taken slot sends to the next), then the text.

/// FNV-1a.
fn hash(token: &[u8]) -> usize {
    let mut h: u32 = 0x811c_9dc5;
    for b in token {
        h = (h ^ u32::from(*b)).wrapping_mul(0x0100_0193);
    }
    // The low bits choose the slot: mix the high ones in.
    (h ^ (h >> 15)) as usize
}

#[allow(dead_code)] // Only the build script writes.
pub fn write(tokens: &[Vec<u8>]) -> Vec<u8> {
    let slots = (tokens.len() * 2).next_power_of_two();
    let mut taken = vec![0u32; slots];
    let mut ends = Vec::new();
    let mut text = Vec::new();
    for (rank, t) in tokens.iter().enumerate() {
        text.extend_from_slice(t);
        ends.push(text.len() as u32);
        let mut at = hash(t) & (slots - 1);
        while taken[at] != 0 {
            at = (at + 1) & (slots - 1);
        }
        taken[at] = rank as u32 + 1;
    }
    let head = [tokens.len() as u32, slots as u32];
    let numbers = head.iter().chain(&ends).chain(&taken);
    let mut out: Vec<u8> = numbers.flat_map(|n| n.to_le_bytes()).collect();
    out.extend(text);
    out
}

#[allow(dead_code)] // Only the library reads.
pub struct Table<'a> {
    ends: &'a [u8],
    slots: &'a [u8],
    text: &'a [u8],
    mask: usize,
}

#[allow(dead_code)]
impl<'a> Table<'a> {
    pub fn read(bytes: &'a [u8]) -> Table<'a> {
        let (tokens, slots) = (number(bytes, 0), number(bytes, 1));
        let (ends, rest) = bytes[8..].split_at(tokens * 4);
        let (slots, text) = rest.split_at(slots * 4);
        Table {
            ends,
            slots,
            text,
            mask: slots.len() / 4 - 1,
        }
    }

    pub fn rank(&self, token: &[u8]) -> Option<u32> {
        let mut at = hash(token) & self.mask;
        loop {
            let rank = number(self.slots, at).checked_sub(1)?;
            let begin = if rank == 0 { 0 } else { number(self.ends, rank - 1) };
            if &self.text[begin..number(self.ends, rank)] == token {
                return Some(rank as u32);
            }
            at = (at + 1) & self.mask;
        }
    }
}

fn number(bytes: &[u8], n: usize) -> usize {
    let four = &bytes[n * 4..n * 4 + 4];
    u32::from_le_bytes([four[0], four[1], four[2], four[3]]) as usize
}
