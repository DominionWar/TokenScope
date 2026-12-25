//! Interactive terminal view: type or load a text and watch how it is split.

use std::io::{self, Stdout};

use anyhow::Result;
use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::analysis::{Count, count};
use crate::text::{Measure, measure, printable, script};
use crate::tokenizer::{Piece, Tokenizer};

const ACCENT: Color = Color::Rgb(255, 176, 0);
const FILLS: [Color; 3] = [Color::Rgb(32, 74, 92), Color::Rgb(84, 58, 28), Color::Rgb(62, 48, 92)];
const DIM: Color = Color::Rgb(140, 146, 156);

/// Everything the screen shows. Drawing never changes it.
pub struct App<'a> {
    tokenizers: &'a [Tokenizer],
    selected: usize,
    text: String,
    /// Byte position in `text`, always on a character boundary.
    cursor: usize,
    scroll: u16,
    show_ids: bool,
    pieces: Vec<Piece>,
    counts: Vec<Count>,
    size: Measure,
}

impl<'a> App<'a> {
    pub fn new(tokenizers: &'a [Tokenizer], text: String) -> Result<Self> {
        let cursor = text.len();
        let mut app = Self {
            tokenizers,
            selected: 0,
            text,
            cursor,
            scroll: 0,
            show_ids: false,
            pieces: vec![],
            counts: vec![],
            size: Measure::default(),
        };
        app.refresh()?;
        Ok(app)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn tokens(&self) -> usize {
        self.pieces.len()
    }

    fn refresh(&mut self) -> Result<()> {
        self.size = measure(&self.text);
        self.pieces = self.tokenizers[self.selected].pieces(&self.text)?;
        self.counts = self.tokenizers.iter().map(|t| count(t, &self.text, self.size)).collect::<Result<_>>()?;
        Ok(())
    }

    pub fn insert(&mut self, text: &str) -> Result<()> {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
        self.refresh()
    }

    /// Handle one key. Returns `false` when the program should end.
    pub fn key(&mut self, key: KeyEvent) -> Result<bool> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c' | 'q') => return Ok(false),
                KeyCode::Char('l') => {
                    self.text.clear();
                    self.cursor = 0;
                    self.refresh()?;
                }
                _ => {}
            }
            return Ok(true);
        }
        match key.code {
            KeyCode::Esc => return Ok(false),
            KeyCode::Tab => {
                self.selected = (self.selected + 1) % self.tokenizers.len();
                self.refresh()?;
            }
            KeyCode::F(2) => self.show_ids = !self.show_ids,
            KeyCode::Char(c) => self.insert(c.encode_utf8(&mut [0; 4]))?,
            KeyCode::Enter => self.insert("\n")?,
            KeyCode::Backspace => {
                if let Some(c) = self.text[..self.cursor].chars().next_back() {
                    self.cursor -= c.len_utf8();
                    self.text.remove(self.cursor);
                    self.refresh()?;
                }
            }
            KeyCode::Delete => {
                if self.cursor < self.text.len() {
                    self.text.remove(self.cursor);
                    self.refresh()?;
                }
            }
            KeyCode::Left => self.cursor -= self.text[..self.cursor].chars().next_back().map_or(0, char::len_utf8),
            KeyCode::Right => self.cursor += self.text[self.cursor..].chars().next().map_or(0, char::len_utf8),
            KeyCode::Home => self.cursor = self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1),
            KeyCode::End => self.cursor += self.text[self.cursor..].find('\n').unwrap_or(self.text.len() - self.cursor),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
            _ => {}
        }
        Ok(true)
    }

    fn input(&self) -> Vec<Line<'_>> {
        let mut lines = Vec::new();
        let mut start = 0;
        for line in self.text.split('\n') {
            let end = start + line.len();
            if (start..=end).contains(&self.cursor) {
                let (before, after) = line.split_at(self.cursor - start);
                let under = after.chars().next();
                let rest = &after[under.map_or(0, char::len_utf8)..];
                lines.push(Line::from(vec![
                    Span::raw(printable(before)),
                    Span::styled(under.map_or(" ".to_owned(), |c| printable(&c.to_string())), Style::new().bg(ACCENT).fg(Color::Black)),
                    Span::raw(printable(rest)),
                ]));
            } else {
                lines.push(Line::raw(printable(line)));
            }
            start = end + 1;
        }
        lines
    }

    fn output(&self) -> Vec<Line<'_>> {
        let mut lines = vec![Vec::new()];
        for (index, piece) in self.pieces.iter().enumerate() {
            let style = Style::new().bg(FILLS[index % FILLS.len()]).fg(Color::White);
            let label = if self.show_ids { format!("{} ", piece.id) } else { printable(&piece.text) };
            lines.last_mut().expect("never empty").push(Span::styled(label, style));
            if piece.text.contains('\n') && !self.show_ids {
                lines.push(Vec::new());
            }
        }
        lines.into_iter().map(Line::from).collect()
    }

    fn details(&self) -> Vec<Line<'_>> {
        let mut lines = vec![Line::styled(format!("{:<18}{:>8}{:>8}", "Tokenizer", "Tokens", "Ch/tok"), Style::new().fg(DIM))];
        for (index, count) in self.counts.iter().enumerate() {
            let style = if index == self.selected { Style::new().fg(ACCENT).add_modifier(Modifier::BOLD) } else { Style::new() };
            let name: String = count.tokenizer.chars().take(17).collect();
            let ratio = count.characters_per_token.map_or("-".to_owned(), |r| format!("{r:.2}"));
            lines.push(Line::styled(format!("{name:<18}{:>8}{ratio:>8}", count.tokens), style));
        }
        lines.push(Line::raw(""));
        for (name, value) in [
            ("Words", self.size.words),
            ("Characters", self.size.characters),
            ("Graphemes", self.size.graphemes),
            ("UTF-8 bytes", self.size.bytes),
        ] {
            lines.push(Line::raw(format!("{name:<18}{value:>8}")));
        }
        lines.push(Line::raw(""));
        let mut scripts: Vec<(&str, usize)> = Vec::new();
        for piece in &self.pieces {
            let name = script(&piece.text);
            match scripts.iter_mut().find(|(known, _)| *known == name) {
                Some((_, n)) => *n += 1,
                None => scripts.push((name, 1)),
            }
        }
        scripts.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        lines.push(Line::styled("Tokens by script", Style::new().fg(DIM)));
        lines.extend(scripts.into_iter().take(6).map(|(name, n)| Line::raw(format!("{name:<20}{n:>6}"))));
        lines
    }

    pub fn draw(&self, frame: &mut Frame) {
        let [body, help] = Layout::vertical([Constraint::Min(6), Constraint::Length(1)]).areas(frame.area());
        let [main, side] = Layout::horizontal([Constraint::Min(30), Constraint::Length(38)]).areas(body);
        let [top, bottom] = Layout::vertical([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(main);
        let block = |title: String| {
            Block::new()
                .borders(Borders::ALL)
                .border_style(Style::new().fg(Color::Rgb(70, 76, 86)))
                .title(Span::styled(title, Style::new().fg(ACCENT)))
        };
        frame.render_widget(Paragraph::new(self.input()).wrap(Wrap { trim: false }).block(block(" Text ".to_owned())), top);
        let title = format!(" {} tokens in {} ", self.pieces.len(), self.tokenizers[self.selected].name);
        frame.render_widget(Paragraph::new(self.output()).wrap(Wrap { trim: false }).scroll((self.scroll, 0)).block(block(title)), bottom);
        frame.render_widget(Paragraph::new(self.details()).block(block(" Counts ".to_owned())), side);
        let keys = " Tab next tokenizer   F2 token ids   PgUp/PgDn scroll   Ctrl+L clear   Esc quit";
        frame.render_widget(Paragraph::new(keys).style(Style::new().fg(DIM)), help);
    }
}

pub fn run(tokenizers: &[Tokenizer], text: String) -> Result<()> {
    let mut app = App::new(tokenizers, text)?;
    let mut terminal: DefaultTerminal = ratatui::init();
    let mut output: Stdout = io::stdout();
    let _ = execute!(output, EnableBracketedPaste);
    let result = event_loop(&mut terminal, &mut app);
    let _ = execute!(output, DisableBracketedPaste);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    loop {
        terminal.draw(|frame| app.draw(frame))?;
        match event::read()? {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                if !app.key(key)? {
                    return Ok(());
                }
            }
            Event::Paste(text) => app.insert(&text.replace("\r\n", "\n").replace('\r', "\n"))?,
            _ => {}
        }
    }
}
