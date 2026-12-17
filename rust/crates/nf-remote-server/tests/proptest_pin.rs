//! Property tests for the certificate-pin parser (untrusted pairing input).

use nf_remote_server::parse_pin;
use proptest::prelude::*;

fn env_cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn mutated_pin(seed: String) -> impl Strategy<Value = String> {
    (
        any::<usize>(),
        any::<u8>(),
        any::<usize>(),
        prop::sample::select(vec![
            "", "sha256:", "\n", "G", "0", "\u{00e9}", "\0", " ", "xxxx",
        ]),
    )
        .prop_map(move |(flip_at, byte, insert_at, token)| {
            let mut bytes = seed.as_bytes().to_vec();
            if !bytes.is_empty() {
                let index = flip_at % bytes.len();
                bytes[index] ^= byte;
            }
            let index = insert_at % (bytes.len() + 1);
            bytes.splice(index..index, token.bytes());
            String::from_utf8_lossy(&bytes).into_owned()
        })
}

const VALID_PIN: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

proptest! {
    #![proptest_config(ProptestConfig { cases: env_cases(64), ..ProptestConfig::default() })]

    #[test]
    fn parse_pin_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let text = String::from_utf8_lossy(&bytes);
        let _ = parse_pin(&text);
    }

    #[test]
    fn parse_pin_never_panics_on_mutated_pin(text in mutated_pin(VALID_PIN.to_string())) {
        let _ = parse_pin(&text);
    }
}
