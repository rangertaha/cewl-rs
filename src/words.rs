use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone)]
pub struct WordOptions {
    pub min_len: usize,
    pub max_len: Option<usize>,
    pub lowercase: bool,
    pub with_numbers: bool,
}

impl Default for WordOptions {
    fn default() -> Self {
        Self {
            min_len: 3,
            max_len: None,
            lowercase: false,
            with_numbers: false,
        }
    }
}

impl WordOptions {
    fn keep(&self, word: &str) -> bool {
        let len = word.chars().count();
        if len < self.min_len || self.max_len.is_some_and(|max| len > max) {
            return false;
        }
        if !word.chars().any(char::is_alphanumeric) {
            return false;
        }
        self.with_numbers || !word.chars().any(char::is_numeric)
    }
}

/// Splits text into words using Unicode word boundaries (UAX #29).
/// Tokens like "example.com" or "3.14" are split further on ASCII punctuation;
/// apostrophes inside a word are kept.
pub fn tokenize(text: &str, opts: &WordOptions) -> Vec<String> {
    let mut out = Vec::new();
    for token in text.unicode_words() {
        for part in token.split(|c: char| c.is_ascii_punctuation() && c != '\'') {
            let part = part.trim_matches(|c| c == '\'' || c == '\u{2019}');
            // Lowercase first: it can change the length ("İ" becomes "i̇"),
            // and the length limits apply to the word that is printed.
            let word = if opts.lowercase {
                part.to_lowercase()
            } else {
                part.to_string()
            };
            if !word.is_empty() && opts.keep(&word) {
                out.push(word);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> WordOptions {
        WordOptions::default()
    }

    #[test]
    fn splits_on_whitespace_and_punctuation() {
        let words = tokenize("Hello, world! Visit example.com today.", &opts());
        assert_eq!(
            words,
            ["Hello", "world", "Visit", "example", "com", "today"]
        );
    }

    #[test]
    fn min_and_max_length() {
        let o = WordOptions {
            min_len: 4,
            max_len: Some(5),
            ..opts()
        };
        assert_eq!(tokenize("a abc abcd abcde abcdef", &o), ["abcd", "abcde"]);
    }

    #[test]
    fn length_counts_chars_not_bytes() {
        let o = WordOptions {
            min_len: 4,
            max_len: Some(4),
            ..opts()
        };
        assert_eq!(tokenize("café naïf über", &o), ["café", "naïf", "über"]);
    }

    #[test]
    fn numbers_dropped_unless_enabled() {
        assert_eq!(tokenize("room101 2024 hello", &opts()), ["hello"]);
        let o = WordOptions {
            with_numbers: true,
            ..opts()
        };
        assert_eq!(
            tokenize("room101 2024 hello", &o),
            ["room101", "2024", "hello"]
        );
    }

    #[test]
    fn lowercase() {
        let o = WordOptions {
            lowercase: true,
            ..opts()
        };
        assert_eq!(
            tokenize("Straße ÉCOLE Rust", &o),
            ["straße", "école", "rust"]
        );
    }

    #[test]
    fn length_limits_apply_to_the_lowercased_word() {
        // "İ" lowercases to "i" plus a combining dot, two chars
        let o = WordOptions {
            min_len: 1,
            max_len: Some(5),
            lowercase: true,
            ..opts()
        };
        assert_eq!(tokenize("İSTAN İZMİR KÖY", &o), ["köy"]);
        let o = WordOptions {
            min_len: 6,
            max_len: None,
            ..o
        };
        assert_eq!(tokenize("İZMİR", &o), ["i\u{307}zmi\u{307}r"]);
    }

    #[test]
    fn needs_a_letter_or_digit() {
        let o = WordOptions {
            min_len: 1,
            ..opts()
        };
        assert!(!o.keep("--"));
        assert!(!o.keep("\u{2019}\u{2019}"));
        assert!(o.keep("a"));
    }

    #[test]
    fn keeps_inner_apostrophes() {
        assert_eq!(tokenize("don't 'quoted'", &opts()), ["don't", "quoted"]);
    }

    #[test]
    fn non_latin_scripts() {
        let words = tokenize("Привет мир, γειά σου κόσμε, हिन्दी भाषा", &opts());
        assert_eq!(
            words,
            ["Привет", "мир", "γειά", "σου", "κόσμε", "हिन्दी", "भाषा"]
        );
    }
}
