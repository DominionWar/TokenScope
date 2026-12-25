//! Fitting text into a context window.

use anyhow::{Result, bail};
use serde::Serialize;

use crate::tokenizer::Tokenizer;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    pub name: String,
    pub tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct Budget {
    pub tokenizer: String,
    pub window: usize,
    pub reserved_for_answer: usize,
    pub parts: Vec<Part>,
    pub used: usize,
    /// Negative when the parts do not fit.
    pub remaining: i64,
}

pub fn budget(tokenizer: &Tokenizer, window: usize, reserve: usize, parts: &[(String, String)]) -> Result<Budget> {
    if reserve >= window {
        bail!("the reserve for the answer ({reserve}) must be smaller than the window ({window})");
    }
    let parts =
        parts.iter().map(|(name, text)| Ok(Part { name: name.clone(), tokens: tokenizer.count(text)? })).collect::<Result<Vec<_>>>()?;
    let used = parts.iter().map(|part| part.tokens).sum();
    let remaining = i64::try_from(window - reserve)? - i64::try_from(used)?;
    Ok(Budget { tokenizer: tokenizer.name.clone(), window, reserved_for_answer: reserve, parts, used, remaining })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chunk {
    /// Byte offsets into the text.
    pub start: usize,
    pub end: usize,
    pub tokens: usize,
}

/// Places where the text may be cut, best first: paragraphs, lines, words, then any character.
fn boundaries(text: &str, level: usize) -> Vec<usize> {
    let mut found: Vec<usize> = match level {
        0 => text.match_indices("\n\n").map(|(i, m)| i + m.len()).collect(),
        1 => text.match_indices('\n').map(|(i, _)| i + 1).collect(),
        2 => text.char_indices().filter(|(_, c)| c.is_whitespace()).map(|(i, c)| i + c.len_utf8()).collect(),
        _ => text.char_indices().map(|(i, _)| i).skip(1).collect(),
    };
    found.push(text.len());
    found.dedup();
    found
}

/// Longest prefix that ends at one of `cuts` and has at most `max` tokens. Token counts grow almost steadily with the
/// prefix, so a binary search finds the place and the exact count of the result is checked.
fn longest(tokenizer: &Tokenizer, text: &str, cuts: &[usize], max: usize) -> Result<Option<(usize, usize)>> {
    // A token is at least one byte, and rarely more than a few dozen; this keeps the first probes small.
    let far = cuts.partition_point(|&cut| cut <= max.saturating_mul(32));
    let (mut low, mut high, mut best) = (0, far.max(1).min(cuts.len()), None);
    while low < high {
        let middle = usize::midpoint(low, high);
        let tokens = tokenizer.count(&text[..cuts[middle]])?;
        if tokens <= max {
            best = Some((cuts[middle], tokens));
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    Ok(best)
}

/// Split `text` into chunks of at most `max` tokens. Each chunk repeats up to `overlap` tokens of the one before.
pub fn split(tokenizer: &Tokenizer, text: &str, max: usize, overlap: usize) -> Result<Vec<Chunk>> {
    if max == 0 || overlap >= max {
        bail!("the overlap ({overlap}) must be smaller than the chunk size ({max})");
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let rest = &text[start..];
        let mut found = None;
        for level in 0..4 {
            found = longest(tokenizer, rest, &boundaries(rest, level), max)?;
            // A paragraph break near the beginning would waste most of the window.
            if found.is_some_and(|(_, tokens)| tokens * 2 >= max || level == 3) || found.is_some_and(|(end, _)| end == rest.len()) {
                break;
            }
        }
        let Some((length, tokens)) = found else {
            bail!("a single character needs more than {max} tokens");
        };
        let end = start + length;
        chunks.push(Chunk { start, end, tokens });
        if end == text.len() {
            break;
        }
        start = if overlap == 0 { end } else { overlap_start(tokenizer, text, start, end, overlap)? };
    }
    Ok(chunks)
}

/// Earliest word start in the chunk whose tail has at most `overlap` tokens.
fn overlap_start(tokenizer: &Tokenizer, text: &str, start: usize, end: usize, overlap: usize) -> Result<usize> {
    let words: Vec<usize> = boundaries(&text[start..end], 2).into_iter().map(|cut| start + cut).collect();
    let (mut low, mut high) = (0, words.len() - 1);
    while low < high {
        let middle = usize::midpoint(low, high);
        if tokenizer.count(&text[words[middle]..end])? <= overlap {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Ok(words[low])
}
