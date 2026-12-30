//! Small helpers to find things in text, one character at a time.

/// Where the characters from `i` that are `ok` end.
pub fn skip(t: &[char], i: usize, ok: impl Fn(char) -> bool) -> usize {
    t[i..].iter().position(|c| !ok(*c)).map_or(t.len(), |n| i + n)
}

pub fn digits(t: &[char], i: usize) -> usize {
    skip(t, i, |c| c.is_ascii_digit())
}

/// A word begins or ends here.
pub fn edge(t: &[char], i: usize) -> bool {
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_');
    word(i.checked_sub(1).and_then(|i| t.get(i))) != word(t.get(i))
}

/// Where `word` ends, if it's at `i`.
pub fn word_at(t: &[char], i: usize, word: &str) -> Option<usize> {
    let end = i + word.len();
    (end <= t.len() && t[i..end].iter().copied().eq(word.chars())).then_some(end)
}

pub fn is_dash(c: char) -> bool {
    matches!(c, '-' | '\u{2013}' | '\u{2014}')
}

/// Single spaces, and none around it.
pub fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text for a part of a web address: "one two" is "one%20two".
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b.into());
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// Text from a web address: "one%20two" is "one two".
pub fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 2;
            }
            (b'+', _) => out.push(b' '),
            (b, _) => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_addresses() {
        assert_eq!(encode("OP1v2-NCBD1080"), "OP1v2-NCBD1080");
        assert_eq!(encode("a b/\u{e9}?"), "a%20b%2F%C3%A9%3F");
        assert_eq!(decode(&encode("a b/\u{e9}?+%")), "a b/\u{e9}?+%");
    }
}
