//! Index parsing and ranking. Matching ignores case and accents.
use serde::{Deserialize, Serialize};

/// One headphone in a source index.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Hit {
    pub name: String,
    pub url: String,
}

const MAX_HITS: usize = 50;

/// Lower case, with common accented Latin letters folded to plain ones.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars().flat_map(char::to_lowercase) {
        match ch {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => out.push('a'),
            'æ' => out.push_str("ae"),
            'ç' | 'ć' | 'č' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'ī' => out.push('i'),
            'ñ' | 'ń' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => out.push('o'),
            'ß' => out.push_str("ss"),
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            other => out.push(other),
        }
    }
    out
}

/// Hits whose name holds every word of `query`, best first. Ties keep the
/// shorter name first, then the name's order.
pub fn rank(hits: &[Hit], query: &str) -> Vec<Hit> {
    let query = fold(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<((u8, usize, usize), &Hit)> = hits
        .iter()
        .filter_map(|hit| {
            let name = fold(&hit.name);
            if !words.iter().all(|word| name.contains(word)) {
                return None;
            }
            let tier = if name.starts_with(&query) {
                0
            } else if words.iter().all(|word| word_starts(&name, word)) {
                1
            } else {
                2
            };
            let position = name.find(words[0]).unwrap_or(0);
            Some(((tier, position, name.len()), hit))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored
        .into_iter()
        .take(MAX_HITS)
        .map(|(_, hit)| hit.clone())
        .collect()
}

fn word_starts(name: &str, word: &str) -> bool {
    name.split(|ch: char| !ch.is_alphanumeric())
        .any(|part| part.starts_with(word))
}

/// Parse a source index. A broken index is an error, never an empty list.
pub fn parse_index(text: &str) -> Result<Vec<Hit>, String> {
    serde_json::from_str(text).map_err(|error| format!("the index is not valid: {error}"))
}
