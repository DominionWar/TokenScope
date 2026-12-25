//! The program as a user runs it, and the interactive view on a test screen.

use std::io::Write;
use std::process::{Command, Output, Stdio};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokenscope::explore::App;
use tokenscope::tokenizer::Tokenizer;

fn run(args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tokenscope"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn json(args: &[&str], input: &str) -> serde_json::Value {
    serde_json::from_slice(&run(args, input).stdout).unwrap()
}

#[test]
fn json_output_is_stable() {
    let count = json(&["count", "-t", "cl100k_base", "-t", "o200k_base", "--json"], "\u{feff}hello world");
    assert_eq!(count["tokenizers"][0]["tokens"], 2);
    assert_eq!(count["tokenizers"][1]["tokenizer"], "o200k_base");
    assert_eq!(count["text"]["bytes"], 11);
    assert_eq!(json(&["inspect", "--json"], "hello world")[1]["text"], " world");
    assert_eq!(json(&["compare", "--json"], "x")["tokenizers"].as_array().unwrap().len(), 4);
}

#[test]
fn exit_codes_tell_success_limits_and_errors_apart() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    std::fs::write(path("a.txt"), "one two three four five six").unwrap();
    std::fs::write(path("bad.txt"), [0xff, 0xfe, 0x00]).unwrap();
    std::fs::write(path("rows.jsonl"), "{\"text\": \"one\"}\n\n{\"text\": \"one two three\"}\n").unwrap();
    let part = format!("system={}", path("a.txt"));
    let code = |args: &[&str]| run(args, "").status.code().unwrap();
    assert_eq!(code(&["budget", "--part", &part, "--window", "100", "--reserve", "10"]), 0);
    assert_eq!(code(&["budget", "--part", &part, "--window", "12", "--reserve", "10"]), 1);
    assert_eq!(code(&["batch", &path("a.txt"), "--limit", "3"]), 1);
    assert_eq!(code(&["count", &path("bad.txt")]), 2);
    assert_eq!(code(&["count", &path("missing.txt")]), 2);
    let folder_text = String::from_utf8(run(&["batch", folder.path().to_str().unwrap()], "").stderr).unwrap();
    assert!(folder_text.contains("skipped") && folder_text.contains("bad.txt"));
    let batch = json(&["batch", &path("rows.jsonl"), "--field", "text", "--json"], "");
    assert_eq!((batch["items"].as_u64(), batch["tokens"].as_u64()), (Some(2), Some(4)));
    assert_eq!(code(&["batch", &path("rows.jsonl"), "--field", "other"]), 2);
}

#[test]
fn split_writes_a_new_folder_only() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("chunks");
    let args = ["split", "--max", "4", "--out", out.to_str().unwrap()];
    let text = "one two three four five six seven eight nine";
    assert!(run(&args, text).status.success());
    let mut names: Vec<_> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().path()).collect();
    names.sort();
    assert_eq!(names.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<String>(), text);
    assert_eq!(run(&args, text).status.code(), Some(2), "an existing folder is never written to");
}

#[test]
fn interactive_view_follows_the_keyboard() {
    let tokenizers = [Tokenizer::load("cl100k_base").unwrap(), Tokenizer::load("r50k_base").unwrap()];
    let mut app = App::new(&tokenizers, "hello".to_owned()).unwrap();
    let press = |app: &mut App, code| assert!(app.key(KeyEvent::new(code, KeyModifiers::NONE)).unwrap());
    for c in " world".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    assert_eq!((app.text(), app.tokens()), ("hello world", 2));
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Char('\u{645}'));
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Delete);
    assert_eq!(app.text(), "ello world");
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Tab);
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let screen = terminal.backend().to_string();
    assert!(screen.contains("tokens in r50k_base") && screen.contains("ello") && screen.contains("Tokens by script"));
    terminal.backend_mut().resize(5, 2);
    terminal.draw(|frame| app.draw(frame)).unwrap();
    assert!(!app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)).unwrap());
}
