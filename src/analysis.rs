//! Counts, comparisons, distributions and batches.

use std::collections::HashMap;

use anyhow::Result;
use rayon::prelude::*;
use serde::Serialize;

use crate::text::{ArabicCleanup, Measure, clean_arabic, is_arabic_mark, script};
use crate::tokenizer::Tokenizer;

#[derive(Debug, Clone, Serialize)]
pub struct Count {
    pub tokenizer: String,
    pub tokens: usize,
    pub characters_per_token: Option<f64>,
    pub tokens_per_word: Option<f64>,
}

fn ratio(top: usize, bottom: usize) -> Option<f64> {
    (bottom > 0).then_some(top as f64 / bottom as f64)
}

pub fn count(tokenizer: &Tokenizer, text: &str, size: Measure) -> Result<Count> {
    let tokens = tokenizer.count(text)?;
    Ok(Count {
        tokenizer: tokenizer.name.clone(),
        tokens,
        characters_per_token: ratio(size.characters, tokens),
        tokens_per_word: ratio(tokens, size.words),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Group {
    pub name: String,
    pub tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct Distribution {
    pub tokenizer: String,
    pub tokens: usize,
    pub distinct: usize,
    /// Tokens by length in characters: 1, 2, ... with everything from 12 upwards in the last entry.
    pub lengths: Vec<usize>,
    pub scripts: Vec<Group>,
    pub most_common: Vec<Group>,
}

pub const LONGEST: usize = 12;

pub fn distribution(tokenizer: &Tokenizer, text: &str, top: usize) -> Result<Distribution> {
    let pieces = tokenizer.pieces(text)?;
    let mut lengths = vec![0; LONGEST];
    let mut scripts: HashMap<&str, usize> = HashMap::new();
    let mut frequency: HashMap<u32, (usize, &str)> = HashMap::new();
    for piece in &pieces {
        lengths[piece.text.chars().count().clamp(1, LONGEST) - 1] += 1;
        *scripts.entry(script(&piece.text)).or_default() += 1;
        frequency.entry(piece.id).or_insert((0, &piece.text)).0 += 1;
    }
    let distinct = frequency.len();
    let groups = |items: Vec<(String, usize)>| {
        let mut groups: Vec<Group> = items.into_iter().map(|(name, tokens)| Group { name, tokens }).collect();
        groups.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.name.cmp(&b.name)));
        groups
    };
    let mut most_common = groups(frequency.into_values().map(|(n, text)| (text.to_owned(), n)).collect());
    most_common.truncate(top);
    Ok(Distribution {
        tokenizer: tokenizer.name.clone(),
        tokens: pieces.len(),
        distinct,
        lengths,
        scripts: groups(scripts.into_iter().map(|(name, n)| (name.to_owned(), n)).collect()),
        most_common,
    })
}

/// What optional Arabic characters cost.
#[derive(Debug, Serialize)]
pub struct ArabicCost {
    pub tokenizer: String,
    pub tokens: usize,
    pub without_marks: usize,
    pub without_tatweel: usize,
    pub without_both: usize,
}

pub fn arabic_marks(text: &str) -> usize {
    text.chars().filter(|&c| is_arabic_mark(c)).count()
}

pub fn arabic_cost(tokenizer: &Tokenizer, text: &str) -> Result<ArabicCost> {
    let cleaned = |marks, tatweel| tokenizer.count(&clean_arabic(text, ArabicCleanup { marks, tatweel }));
    Ok(ArabicCost {
        tokenizer: tokenizer.name.clone(),
        tokens: tokenizer.count(text)?,
        without_marks: cleaned(true, false)?,
        without_tatweel: cleaned(false, true)?,
        without_both: cleaned(true, true)?,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub name: String,
    pub tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct Batch {
    pub tokenizer: String,
    pub items: usize,
    pub tokens: usize,
    pub smallest: usize,
    pub median: usize,
    pub percentile_95: usize,
    pub largest: usize,
    pub limit: Option<usize>,
    pub over_limit: Vec<Item>,
    pub counts: Vec<Item>,
}

/// Count many texts on all processor cores. The order of `texts` is kept.
pub fn batch(tokenizer: &Tokenizer, texts: &[(String, String)], limit: Option<usize>) -> Result<Batch> {
    let counts =
        texts.par_iter().map(|(name, text)| Ok(Item { name: name.clone(), tokens: tokenizer.count(text)? })).collect::<Result<Vec<_>>>()?;
    let mut sorted: Vec<usize> = counts.iter().map(|item| item.tokens).collect();
    sorted.sort_unstable();
    let rank = |percent: usize| sorted.get((sorted.len() * percent).div_ceil(100).saturating_sub(1)).copied().unwrap_or(0);
    let over_limit = counts.iter().filter(|item| limit.is_some_and(|max| item.tokens > max)).cloned().collect();
    Ok(Batch {
        tokenizer: tokenizer.name.clone(),
        items: counts.len(),
        tokens: sorted.iter().sum(),
        smallest: sorted.first().copied().unwrap_or(0),
        median: rank(50),
        percentile_95: rank(95),
        largest: sorted.last().copied().unwrap_or(0),
        limit,
        over_limit,
        counts,
    })
}
