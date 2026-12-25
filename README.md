<p align="center"><img src="assets/banner.svg" alt="TokenScope" width="100%"></p>

[![CI](https://github.com/DominionWar/TokenScope/actions/workflows/ci.yml/badge.svg)](https://github.com/DominionWar/TokenScope/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-9a6a00)](LICENSE)

**TokenScope** counts tokens offline and shows how a text is split. It compares tokenizers, plans context windows, processes folders in parallel, and measures what Arabic diacritics really cost.

## Overview

Model limits and prices are set in tokens, and tokens are neither words nor characters. The same sentence can need twice as many of them
in another tokenizer, and far more in Arabic than in English.

TokenScope is one program without a runtime or a network connection. It contains the four public OpenAI vocabularies and opens any
`tokenizer.json` file.

## Features

- **Counting** in tokens, words, characters, graphemes and bytes.
- **Comparison** of any number of tokenizers.
- **Local tokenizers** in the Hugging Face `tokenizer.json` format: BPE, Unigram and WordPiece. Truncation stored in the file is ignored, so
  the count is always complete.
- **Context budget** for the parts of a prompt, and **splitting** at paragraph, line or word ends with a guaranteed token limit.
- **Arabic**: the cost of diacritics and tatweel, without touching letters.
- **Batches** of files, folders or JSON Lines records on all processor cores.
- **Distribution** by token length, script and frequency.
- **Interactive view**, benchmarks and JSON output for every analysis.

## Architecture

```mermaid
flowchart LR
  V[Built-in vocabularies] --> T[tokenizer]
  J[tokenizer.json] --> T
  T --> A[analysis<br>counts, distribution, batch]
  T --> C[context<br>budget, split]
  U[text<br>Unicode, Arabic] --> A
  A --> P[command line<br>tables, JSON]
  C --> P
  A --> E[explore<br>interactive view]
```

The analysis is a library (`tokenscope`) without output of its own; the program in `main.rs` formats the results.

## Installation

Rust 1.101 or later, the version it was tested with:

```
cargo install --git https://github.com/DominionWar/TokenScope --locked
```

## Quick start

```
tokenscope compare --text "Tokens are not words."
tokenscope explore notes.txt
```

## CLI commands

| Command | Purpose |
| --- | --- |
| `tokenscope count` | Count one text |
| `tokenscope compare` | Compare tokenizers |
| `tokenscope inspect` | List every token and its id |
| `tokenscope distribution` | Lengths, scripts and frequent tokens |
| `tokenscope arabic` | Cost of diacritics and tatweel |
| `tokenscope split` | Cut a text into chunks; `--max`, `--overlap`, `--out` |
| `tokenscope budget` | Check whether the parts of a prompt fit together |
| `tokenscope batch` | Count many files or records; `--limit` |
| `tokenscope bench` | Measure speed on your own text |
| `tokenscope explore` | Interactive view |
| `tokenscope tokenizers` | List built-in tokenizers |

Commands read a file, `--text` or standard input. Exit codes: `0` success, `1` a limit was exceeded, `2` an error.

## Usage examples

A fully vowelled Arabic greeting:

```
$ tokenscope arabic --text "السَّلَامُ عَلَيْكُمْ وَرَحْمَةُ اللهِ وَبَرَكَاتُهُ، أهـــلًا بكم"
22 diacritics, 3 tatweel

Tokenizer    Tokens  No diacritics  No tatweel  Neither  Saved
o200k_base       37             12          34       10  73.0%
cl100k_base      60             35          54       29  51.7%
p50k_base        76             47          70       41  46.1%
r50k_base        76             47          70       41  46.1%
```

Diacritics can carry meaning, so decide per task whether removing them is acceptable.

Plan a prompt:

```
tokenscope budget --window 128000 --reserve 4000 --part system=system.txt --part manual=manual.txt
```

Split a long text for retrieval, with 50 tokens of overlap, using the tokenizer of a downloaded model:

```
tokenscope split book.txt -t models/my-model --max 512 --overlap 50 --out chunks
```

Find training records that are too long:

```
tokenscope batch data.jsonl --field text --limit 2048 --json
```

## Configuration

There is no configuration file and no environment variable. Choose a tokenizer with `-t`:

| Value | Meaning |
| --- | --- |
| `o200k_base` (default), `cl100k_base`, `p50k_base`, `r50k_base` | Built-in vocabulary |
| `path/to/tokenizer.json` | Hugging Face tokenizer file |
| `path/to/model` | Folder that contains a `tokenizer.json` |

## Screenshots

`tokenscope explore` splits the text while you type. Each colour block is one token.

![Interactive view](assets/explore.png)

## Benchmarks

`cargo bench` on a desktop computer, one thread, repeated short sentences:

| Tokenizer | English | Arabic |
| --- | ---: | ---: |
| `o200k_base` | 35.4 MiB/s | 22.1 MiB/s |
| `cl100k_base` | 17.0 MiB/s | 13.0 MiB/s |
| `p50k_base` | 21.2 MiB/s | 16.7 MiB/s |
| `r50k_base` | 20.4 MiB/s | 15.3 MiB/s |

Repeated text is favourable for a tokenizer. Run `tokenscope bench FILE` to measure your own.

## Testing

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Token ids are compared with published examples and with ids produced by the reference Python library. Other tests check that chunks cover
the text without exceeding the limit, drive the interactive view, and run the finished program.

## Security considerations

- TokenScope never connects to a network and contains no `unsafe` code of its own.
- Control characters and text-direction overrides are made visible before printing, so a file cannot steer your terminal.
- `split --out` creates a new folder and refuses an existing one. No other command writes files.

## Limitations

- Counts are for the text alone. Chat services add a few tokens per message for roles and formatting.
- Claude and Gemini models use tokenizers that are not published as files; use their own counting services.
- Files are read into memory as a whole.
- Many terminals do not support right-to-left text, so Arabic can look reordered in `explore`. `inspect` lists one token per line. Counts are
  not affected.

## Roadmap

- Chat templates, to count role and formatting tokens.
- Prebuilt programs for the common platforms.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). The vocabularies come from the MIT-licensed [tiktoken-rs](https://github.com/zurawiki/tiktoken-rs) package.
