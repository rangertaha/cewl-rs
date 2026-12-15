use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone)]
pub struct WordOptions {
    pub min_len: usize,
    pub max_len: Option<usize>,
    pub lowercase: bool,
    pub with_numbers: bool,
    /// ä, ö, ü and ß become ae, oe, ue and ss (CeWL's --convert-umlauts).
    pub convert_umlauts: bool,
}

impl Default for WordOptions {
    fn default() -> Self {
        Self {
            min_len: 3,
            max_len: None,
            lowercase: false,
            with_numbers: false,
            convert_umlauts: false,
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
        // Digits, not number letters like "Ⅻ", which CeWL keeps as letters.
        self.with_numbers || !word.chars().any(|c| c.is_numeric() && !c.is_alphabetic())
    }
}

/// A word: a run of letters (with their combining marks) and digits, as in
/// CeWL, which turns everything else into spaces. So Chinese or Japanese text
/// between spaces and punctuation stays one word, and "don't" is two words,
/// "don" and "t".
static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Alphabetic}\p{M}\p{Nd}]+").expect("word regex is valid"));

/// Splits text into words, like CeWL: runs of letters and digits. Words with
/// digits are dropped unless [`WordOptions::with_numbers`] is set.
pub fn tokenize(text: &str, opts: &WordOptions) -> Vec<String> {
    split(text, opts).filter(|w| opts.keep(w)).collect()
}

fn split<'a>(text: &'a str, opts: &'a WordOptions) -> impl Iterator<Item = String> + 'a {
    WORD.find_iter(text)
        .map(|m| m.as_str())
        .map(|part| {
            // Lowercase and convert first: both can change the length ("İ"
            // becomes "i̇", "ä" "ae"), and the length limits apply to the word
            // that is printed. Lowercasing comes first so that "ẞ" ends up as
            // "ss", as in CeWL.
            // Letter by letter, like Ruby's downcase in CeWL, so a final "Σ"
            // is "σ" rather than "ς".
            let word = if opts.lowercase {
                part.chars().flat_map(char::to_lowercase).collect()
            } else {
                part.to_string()
            };
            if opts.convert_umlauts {
                convert_umlauts(&word)
            } else {
                word
            }
        })
        .filter(|w| !w.is_empty())
}

/// Groups of `size` words that follow each other in `texts`, like CeWL's
/// `-g`. The words are taken in order across all the texts of a page, with
/// the lowercase and number options but without the length limits, so short
/// words like "of" still join a group.
pub fn groups(texts: &[String], size: usize, opts: &WordOptions) -> Vec<String> {
    if size == 0 {
        return Vec::new();
    }
    let any_len = WordOptions {
        min_len: 0,
        max_len: None,
        ..opts.clone()
    };
    let words: Vec<String> = texts
        .iter()
        .flat_map(|t| {
            split(t, &any_len)
                .filter(|w| any_len.keep(w))
                .collect::<Vec<_>>()
        })
        .collect();
    words.windows(size).map(|w| w.join(" ")).collect()
}

/// Replaces ä, ö, ü and ß (and the capitals) with ae, oe, ue and ss.
fn convert_umlauts(word: &str) -> String {
    let mut out = String::with_capacity(word.len() + 4);
    for c in word.chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'Ä' => out.push_str("Ae"),
            'Ö' => out.push_str("Oe"),
            'Ü' => out.push_str("Ue"),
            'ß' => out.push_str("ss"),
            c => out.push(c),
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
    fn convert_umlauts() {
        let o = WordOptions {
            convert_umlauts: true,
            ..opts()
        };
        let words = tokenize("Größe straße für Mädchen Äpfel ÖL Übel café", &o);
        assert_eq!(
            words,
            [
                "Groesse", "strasse", "fuer", "Maedchen", "Aepfel", "OeL", "Uebel", "café"
            ]
        );
        // off by default
        assert_eq!(tokenize("Größe", &opts()), ["Größe"]);
        // with --lowercase too
        let lower = WordOptions {
            lowercase: true,
            ..o.clone()
        };
        assert_eq!(tokenize("ÜBER Öl", &lower), ["ueber", "oel"]);
        // capital sharp s: only lowercasing turns it into ß
        assert_eq!(tokenize("GROẞE", &lower), ["grosse"]);
        assert_eq!(tokenize("GROẞE", &o), ["GROẞE"]);
    }

    #[test]
    fn length_limits_apply_after_converting_umlauts() {
        // as in CeWL: "über" (4) becomes "ueber" (5), "Größe" (5) "Groesse" (7)
        let o = WordOptions {
            convert_umlauts: true,
            min_len: 5,
            max_len: Some(5),
            ..opts()
        };
        assert_eq!(tokenize("über Größe", &o), ["ueber"]);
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
    fn lowercase_letter_by_letter_like_cewl() {
        let o = WordOptions {
            lowercase: true,
            ..opts()
        };
        assert_eq!(
            tokenize("ΟΔΟΣ ΣΊΣΥΦΟΣ Οδός", &o),
            ["οδοσ", "σίσυφοσ", "οδός"]
        );
        assert_eq!(groups(&["ΟΔΟΣ ΣΟΦΟΣ".to_string()], 2, &o), ["οδοσ σοφοσ"]);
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
    fn chinese_and_japanese_runs_are_words() {
        // as in CeWL, a run of letters between spaces and punctuation
        assert_eq!(
            tokenize("欢迎来到我们的网站，产品介绍。日本語のテキスト", &opts()),
            ["欢迎来到我们的网站", "产品介绍", "日本語のテキスト"]
        );
        // "日本" is two characters, kept with -m 2
        let o = WordOptions {
            min_len: 2,
            ..opts()
        };
        assert_eq!(tokenize("日本 中", &o), ["日本"]);
    }

    #[test]
    fn letters_and_digits_only() {
        let o = WordOptions {
            with_numbers: true,
            ..opts()
        };
        // CeWL keeps letters and digits; anything else splits words
        assert_eq!(
            tokenize("abc_def x²yzw ١٢٣ Ⅻth well-known", &o),
            ["abc", "def", "yzw", "١٢٣", "Ⅻth", "well", "known"]
        );
        // number letters aren't digits
        assert_eq!(tokenize("Ⅻth ١٢٣", &opts()), ["Ⅻth"]);
    }

    #[test]
    fn splits_at_apostrophes() {
        // as in CeWL
        let o = WordOptions {
            min_len: 1,
            ..opts()
        };
        assert_eq!(
            tokenize("don't Robin\u{2019}s 'quoted'", &o),
            ["don", "t", "Robin", "s", "quoted"]
        );
        assert_eq!(
            groups(&["it's here".to_string()], 2, &opts()),
            ["it s", "s here"]
        );
    }

    #[test]
    fn groups_of_words_in_order() {
        let texts = ["The Harbor coffee".to_string(), "of the day".to_string()];
        assert_eq!(
            groups(&texts, 2, &opts()),
            [
                "The Harbor",
                "Harbor coffee",
                "coffee of",
                "of the",
                "the day"
            ]
        );
        assert_eq!(
            groups(&texts, 3, &opts())[..2],
            ["The Harbor coffee", "Harbor coffee of"]
        );
        // fewer words than the group size gives no groups
        assert_eq!(groups(&texts, 6, &opts()), ["The Harbor coffee of the day"]);
        assert!(groups(&texts, 7, &opts()).is_empty());
        assert!(groups(&texts, 0, &opts()).is_empty());
    }

    #[test]
    fn groups_use_lowercase_and_number_options() {
        let texts = ["Room 101 is OPEN".to_string()];
        assert_eq!(groups(&texts, 2, &opts()), ["Room is", "is OPEN"]);
        let o = WordOptions {
            lowercase: true,
            with_numbers: true,
            ..opts()
        };
        assert_eq!(groups(&texts, 2, &o), ["room 101", "101 is", "is open"]);
    }

    #[test]
    fn groups_convert_umlauts_too() {
        // CeWL converts the text before it splits it into words and groups
        let texts = ["Grüße aus Köln".to_string()];
        let o = WordOptions {
            convert_umlauts: true,
            ..opts()
        };
        assert_eq!(groups(&texts, 2, &o), ["Gruesse aus", "aus Koeln"]);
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
