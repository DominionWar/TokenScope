//! Unicode measurements and Arabic clean-up.

use serde::Serialize;
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

/// Sizes of a text in the units people confuse with tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Measure {
    pub bytes: usize,
    pub characters: usize,
    /// What a reader sees as one character, such as a letter with its marks or a whole emoji.
    pub graphemes: usize,
    pub words: usize,
    pub lines: usize,
}

pub fn measure(text: &str) -> Measure {
    Measure {
        bytes: text.len(),
        characters: text.chars().count(),
        graphemes: text.graphemes(true).count(),
        words: text.unicode_words().count(),
        lines: text.lines().count(),
    }
}

/// Script of the first letter, or a general class for text without letters.
pub fn script(text: &str) -> &'static str {
    if text.contains(char::REPLACEMENT_CHARACTER) {
        return "Part of a character";
    }
    let known = text.chars().map(|c| c.script()).find(|s| !matches!(s, Script::Common | Script::Inherited | Script::Unknown));
    match known {
        Some(script) => script.full_name(),
        None if text.chars().any(char::is_numeric) => "Digits",
        None if text.chars().all(char::is_whitespace) => "Spaces",
        None => "Symbols",
    }
}

/// Short vowels, tanween, shadda, sukun, the dagger alef and Quranic annotation signs.
pub const fn is_arabic_mark(c: char) -> bool {
    matches!(c, '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{06D6}'..='\u{06DC}'
        | '\u{06DF}'..='\u{06E4}' | '\u{06E7}' | '\u{06E8}' | '\u{06EA}'..='\u{06ED}')
}

pub const TATWEEL: char = '\u{0640}';

/// Which optional Arabic characters to remove. Letters are never changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArabicCleanup {
    pub marks: bool,
    pub tatweel: bool,
}

pub fn clean_arabic(text: &str, cleanup: ArabicCleanup) -> String {
    text.chars().filter(|&c| !(cleanup.marks && is_arabic_mark(c) || cleanup.tatweel && c == TATWEEL)).collect()
}

/// Make control characters visible, so that file content cannot steer the terminal.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' => '⏎',
            '\t' => '→',
            '\0'..='\u{1f}' => char::from_u32(0x2400 + u32::from(c)).unwrap_or('�'),
            '\u{7f}'..='\u{9f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '�',
            _ => c,
        })
        .collect()
}
