//! Token counts with one tokenizer, o200k_base (as cm decision 111). The vocabulary and the
//! pattern are those of tiktoken-rs, made ready by the build script; the tests compare the
//! counts with it.

mod table;

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::LazyLock;

use fancy_regex::Regex;
use table::Table;

static TABLE: LazyLock<Table> = LazyLock::new(|| Table::read(include_bytes!(concat!(env!("OUT_DIR"), "/o200k.bin"))));
static PIECES: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = include_str!(concat!(env!("OUT_DIR"), "/o200k.pattern"));
    Regex::new(pattern).expect("the pattern of o200k_base")
});

/// The o200k_base tokens of a text.
pub fn count(text: &str) -> usize {
    let mut n = 0;
    let mut end = 0;
    for piece in PIECES.find_iter(text) {
        // The pattern gives up on a text that is too hard for it; what is left is one piece.
        let Ok(piece) = piece else { break };
        n += merged(piece.as_str().as_bytes());
        end = piece.end();
    }
    n + merged(&text.as_bytes()[end..])
}

/// The tokens of one piece: neighbours are joined, the lowest rank first and then the left one,
/// while two of them are a token together.
fn merged(piece: &[u8]) -> usize {
    if piece.len() < 2 || TABLE.rank(piece).is_some() {
        return piece.len().min(1);
    }
    let end = piece.len();
    // Each part is known by its begin; `next[end]` and `before[0]` are not used.
    let mut next: Vec<usize> = (1..=end + 1).collect();
    let mut before: Vec<usize> = (0..=end).map(|n| n.saturating_sub(1)).collect();
    let mut gone = vec![false; end];
    // Two neighbours: their rank together, the begin of the left one, the end of the right one.
    let mut pairs = BinaryHeap::new();
    let pair = |a: usize, b: usize| TABLE.rank(&piece[a..b]).map(|rank| Reverse((rank, a, b)));
    pairs.extend((0..end - 1).filter_map(|a| pair(a, a + 2)));
    let mut parts = end;
    while let Some(Reverse((_, a, b))) = pairs.pop() {
        // Both have to be as they were when they were put here.
        if gone[a] || next[a] == end || next[next[a]] != b {
            continue;
        }
        gone[next[a]] = true;
        next[a] = b;
        before[b] = a;
        parts -= 1;
        if a > 0 {
            pairs.extend(pair(before[a], b));
        }
        if b < end {
            pairs.extend(pair(a, next[b]));
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn reference(text: &str) -> usize {
        tiktoken_rs::o200k_base_singleton().encode_ordinary(text).len()
    }

    #[test]
    fn counts_are_those_of_tiktoken() {
        let long = "ab".repeat(3000);
        let blank = " \t".repeat(400);
        for t in [
            "",
            " ",
            "a",
            "\n\n\n",
            "A paid seat is never dropped.",
            "it's we'LL don't I'M",
            "fn main() { let x = \"\\u{1F600}\"; }\r\n\r\n\tx",
            "Старый причал закрыт зимой, а новый — нет.",
            "日本語のテキスト 한국어 العربية ไทย",
            "👩‍👩‍👧‍👦🏳️‍🌈 é e\u{301}",
            "1234567890 3.14159 1e10",
            "=================================-----------------------",
            "<|endoftext|>",
            &long,
            &blank,
            include_str!("tokens.rs"),
            include_str!("context.rs"),
            include_str!("../README.md"),
        ] {
            assert_eq!(count(t), reference(t), "{:?}", t.chars().take(60).collect::<String>());
        }
    }

    #[test]
    fn every_token_is_in_the_table() {
        let bpe = tiktoken_rs::o200k_base_singleton();
        let ranks = (0..).map_while(|r| Some((r, bpe.decode_bytes(&[r]).ok()?)));
        let mut n = 0;
        for (rank, token) in ranks {
            assert_eq!(TABLE.rank(&token), Some(rank));
            n += 1;
        }
        assert!(n > 199_000, "{n}");
        assert_eq!(TABLE.rank(b"no token has these words"), None);
    }

    proptest! {
        #[test]
        fn any_text_has_the_count_of_tiktoken(t in "\\PC{0,80}", w in "[a-zA-Z' \n\t0-9./_-]{0,200}") {
            prop_assert_eq!(count(&t), reference(&t));
            prop_assert_eq!(count(&w), reference(&w));
        }
    }
}
