//! Token counts with one tokenizer, o200k_base (as cm decision 111).

/// The o200k_base tokens of a text.
pub fn count(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    tiktoken_rs::o200k_base_singleton().encode_ordinary(text).len()
}
