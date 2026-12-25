//! Library behaviour, checked against published token ids and the reference Python implementation.

use tokenscope::analysis::{arabic_cost, batch, distribution};
use tokenscope::context::{budget, split};
use tokenscope::text::{ArabicCleanup, clean_arabic, measure, printable, script};
use tokenscope::tokenizer::{BUILT_IN, Tokenizer};

const BPE: &str = "tests/data/books-bpe.json";
const UNIGRAM: &str = "tests/data/unigram.json";
const MIXED: &str = "Tokens \u{645}\u{64e}\u{631}\u{652}\u{62d}\u{64e}\u{628}\u{64b}\u{627} \u{1f469}\u{200d}\u{1f467} 123\n\nSecond paragraph, with more words in it.\n";

fn load(name: &str) -> Tokenizer {
    Tokenizer::load(name).unwrap()
}

#[test]
fn built_in_ids_match_published_examples() {
    assert_eq!(load("cl100k_base").encode("tiktoken is great!").unwrap(), [83, 1609, 5963, 374, 2294, 0]);
    assert_eq!(load("cl100k_base").encode("hello world").unwrap(), [15339, 1917]);
    assert_eq!(load("o200k_base").encode("hello world").unwrap(), [24912, 2375]);
    assert_eq!(load("r50k_base").encode("hello world").unwrap(), [31373, 995]);
}

#[test]
fn local_files_match_the_python_reference() {
    let reference: serde_json::Value = serde_json::from_str(include_str!("data/reference.json")).unwrap();
    for (key, file) in [("bpe", BPE), ("unigram", UNIGRAM)] {
        let tokenizer = load(file);
        for case in reference[key].as_array().unwrap() {
            let text = case[0].as_str().unwrap();
            let expected: Vec<u32> = case[1].as_array().unwrap().iter().map(|id| u32::try_from(id.as_u64().unwrap()).unwrap()).collect();
            assert_eq!(tokenizer.encode(text).unwrap(), expected, "{file}: {text:?}");
        }
    }
}

#[test]
fn stored_truncation_and_padding_do_not_change_the_count() {
    let mut json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(BPE).unwrap()).unwrap();
    json["truncation"] = serde_json::json!({ "direction": "Right", "max_length": 2, "strategy": "LongestFirst", "stride": 0 });
    json["padding"] = serde_json::json!({ "strategy": { "Fixed": 64 }, "direction": "Right", "pad_to_multiple_of": null, "pad_id": 0, "pad_type_id": 0, "pad_token": "x" });
    let folder = tempfile::tempdir().unwrap();
    let model = folder.path().join("my-model");
    std::fs::create_dir(&model).unwrap();
    std::fs::write(model.join("tokenizer.json"), json.to_string()).unwrap();
    let limited = load(model.to_str().unwrap());
    assert_eq!(limited.name, "my-model");
    assert_eq!(
        limited.count("It was a dark night, and the old house").unwrap(),
        load(BPE).count("It was a dark night, and the old house").unwrap()
    );
}

#[test]
fn pieces_show_the_original_text() {
    for name in BUILT_IN.iter().map(|(name, _)| *name).chain([BPE]) {
        let text = "One two\nthree, four.";
        let joined: String = load(name).pieces(text).unwrap().into_iter().map(|piece| piece.text).collect();
        assert_eq!(joined, text, "{name}");
    }
    let joined: String = load(UNIGRAM).pieces("the sea").unwrap().into_iter().map(|piece| piece.text).collect();
    assert_eq!(joined, " the sea");
}

#[test]
fn text_that_looks_like_a_special_token_is_ordinary_text() {
    assert!(load("cl100k_base").count("<|endoftext|>").unwrap() > 1);
}

#[test]
fn unusable_tokenizers_are_reported() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("tokenizer.json");
    std::fs::write(&file, "{\"model\": 1}").unwrap();
    for name in ["no-such-name", file.to_str().unwrap(), folder.path().join("missing").to_str().unwrap()] {
        assert!(Tokenizer::load(name).is_err(), "{name}");
    }
}

#[test]
fn unicode_is_measured_in_every_unit() {
    let size = measure("e\u{301} \u{1f469}\u{200d}\u{1f467}\nok");
    assert_eq!((size.bytes, size.characters, size.graphemes, size.words, size.lines), (18, 9, 6, 2, 2));
    assert_eq!(measure(""), tokenscope::text::Measure::default());
    let names: Vec<_> = [" the", "\u{645}\u{631}", "12", "  ", "!?", "\u{fffd}", "\u{3042}"].iter().map(|t| script(t)).collect();
    assert_eq!(names, ["Latin", "Arabic", "Digits", "Spaces", "Symbols", "Part of a character", "Hiragana"]);
}

#[test]
fn arabic_cleanup_removes_only_optional_characters() {
    let text = "\u{627}\u{644}\u{633}\u{651}\u{644}\u{627}\u{645}\u{64f} \u{639}\u{640}\u{640}\u{644}\u{64a}\u{643}\u{645} abc";
    let both = clean_arabic(text, ArabicCleanup { marks: true, tatweel: true });
    assert_eq!(both, "\u{627}\u{644}\u{633}\u{644}\u{627}\u{645} \u{639}\u{644}\u{64a}\u{643}\u{645} abc");
    // Hamza and madda letters carry meaning and stay.
    let letters = "\u{622}\u{623}\u{624}\u{625}\u{626}\u{629}\u{649}";
    assert_eq!(clean_arabic(letters, ArabicCleanup { marks: true, tatweel: true }), letters);
    for (name, _) in BUILT_IN {
        let cost = arabic_cost(&load(name), text).unwrap();
        assert!(cost.without_both < cost.tokens, "{name}");
    }
}

#[test]
fn distribution_adds_up() {
    let d = distribution(&load("o200k_base"), MIXED, 3).unwrap();
    assert_eq!(d.lengths.iter().sum::<usize>(), d.tokens);
    assert_eq!(d.scripts.iter().map(|g| g.tokens).sum::<usize>(), d.tokens);
    assert_eq!(d.most_common.len(), 3);
    assert!(d.most_common.windows(2).all(|w| w[0].tokens >= w[1].tokens));
    assert_eq!(distribution(&load("o200k_base"), "", 3).unwrap().tokens, 0);
}

#[test]
fn chunks_cover_the_text_and_respect_the_limit() {
    let text = MIXED.repeat(12) + &"\u{628}".repeat(300) + &"x".repeat(500);
    for name in ["o200k_base", BPE] {
        let tokenizer = load(name);
        for (max, overlap) in [(8, 0), (40, 0), (40, 10), (100_000, 5)] {
            let chunks = split(&tokenizer, &text, max, overlap).unwrap();
            assert_eq!((chunks[0].start, chunks.last().unwrap().end), (0, text.len()));
            for chunk in &chunks {
                assert_eq!(tokenizer.count(&text[chunk.start..chunk.end]).unwrap(), chunk.tokens);
                assert!(chunk.tokens <= max && chunk.start < chunk.end);
            }
            for pair in chunks.windows(2) {
                assert!(pair[1].start <= pair[0].end && pair[1].start > pair[0].start && pair[1].end > pair[0].end);
                assert!(tokenizer.count(&text[pair[1].start..pair[0].end]).unwrap() <= overlap);
            }
        }
    }
    assert!(split(&load("o200k_base"), "text", 10, 10).is_err());
    assert!(split(&load("o200k_base"), "text", 0, 0).is_err());
    assert!(split(&load("r50k_base"), "\u{1f469}", 1, 0).is_err());
    assert_eq!(split(&load("o200k_base"), "", 5, 0).unwrap(), []);
}

#[test]
fn chunks_prefer_paragraph_ends() {
    let text = "First paragraph with several words.\n\nSecond paragraph with several words.\n\nThird one.";
    let chunks = split(&load("o200k_base"), text, 10, 0).unwrap();
    assert!(text[..chunks[0].end].ends_with("\n\n"));
}

#[test]
fn budget_reports_what_is_left() {
    let tokenizer = load("cl100k_base");
    let parts = [("system".to_owned(), "hello world".to_owned()), ("user".to_owned(), "tiktoken is great!".to_owned())];
    let fits = budget(&tokenizer, 20, 10, &parts).unwrap();
    assert_eq!((fits.used, fits.remaining), (8, 2));
    assert_eq!(budget(&tokenizer, 12, 10, &parts).unwrap().remaining, -6);
    assert!(budget(&tokenizer, 10, 10, &parts).is_err());
}

#[test]
fn batch_keeps_order_and_finds_long_items() {
    let texts: Vec<_> = (1..=100).map(|n| (n.to_string(), "word ".repeat(n))).collect();
    let result = batch(&load("cl100k_base"), &texts, Some(98)).unwrap();
    let expected: Vec<usize> = texts.iter().map(|(_, text)| load("cl100k_base").count(text).unwrap()).collect();
    assert_eq!(result.counts.iter().map(|item| item.tokens).collect::<Vec<_>>(), expected);
    assert_eq!((result.items, result.largest, result.median), (100, expected[99], expected[49]));
    assert!(result.over_limit.iter().all(|item| item.tokens > 98) && !result.over_limit.is_empty());
}

#[test]
fn terminal_output_has_no_control_characters() {
    assert_eq!(printable("a\u{1b}[31m\n\u{202e}"), "a\u{241b}[31m⏎\u{fffd}");
}
