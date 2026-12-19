//! Shared property-test mutation strategies for the plugin JSON parsers.

use nf_test_support::{apply_text_mutation, TextMutation};
use proptest::prelude::*;

const INSERT_TOKENS: &[&str] = &[
    "NaN",
    "inf",
    "-inf",
    "1e309",
    "999999999999",
    "\n",
    " ",
    ",",
    ";",
    "[",
    "\"",
    "null",
    "\\u0000",
];

pub(crate) fn text_mutation() -> impl Strategy<Value = TextMutation> {
    nf_test_support::text_mutation(INSERT_TOKENS)
}

pub(crate) fn mutated_text(sample: impl Into<String>) -> impl Strategy<Value = String> {
    let sample = sample.into();
    prop::collection::vec(text_mutation(), 0..=4).prop_map(move |mutations| {
        mutations.iter().fold(sample.clone(), |text, mutation| {
            apply_text_mutation(text, mutation)
        })
    })
}
