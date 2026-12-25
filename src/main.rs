//! Command line interface.

use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use serde::Serialize;
use tokenscope::analysis::{self, Batch};
use tokenscope::text::{measure, printable};
use tokenscope::tokenizer::{BUILT_IN, DEFAULT, Tokenizer};
use tokenscope::{context, explore};

/// Count, compare and explore tokens offline.
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Input {
    /// Text file; standard input when missing or "-"
    file: Option<PathBuf>,
    /// Use this text in place of a file
    #[arg(long, conflicts_with = "file")]
    text: Option<String>,
}

#[derive(Args)]
struct One {
    /// Built-in name, tokenizer.json file or folder
    #[arg(short, long, default_value = DEFAULT)]
    tokenizer: String,
    /// Print JSON
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct Many {
    /// Built-in name, tokenizer.json file or folder; repeat to compare
    #[arg(short, long = "tokenizer", value_name = "TOKENIZER")]
    tokenizers: Vec<String>,
    /// Print JSON
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Count tokens, words, characters and bytes
    Count {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        many: Many,
    },
    /// Compare tokenizers on the same text (all built-in ones by default)
    Compare {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        many: Many,
    },
    /// Show every token of a text
    Inspect {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        one: One,
    },
    /// Token lengths, scripts and the most frequent tokens
    Distribution {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        one: One,
        #[arg(long, default_value_t = 10)]
        top: usize,
    },
    /// What Arabic diacritics and tatweel cost in tokens
    Arabic {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        many: Many,
    },
    /// Split a text into chunks that fit a token limit
    Split {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        one: One,
        /// Largest chunk, in tokens
        #[arg(long)]
        max: usize,
        /// Tokens repeated from the previous chunk
        #[arg(long, default_value_t = 0)]
        overlap: usize,
        /// Write the chunks to this new folder
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Check whether several texts fit a context window together
    Budget {
        /// Part of the prompt; repeat for each part
        #[arg(long = "part", value_name = "NAME=FILE", required = true)]
        parts: Vec<String>,
        /// Context window of the model, in tokens
        #[arg(long)]
        window: usize,
        /// Tokens kept free for the answer
        #[arg(long, default_value_t = 0)]
        reserve: usize,
        #[command(flatten)]
        one: One,
    },
    /// Count many files, or the records of JSON Lines files, in parallel
    Batch {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Read this text field from each line of .jsonl files
        #[arg(long)]
        field: Option<String>,
        /// Report items above this many tokens and exit with 1 if there are any
        #[arg(long)]
        limit: Option<usize>,
        #[command(flatten)]
        one: One,
    },
    /// Measure the speed of tokenizers on a text
    Bench {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        many: Many,
    },
    /// Interactive view of how a text is split
    Explore {
        /// Text file to start with
        file: Option<PathBuf>,
        #[arg(short, long = "tokenizer", value_name = "TOKENIZER")]
        tokenizers: Vec<String>,
    },
    /// List the built-in tokenizers
    Tokenizers,
}

fn read_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    decode(bytes).with_context(|| format!("{} is not UTF-8 text", path.display()))
}

fn decode(bytes: Vec<u8>) -> Result<String> {
    let mut text = String::from_utf8(bytes)?;
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    Ok(text)
}

impl Input {
    fn read(&self) -> Result<String> {
        if let Some(text) = &self.text {
            return Ok(text.clone());
        }
        match &self.file {
            Some(path) if path.as_os_str() != "-" => read_file(path),
            _ => {
                if io::stdin().is_terminal() {
                    bail!("name a file, use --text, or pipe text into the command");
                }
                let mut bytes = Vec::new();
                io::stdin().read_to_end(&mut bytes)?;
                decode(bytes).context("the input is not UTF-8 text")
            }
        }
    }
}

fn load(names: &[String], default: &[&str]) -> Result<Vec<Tokenizer>> {
    if names.is_empty() {
        return default.iter().map(|name| Tokenizer::load(name)).collect();
    }
    names.iter().map(|name| Tokenizer::load(name)).collect()
}

fn built_in() -> Vec<&'static str> {
    BUILT_IN.iter().map(|(name, _)| *name).collect()
}

fn json(value: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string_pretty(value)? + "\n")
}

/// Plain columns: the first is left-aligned, the others right-aligned.
fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |s: &str| unicode_width::UnicodeWidthStr::width(s);
    let widths: Vec<usize> = (0..columns).map(|c| rows.iter().filter_map(|r| r.get(c)).map(|s| width(s)).max().unwrap_or(0)).collect();
    let mut out = String::new();
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(c, cell)| {
                let pad = " ".repeat(widths[c] - width(cell));
                if c == 0 { format!("{cell}{pad}") } else { format!("{pad}{cell}") }
            })
            .collect();
        out += cells.join("  ").trim_end();
        out.push('\n');
    }
    out
}

fn row<const N: usize>(cells: [&str; N]) -> Vec<String> {
    cells.iter().map(|cell| (*cell).to_owned()).collect()
}

/// Thousands separators.
fn group(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn decimal(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_owned(), |v| format!("{v:.2}"))
}

fn share(part: usize, whole: usize) -> String {
    if whole == 0 { "-".to_owned() } else { format!("{:.1}%", 100.0 * part as f64 / whole as f64) }
}

fn cmd_count(input: &Input, many: &Many, default: &[&str]) -> Result<String> {
    let text = input.read()?;
    let size = measure(&text);
    let counts = load(&many.tokenizers, default)?.iter().map(|t| analysis::count(t, &text, size)).collect::<Result<Vec<_>>>()?;
    if many.json {
        return json(&serde_json::json!({ "text": size, "tokenizers": counts }));
    }
    let mut rows = vec![row(["Tokenizer", "Tokens", "Characters/token", "Tokens/word"])];
    for c in &counts {
        rows.push(vec![c.tokenizer.clone(), group(c.tokens), decimal(c.characters_per_token), decimal(c.tokens_per_word)]);
    }
    let sizes = [
        ("Words", size.words),
        ("Characters", size.characters),
        ("Graphemes", size.graphemes),
        ("Bytes", size.bytes),
        ("Lines", size.lines),
    ];
    let sizes: Vec<_> = sizes.iter().map(|(name, value)| vec![(*name).to_owned(), group(*value)]).collect();
    Ok(format!("{}\n{}", table(&rows), table(&sizes)))
}

fn cmd_inspect(input: &Input, one: &One) -> Result<String> {
    let pieces = Tokenizer::load(&one.tokenizer)?.pieces(&input.read()?)?;
    if one.json {
        return json(&pieces);
    }
    let mut rows = vec![row(["Text", "Id"])];
    rows.extend(pieces.iter().map(|piece| vec![format!("[{}]", printable(&piece.text)), piece.id.to_string()]));
    Ok(format!("{}\n{} tokens\n", table(&rows), group(pieces.len())))
}

fn cmd_distribution(input: &Input, one: &One, top: usize) -> Result<String> {
    let d = analysis::distribution(&Tokenizer::load(&one.tokenizer)?, &input.read()?, top)?;
    if one.json {
        return json(&d);
    }
    let most = d.lengths.iter().max().copied().unwrap_or(0).max(1);
    let mut lengths = vec![];
    for (index, &n) in d.lengths.iter().enumerate() {
        let label = if index + 1 == analysis::LONGEST { format!("{}+", index + 1) } else { (index + 1).to_string() };
        lengths.push(format!("{label:>4}  {:<30}  {:>9}  {:>6}", "█".repeat((n * 30).div_ceil(most)), group(n), share(n, d.tokens)));
    }
    let groups = |title: &str, items: &[analysis::Group], quote: bool| {
        let mut rows = vec![row([title, "Tokens", "Share"])];
        for item in items {
            let name = if quote { format!("[{}]", printable(&item.name)) } else { item.name.clone() };
            rows.push(vec![name, group(item.tokens), share(item.tokens, d.tokens)]);
        }
        table(&rows)
    };
    Ok(format!(
        "{} tokens, {} distinct, {}\n\nCharacters per token\n{}\n\n{}\n{}",
        group(d.tokens),
        group(d.distinct),
        d.tokenizer,
        lengths.join("\n"),
        groups("Script", &d.scripts, false),
        groups("Most frequent", &d.most_common, true)
    ))
}

fn cmd_arabic(input: &Input, many: &Many) -> Result<String> {
    let text = input.read()?;
    let costs = load(&many.tokenizers, &built_in())?.iter().map(|t| analysis::arabic_cost(t, &text)).collect::<Result<Vec<_>>>()?;
    let marks = analysis::arabic_marks(&text);
    let tatweel = text.matches(tokenscope::text::TATWEEL).count();
    if many.json {
        return json(&serde_json::json!({ "diacritics": marks, "tatweel": tatweel, "tokenizers": costs }));
    }
    let mut rows = vec![row(["Tokenizer", "Tokens", "No diacritics", "No tatweel", "Neither", "Saved"])];
    for c in &costs {
        let saved = share(c.tokens.saturating_sub(c.without_both), c.tokens);
        rows.push(vec![
            c.tokenizer.clone(),
            group(c.tokens),
            group(c.without_marks),
            group(c.without_tatweel),
            group(c.without_both),
            saved,
        ]);
    }
    Ok(format!("{} diacritics, {} tatweel\n\n{}", group(marks), group(tatweel), table(&rows)))
}

fn cmd_split(input: &Input, one: &One, max: usize, overlap: usize, out: Option<&Path>) -> Result<String> {
    let text = input.read()?;
    let chunks = context::split(&Tokenizer::load(&one.tokenizer)?, &text, max, overlap)?;
    if let Some(folder) = out {
        std::fs::create_dir(folder).with_context(|| format!("cannot create the new folder {}", folder.display()))?;
        for (index, chunk) in chunks.iter().enumerate() {
            std::fs::write(folder.join(format!("{:04}.txt", index + 1)), &text[chunk.start..chunk.end])?;
        }
    }
    if one.json {
        return json(&chunks);
    }
    let mut rows = vec![row(["Chunk", "Tokens", "From byte", "To byte"])];
    for (index, chunk) in chunks.iter().enumerate() {
        rows.push(vec![(index + 1).to_string(), group(chunk.tokens), group(chunk.start), group(chunk.end)]);
    }
    Ok(table(&rows))
}

fn cmd_budget(parts: &[String], window: usize, reserve: usize, one: &One) -> Result<(String, bool)> {
    let mut texts = Vec::new();
    for part in parts {
        let Some((name, file)) = part.split_once('=') else { bail!("--part expects NAME=FILE, got '{part}'") };
        texts.push((name.to_owned(), read_file(Path::new(file))?));
    }
    let budget = context::budget(&Tokenizer::load(&one.tokenizer)?, window, reserve, &texts)?;
    let fits = budget.remaining >= 0;
    if one.json {
        return Ok((json(&budget)?, fits));
    }
    let mut rows = vec![row(["Part", "Tokens", "Share of window"])];
    for part in &budget.parts {
        rows.push(vec![part.name.clone(), group(part.tokens), share(part.tokens, window)]);
    }
    rows.push(vec!["Reserved for answer".to_owned(), group(reserve), share(reserve, window)]);
    let left = usize::try_from(budget.remaining.unsigned_abs())?;
    rows.push(vec![if fits { "Free" } else { "Over by" }.to_owned(), group(left), share(left, window)]);
    Ok((table(&rows), fits))
}

fn collect(paths: &[PathBuf], field: Option<&str>) -> Result<Vec<(String, String)>> {
    let mut files = Vec::new();
    let mut pending: Vec<PathBuf> = paths.iter().rev().cloned().collect();
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            let mut inside = std::fs::read_dir(&path)?.collect::<io::Result<Vec<_>>>()?;
            inside.sort_by_key(std::fs::DirEntry::file_name);
            // Links are skipped, so a loop cannot trap the program.
            pending.extend(inside.into_iter().rev().filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink())).map(|e| e.path()));
        } else {
            files.push(path);
        }
    }
    let mut texts = Vec::new();
    for path in files {
        let name = path.display().to_string();
        let records = field.filter(|_| path.extension().is_some_and(|e| e == "jsonl"));
        match (records, read_file(&path)) {
            (Some(field), text) => {
                for (index, line) in text?.lines().enumerate().filter(|(_, line)| !line.trim().is_empty()) {
                    let place = format!("{name}:{}", index + 1);
                    let record: serde_json::Value = serde_json::from_str(line).with_context(|| format!("{place} is not valid JSON"))?;
                    let Some(value) = record.get(field).and_then(serde_json::Value::as_str) else {
                        bail!("{place} has no text field '{field}'")
                    };
                    texts.push((place, value.to_owned()));
                }
            }
            (None, Ok(text)) => texts.push((name, text)),
            (None, Err(error)) => eprintln!("skipped: {error:#}"),
        }
    }
    if texts.is_empty() {
        bail!("no text found");
    }
    Ok(texts)
}

fn cmd_batch(paths: &[PathBuf], field: Option<&str>, limit: Option<usize>, one: &One) -> Result<(String, bool)> {
    let batch: Batch = analysis::batch(&Tokenizer::load(&one.tokenizer)?, &collect(paths, field)?, limit)?;
    let within = batch.over_limit.is_empty();
    if one.json {
        return Ok((json(&batch)?, within));
    }
    let facts = [
        ("Items", batch.items),
        ("Tokens", batch.tokens),
        ("Smallest", batch.smallest),
        ("Median", batch.median),
        ("95th percentile", batch.percentile_95),
        ("Largest", batch.largest),
    ];
    let summary = table(&facts.iter().map(|(name, value)| vec![(*name).to_owned(), group(*value)]).collect::<Vec<_>>());
    let Some(limit) = limit else { return Ok((summary, within)) };
    let over = table(&batch.over_limit.iter().take(20).map(|item| vec![item.name.clone(), group(item.tokens)]).collect::<Vec<_>>());
    Ok((format!("{summary}\n{} over the limit of {}\n{over}", group(batch.over_limit.len()), group(limit)), within))
}

#[derive(Serialize)]
struct Speed {
    tokenizer: String,
    tokens: usize,
    runs: usize,
    median_ms: f64,
    megabytes_per_second: f64,
}

fn cmd_bench(input: &Input, many: &Many) -> Result<String> {
    let text = input.read()?;
    if text.is_empty() {
        bail!("the text is empty");
    }
    let mut speeds = Vec::new();
    for tokenizer in load(&many.tokenizers, &built_in())? {
        let tokens = tokenizer.count(&text)?; // Also warms up lazily built tables.
        let (mut times, begin) = (Vec::new(), Instant::now());
        while times.len() < 5 || (begin.elapsed().as_secs_f64() < 1.0 && times.len() < 1000) {
            let start = Instant::now();
            std::hint::black_box(tokenizer.encode(&text)?);
            times.push(start.elapsed().as_secs_f64());
        }
        times.sort_by(f64::total_cmp);
        let median = times[times.len() / 2];
        speeds.push(Speed {
            tokenizer: tokenizer.name,
            tokens,
            runs: times.len(),
            median_ms: median * 1000.0,
            megabytes_per_second: text.len() as f64 / median / 1e6,
        });
    }
    if many.json {
        return json(&speeds);
    }
    let mut rows = vec![row(["Tokenizer", "Tokens", "Runs", "Median ms", "MB/s"])];
    rows.extend(speeds.iter().map(|s| {
        vec![
            s.tokenizer.clone(),
            group(s.tokens),
            s.runs.to_string(),
            format!("{:.3}", s.median_ms),
            format!("{:.1}", s.megabytes_per_second),
        ]
    }));
    Ok(table(&rows))
}

fn run(cli: Cli) -> Result<(String, bool)> {
    let done = |text: Result<String>| text.map(|text| (text, true));
    match cli.command {
        Command::Count { input, many } => done(cmd_count(&input, &many, &[DEFAULT])),
        Command::Compare { input, many } => done(cmd_count(&input, &many, &built_in())),
        Command::Inspect { input, one } => done(cmd_inspect(&input, &one)),
        Command::Distribution { input, one, top } => done(cmd_distribution(&input, &one, top)),
        Command::Arabic { input, many } => done(cmd_arabic(&input, &many)),
        Command::Split { input, one, max, overlap, out } => done(cmd_split(&input, &one, max, overlap, out.as_deref())),
        Command::Budget { parts, window, reserve, one } => cmd_budget(&parts, window, reserve, &one),
        Command::Batch { paths, field, limit, one } => cmd_batch(&paths, field.as_deref(), limit, &one),
        Command::Bench { input, many } => done(cmd_bench(&input, &many)),
        Command::Explore { file, tokenizers } => {
            let text = file.map_or_else(|| Ok(String::new()), |path| read_file(&path))?;
            explore::run(&load(&tokenizers, &built_in())?, text)?;
            Ok((String::new(), true))
        }
        Command::Tokenizers => done(Ok(table(&BUILT_IN.iter().map(|(name, about)| vec![format!("{name}  {about}")]).collect::<Vec<_>>()))),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok((text, good)) => {
            // A closed pipe, as in `tokenscope ... | head`, is not an error.
            let _ = io::stdout().write_all(text.as_bytes());
            if good { ExitCode::SUCCESS } else { ExitCode::from(1) }
        }
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(2)
        }
    }
}
