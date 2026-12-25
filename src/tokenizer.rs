//! Built-in and local tokenizers behind one interface. Nothing here opens a network connection.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use tiktoken_rs::CoreBPE;
use tokenizers::EncodeOptions;

/// Vocabularies that ship inside the program.
pub const BUILT_IN: [(&str, &str); 4] = [
    ("o200k_base", "OpenAI GPT-4o and later"),
    ("cl100k_base", "OpenAI GPT-4, GPT-3.5 and text-embedding-3"),
    ("p50k_base", "OpenAI Codex and text-davinci-003"),
    ("r50k_base", "OpenAI GPT-3 and GPT-2"),
];

pub const DEFAULT: &str = "o200k_base";

enum Engine {
    OpenAi(&'static CoreBPE),
    HuggingFace { inner: Box<tokenizers::Tokenizer>, spelling: Spelling },
}

/// How a `tokenizer.json` vocabulary writes spaces and bytes.
#[derive(Clone, Copy)]
enum Spelling {
    /// Every byte is one printable character, as in GPT-2 and Llama 3.
    Bytes,
    /// `▁` is a space and `<0x0A>` is a byte, as in `SentencePiece` models.
    Markers,
}

impl Spelling {
    fn detect(tokenizer: &tokenizers::Tokenizer) -> Self {
        // In the byte spelling Ġ is a space and Ċ a line break, and both are always present.
        if ["Ġ", "Ċ"].iter().all(|token| tokenizer.token_to_id(token).is_some()) { Self::Bytes } else { Self::Markers }
    }

    fn read(self, token: &str) -> String {
        match self {
            Self::Bytes => token
                .chars()
                .map(byte_of)
                .collect::<Option<Vec<u8>>>()
                .map_or_else(|| token.to_owned(), |bytes| String::from_utf8_lossy(&bytes).into_owned()),
            Self::Markers => {
                let byte = token.strip_prefix("<0x").and_then(|t| t.strip_suffix('>')).and_then(|t| u8::from_str_radix(t, 16).ok());
                byte.map_or_else(|| token.replace('▁', " "), |b| String::from_utf8_lossy(&[b]).into_owned())
            }
        }
    }
}

/// Byte behind a character of the GPT-2 byte alphabet. Printable Latin-1 characters stand for themselves; the other 68
/// bytes are moved to U+0100 and upwards in order.
fn byte_of(c: char) -> Option<u8> {
    let code = u32::from(c);
    let printable = |b: u32| matches!(b, 0x21..=0x7e | 0xa1..=0xac | 0xae..=0xff);
    if printable(code) {
        return u8::try_from(code).ok();
    }
    let index = usize::try_from(code.checked_sub(0x100)?).ok()?;
    (0..=0xffu32).filter(|&b| !printable(b)).nth(index).and_then(|b| u8::try_from(b).ok())
}

pub struct Tokenizer {
    pub name: String,
    engine: Engine,
}

/// One token and the text it stands for. A token can hold part of a character, which is shown as `�`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Piece {
    pub id: u32,
    pub text: String,
}

impl Tokenizer {
    /// Load a built-in vocabulary by name, or a `tokenizer.json` file or the folder that holds one.
    pub fn load(name: &str) -> Result<Self> {
        let built_in = match name {
            "o200k_base" => Some(tiktoken_rs::o200k_base_singleton()),
            "cl100k_base" => Some(tiktoken_rs::cl100k_base_singleton()),
            "p50k_base" => Some(tiktoken_rs::p50k_base_singleton()),
            "r50k_base" | "gpt2" => Some(tiktoken_rs::r50k_base_singleton()),
            _ => None,
        };
        if let Some(bpe) = built_in {
            return Ok(Self { name: name.to_owned(), engine: Engine::OpenAi(bpe) });
        }
        let mut path = Path::new(name).to_path_buf();
        if path.is_dir() {
            path.push("tokenizer.json");
        }
        if !path.is_file() {
            bail!("'{name}' is neither a built-in tokenizer nor a tokenizer.json file; see 'tokenscope tokenizers'");
        }
        let json = std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let inner = tokenizers::from_bytes(json).map_err(|error| anyhow!("{} is not a usable tokenizer: {error}", path.display()))?;
        // A folder is usually named after the model, a bare file is not.
        let parent = path.parent().and_then(Path::file_name).filter(|_| path.ends_with("tokenizer.json"));
        let label = parent.or(path.file_stem()).map_or_else(|| name.to_owned(), |part| part.to_string_lossy().into_owned());
        let spelling = Spelling::detect(&inner);
        Ok(Self { name: label, engine: Engine::HuggingFace { inner: Box::new(inner), spelling } })
    }

    /// Token ids for `text`. Special tokens are not added, and text that looks like one is treated as ordinary text.
    /// Truncation and padding stored in the tokenizer file are ignored, because they would falsify the count.
    pub fn encode(&self, text: &str) -> Result<Vec<u32>> {
        match &self.engine {
            Engine::OpenAi(bpe) => Ok(bpe.encode_ordinary(text)),
            Engine::HuggingFace { inner, .. } => {
                let options = EncodeOptions::no_specials().with_encode_special_tokens(true).without_truncation().without_padding();
                let encodings = inner.encode(text, &options).wait().map_err(|error| anyhow!("{}: {error}", self.name))?;
                Ok(encodings.first().map_or_default(|encoding| encoding.ids().to_vec()))
            }
        }
    }

    pub fn count(&self, text: &str) -> Result<usize> {
        Ok(self.encode(text)?.len())
    }

    pub fn pieces(&self, text: &str) -> Result<Vec<Piece>> {
        let ids = self.encode(text)?;
        let texts: Vec<String> = match &self.engine {
            Engine::OpenAi(bpe) => {
                ids.iter().map(|&id| bpe.decode_bytes(&[id]).map_or_default(|bytes| String::from_utf8_lossy(&bytes).into_owned())).collect()
            }
            Engine::HuggingFace { inner, spelling } => {
                ids.iter().map(|&id| inner.id_to_token(id).map_or_default(|token| spelling.read(&token))).collect()
            }
        };
        Ok(ids.into_iter().zip(texts).map(|(id, text)| Piece { id, text }).collect())
    }
}
