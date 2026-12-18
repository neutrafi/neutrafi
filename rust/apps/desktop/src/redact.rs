//! Redaction of paths, account names and email addresses. Shared by the hardware
//! report and the rolling log files, so both follow the same privacy rules.

/// Redacts the home folder, the macOS account name and email addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redactor {
    home: Option<String>,
    user: Option<String>,
}

impl Redactor {
    pub fn new(home: Option<&str>, user: Option<&str>) -> Self {
        let home = home
            .map(str::trim)
            .filter(|value| value.len() > 1)
            .map(str::to_string);
        let user = user
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or_else(|| {
                home.as_deref()
                    .and_then(|path| path.rsplit('/').next())
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            });
        Self { home, user }
    }

    pub fn from_environment() -> Self {
        let home = std::env::var("HOME").ok();
        let user = std::env::var("USER").ok();
        Self::new(home.as_deref(), user.as_deref())
    }

    pub fn apply(&self, text: &str) -> String {
        // Emails first: a username inside an address must not split the token.
        let mut out = redact_emails(text);
        if let Some(home) = &self.home {
            out = replace_bounded_ci(&out, home, "~");
        }
        if let Some(user) = &self.user {
            out = replace_bounded_ci(&out, user, "<user>");
        }
        out
    }
}

fn is_word_char(value: char) -> bool {
    value.is_alphanumeric() || matches!(value, '_' | '-' | '.')
}

/// Replace whole-token, ASCII case-insensitive occurrences of `needle`.
pub(crate) fn replace_bounded_ci(text: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let lower = text.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut search = 0;
    while let Some(offset) = lower[search..].find(&needle_lower) {
        let start = search + offset;
        let end = start + needle_lower.len();
        let before_ok = text[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_word_char(c));
        let after_ok = text[end..].chars().next().is_none_or(|c| !is_word_char(c));
        if before_ok && after_ok {
            out.push_str(&text[cursor..start]);
            out.push_str(replacement);
            cursor = end;
        }
        search = end;
    }
    out.push_str(&text[cursor..]);
    out
}

fn redact_token(token: &str) -> String {
    let core = token.trim_matches(|c: char| "<>()[]{},;:\"'`".contains(c));
    if let Some((local, domain)) = core.split_once('@') {
        if !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
        {
            return token.replacen(core, "<email>", 1);
        }
    }
    token.to_string()
}

/// Replace anything shaped like `local@domain.tld` with `<email>`.
pub(crate) fn redact_emails(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    for character in text.chars() {
        if character.is_whitespace() {
            out.push_str(&redact_token(&token));
            token.clear();
            out.push(character);
        } else {
            token.push(character);
        }
    }
    out.push_str(&redact_token(&token));
    out
}
