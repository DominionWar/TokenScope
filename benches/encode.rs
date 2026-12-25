//! Throughput of the built-in tokenizers: `cargo bench`.

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use tokenscope::tokenizer::{BUILT_IN, Tokenizer};

fn encode(c: &mut Criterion) {
    let english = "The ship left the harbour at dawn, and nobody on the quay spoke a word. ".repeat(200);
    let arabic = "غادرت السفينة الميناء عند الفجر، ولم ينطق أحد على الرصيف بكلمة واحدة. ".repeat(200);
    for (language, text) in [("english", english), ("arabic", arabic)] {
        let mut group = c.benchmark_group(language);
        group.throughput(Throughput::Bytes(text.len() as u64)).sample_size(20);
        for (name, _) in BUILT_IN {
            let tokenizer = Tokenizer::load(name).expect("built in");
            group.bench_with_input(BenchmarkId::from_parameter(name), &text, |b, text| b.iter(|| tokenizer.encode(text)));
        }
        group.finish();
    }
}

criterion_group!(benches, encode);
criterion_main!(benches);
