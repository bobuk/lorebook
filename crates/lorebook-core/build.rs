//! Writes the vocabulary of o200k_base, as tiktoken-rs has it, as a table that is ready to be
//! asked: see `src/tokens.rs`. tiktoken-rs builds its maps anew in every process, which takes
//! longer than all the rest of a command.

use std::path::Path;

#[path = "src/tokens/table.rs"]
mod table;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/tokens/table.rs");
    let bpe = tiktoken_rs::o200k_base().expect("the vocabulary of tiktoken-rs");
    // The special tokens come after the last rank, with a gap.
    let tokens: Vec<Vec<u8>> = (0..).map_while(|rank| bpe.decode_bytes(&[rank]).ok()).collect();
    let out = std::env::var("OUT_DIR").expect("OUT_DIR of a build script");
    let out = Path::new(&out);
    std::fs::write(out.join("o200k.bin"), table::write(&tokens)).expect("the table is written");
    std::fs::write(out.join("o200k.pattern"), tiktoken_rs::O200K_BASE_PAT_STR).expect("the pattern is written");
}
