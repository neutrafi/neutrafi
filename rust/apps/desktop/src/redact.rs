//! Redaction of paths, account names and email addresses. Shared by the hardware
//! report and the rolling log files, so both follow the same privacy rules.

/// Redacts the home folder, the account name and email addresses.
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
                    .and_then(|path| path.rsplit(['/', '\\']).next())
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            });
        Self { home, user }
    }

    pub fn from_environment() -> Self {
        let var = |key: &str| std::env::var(key).ok().filter(|value| !value.is_empty());
        // Windows sets USERPROFILE and USERNAME; HOME and USER are usually unset there.
        let home = var("HOME").or_else(|| var("USERPROFILE"));
        let user = var("USER").or_else(|| var("USERNAME"));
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

/// Apply every rule a log line needs: paths, account names and emails, then
/// IP addresses and secret values.
pub(crate) fn redact_log_line(redactor: &Redactor, line: &str) -> String {
    redact_secret_values(&redact_ip_addresses(&redactor.apply(line)))
}

/// Replace IPv4 and IPv6 addresses (with an optional `:port`) by `<ip>`.
/// Clock times such as `10:00:00` and versions such as `0.1.0` stay.
pub(crate) fn redact_ip_addresses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    for character in text.chars() {
        if character.is_ascii_hexdigit() || character == '.' || character == ':' {
            token.push(character);
        } else {
            out.push_str(&ip_or_token(&out, &token, Some(character)));
            token.clear();
            out.push(character);
        }
    }
    out.push_str(&ip_or_token(&out, &token, None));
    out
}

/// `before` is the text already written, and `after` is the character that
/// ended the token. A token glued to identifier characters, such as `cafe::api`
/// or `neutrafi::logging`, is a module path and never an address. A trailing
/// full stop is kept outside the match.
fn ip_or_token(before: &str, token: &str, after: Option<char>) -> String {
    let identifier = |c: char| c.is_alphanumeric() || c == '_';
    if before.chars().next_back().is_some_and(identifier) || after.is_some_and(identifier) {
        return token.to_string();
    }
    let core = token.trim_end_matches('.');
    let tail = &token[core.len()..];
    let address = match core.rsplit_once(':') {
        // `1.2.3.4:8080` keeps its port out of the address check.
        Some((host, port)) if host.contains('.') && port.bytes().all(|b| b.is_ascii_digit()) => {
            host
        }
        _ => core,
    };
    if is_ipv4(address) || is_ipv6(address) {
        format!("<ip>{tail}")
    } else {
        token.to_string()
    }
}

fn is_ipv4(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|part| {
            (1..=3).contains(&part.len())
                && part.bytes().all(|b| b.is_ascii_digit())
                && part.parse::<u16>().is_ok_and(|value| value <= 255)
        })
}

fn is_ipv6(text: &str) -> bool {
    let colons = text.bytes().filter(|b| *b == b':').count();
    // At least one hex group must be present, so a bare `::` is not an address.
    // Clock times such as `10:00:00` need a hex letter or `::` to match.
    colons >= 2
        && text.bytes().all(|b| b.is_ascii_hexdigit() || b == b':')
        && text.split(':').any(|group| !group.is_empty())
        && (text.contains("::") || text.bytes().any(|b| b.is_ascii_alphabetic()))
}

/// Keys whose values never reach a log: pairing material and credentials.
const SECRET_KEYS: [&str; 5] = ["pairing_code", "pairing", "token", "secret", "password"];

/// Replace the value after `token=`, `"password": ` and similar with `<redacted>`.
pub(crate) fn redact_secret_values(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut search = 0;
    while search < bytes.len() {
        let mut next: Option<(usize, usize)> = None;
        for key in SECRET_KEYS {
            if let Some(offset) = lower[search..].find(key) {
                let start = search + offset;
                if next.is_none_or(|(best, _)| start < best) {
                    next = Some((start, key.len()));
                }
            }
        }
        let Some((start, key_len)) = next else { break };
        let mut i = start + key_len;
        while i < bytes.len() && matches!(bytes[i], b'"' | b' ') {
            i += 1;
        }
        if i < bytes.len() && matches!(bytes[i], b'=' | b':') {
            i += 1;
            let mut quoted = false;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'"') {
                quoted |= bytes[i] == b'"';
                i += 1;
            }
            let value_start = i;
            while i < bytes.len() && !is_value_end(bytes[i], quoted) {
                i += 1;
            }
            if i > value_start {
                out.push_str(&text[cursor..value_start]);
                out.push_str("<redacted>");
                cursor = i;
            }
        }
        search = i.max(start + key_len);
    }
    out.push_str(&text[cursor..]);
    out
}

/// A quoted value ends at its closing quote, even across spaces.
fn is_value_end(byte: u8, quoted: bool) -> bool {
    if quoted {
        return matches!(byte, b'"' | b'\n' | b'\r');
    }
    matches!(
        byte,
        b' ' | b',' | b'&' | b'"' | b';' | b')' | b']' | b'}' | b'\n' | b'\r' | b'\t'
    )
}

#[cfg(test)]
mod log_redaction_tests {
    use super::*;

    #[test]
    fn a_windows_profile_path_names_the_account() {
        let redactor = Redactor::new(Some(r"C:\Users\Sam"), None);
        assert_eq!(
            redactor.apply(r"C:\Users\Sam\AppData\Local\Neutrafi and sam"),
            r"~\AppData\Local\Neutrafi and <user>"
        );
    }

    #[test]
    fn ip_addresses_are_replaced_and_clock_times_and_versions_kept() {
        let line = "peer 192.168.1.20:8443 and fe80::1 at 10:00:00.123, app 0.1.0";
        assert_eq!(
            redact_ip_addresses(line),
            "peer <ip> and <ip> at 10:00:00.123, app 0.1.0"
        );
    }

    #[test]
    fn module_paths_and_bare_separators_are_not_addresses() {
        let line = "neutrafi::logging nf_devices::coalesce cafe::api :: x::y";
        assert_eq!(redact_ip_addresses(line), line);
        assert_eq!(redact_ip_addresses("addr=fe80::1"), "addr=<ip>");
        assert_eq!(redact_ip_addresses("[2001:db8::1]:8080"), "[<ip>]:8080");
        assert_eq!(redact_ip_addresses("sent to 10.0.0.9."), "sent to <ip>.");
    }

    #[test]
    fn invalid_dotted_numbers_are_not_addresses() {
        assert_eq!(redact_ip_addresses("256.1.1.1 1.2.3"), "256.1.1.1 1.2.3");
    }

    #[test]
    fn secret_values_are_replaced_in_key_value_and_json_forms() {
        assert_eq!(
            redact_secret_values("token=abc123 code ok"),
            "token=<redacted> code ok"
        );
        assert_eq!(
            redact_secret_values(r#"{"pairing_code": "918273", "name": "Desk"}"#),
            r#"{"pairing_code": "<redacted>", "name": "Desk"}"#
        );
        assert_eq!(
            redact_secret_values(r#"auth token="x y" done"#),
            r#"auth token="<redacted>" done"#
        );
    }

    #[test]
    fn full_line_redaction_applies_home_ip_and_secret_rules() {
        let redactor = Redactor::new(Some("/home/sam"), Some("sam"));
        let line = "open /home/sam/a.toml for sam from 10.0.0.9 secret=s3";
        assert_eq!(
            redact_log_line(&redactor, line),
            "open ~/a.toml for <user> from <ip> secret=<redacted>"
        );
    }

    #[test]
    fn redaction_never_splits_multibyte_text() {
        let text = "café token=ümlaut ünï 10.1.1.1";
        let out = redact_secret_values(&redact_ip_addresses(text));
        assert_eq!(out, "café token=<redacted> ünï <ip>");
    }
}
