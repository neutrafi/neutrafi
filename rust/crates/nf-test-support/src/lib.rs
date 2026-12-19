//! Dev-only test helpers shared by the Neutrafi crates.
//!
//! Depend on this crate only under `[dev-dependencies]`. `nf-remote-proto` is
//! MIT OR Apache-2.0 and may not depend on an AGPL crate, so it keeps its own
//! copy of these helpers.

use proptest::prelude::*;

pub mod counting_alloc;

// Registered here so this crate's own tests cover the counter in `counting_alloc`.
#[cfg(test)]
#[global_allocator]
static ALLOCATOR: counting_alloc::CountingAlloc = counting_alloc::CountingAlloc;

/// Case count for a proptest block: the `PROPTEST_CASES` environment variable
/// when it parses, otherwise `default`.
pub fn env_cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// Separators that `TextMutation::Separator` swaps in. Identical in every
/// crate that uses these mutations.
const SEPARATORS: &[&str] = &[",", ";", "\t", " ", "\u{00a0}", "|"];

/// One random edit to a text sample, applied by [`apply_text_mutation`].
#[derive(Debug, Clone)]
pub enum TextMutation {
    Flip(usize, u8),
    Truncate(usize),
    Insert(usize, String),
    DuplicateLine(usize),
    DeleteLine(usize),
    Separator(usize, String),
}

/// Strategy over every mutation kind. `insert_tokens` is the crate's own list
/// of strings that `Insert` splices in; keep it in the same order to keep
/// generated cases stable.
pub fn text_mutation(
    insert_tokens: &'static [&'static str],
) -> impl Strategy<Value = TextMutation> {
    prop_oneof![
        (any::<usize>(), any::<u8>()).prop_map(|(at, byte)| TextMutation::Flip(at, byte)),
        any::<usize>().prop_map(TextMutation::Truncate),
        (any::<usize>(), prop::sample::select(insert_tokens))
            .prop_map(|(at, token)| TextMutation::Insert(at, token.to_string())),
        any::<usize>().prop_map(TextMutation::DuplicateLine),
        any::<usize>().prop_map(TextMutation::DeleteLine),
        (any::<usize>(), prop::sample::select(SEPARATORS))
            .prop_map(|(at, separator)| TextMutation::Separator(at, separator.to_string())),
    ]
}

/// Apply one mutation to `text`. Indexes are taken modulo the length; invalid
/// UTF-8 is replaced lossily.
pub fn apply_text_mutation(text: String, mutation: &TextMutation) -> String {
    match mutation {
        TextMutation::Flip(at, byte) => {
            let mut bytes = text.into_bytes();
            if !bytes.is_empty() {
                let index = at % bytes.len();
                bytes[index] ^= byte;
            }
            String::from_utf8_lossy(&bytes).into_owned()
        }
        TextMutation::Truncate(at) => {
            let bytes = text.into_bytes();
            let cut = at % (bytes.len() + 1);
            String::from_utf8_lossy(&bytes[..cut]).into_owned()
        }
        TextMutation::Insert(at, token) => {
            let mut bytes = text.into_bytes();
            let index = at % (bytes.len() + 1);
            bytes.splice(index..index, token.bytes());
            String::from_utf8_lossy(&bytes).into_owned()
        }
        TextMutation::DuplicateLine(at) => {
            let mut lines: Vec<&str> = text.lines().collect();
            if lines.is_empty() {
                return text;
            }
            let index = at % lines.len();
            let duplicate = lines[index];
            lines.insert(index, duplicate);
            let mut out = lines.join("\n");
            out.push('\n');
            out
        }
        TextMutation::DeleteLine(at) => {
            let mut lines: Vec<&str> = text.lines().collect();
            if lines.is_empty() {
                return text;
            }
            let index = at % lines.len();
            lines.remove(index);
            lines.join("\n")
        }
        TextMutation::Separator(at, separator) => {
            let separators = text
                .chars()
                .filter(|ch| matches!(ch, ',' | ';' | '\t' | ' '))
                .count();
            if separators == 0 {
                return text;
            }
            let target = at % separators;
            let mut result = String::with_capacity(text.len() + separator.len());
            let mut ordinal = 0;
            for ch in text.chars() {
                if matches!(ch, ',' | ';' | '\t' | ' ') {
                    if ordinal == target {
                        result.push_str(separator);
                    } else {
                        result.push(ch);
                    }
                    ordinal += 1;
                } else {
                    result.push(ch);
                }
            }
            result
        }
    }
}
