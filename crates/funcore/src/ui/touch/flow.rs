use crate::domain::paper::markdown::{Block, Blocks, Span};
use crate::gfx::font::Font;
use crate::ui::ruler::Ruler;
use alloc::string::String;
use alloc::vec::Vec;

const LINE: i32 = 34;
const GAP: i32 = 14;
const INDENT: i32 = 26;
const MOST_DEEP: usize = 3;
const DOTS: &str = "\u{2026}";

// A run of words on a line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Run {
    pub(super) x: i32,
    pub(super) text: String,
    pub(super) is_strong: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Line {
    pub(super) y: i32,
    // A rule across the text where there are none.
    pub(super) runs: Vec<Run>,
}

/// A text of any length laid out for a width.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Flow {
    pub(super) lines: Vec<Line>,
    pub(super) width: i32,
    pub(super) height: i32,
}

pub(super) const fn face(ruler: &Ruler, is_strong: bool) -> &Font {
    if is_strong { &ruler.prose_heading } else { &ruler.reading }
}

// As many letters of a word as the room holds, one at the least.
fn split_word<'a>(font: &Font, word: &'a str, room: i32) -> (&'a str, &'a str) {
    let mut width = 0;
    for (at, letter) in word.char_indices() {
        width += font.text_width(letter.encode_utf8(&mut [0; 4]));
        if width > room && at > 0 {
            return word.split_at(at);
        }
    }
    (word, "")
}

struct Layer<'a> {
    ruler: &'a Ruler,
    width: i32,
    flow: Flow,
    line: Vec<Run>,
    left: i32,
    x: i32,
}

impl Layer<'_> {
    fn end_line(&mut self) {
        let runs = core::mem::take(&mut self.line);
        self.flow.width = self.flow.width.max(self.x);
        self.flow.lines.push(Line { y: self.flow.height, runs });
        (self.flow.height, self.x) = (self.flow.height + LINE, self.left);
    }

    fn put(&mut self, text: &str, is_strong: bool) {
        let width = face(self.ruler, is_strong).text_width(text);
        match self.line.last_mut() {
            Some(run) if run.is_strong == is_strong => run.text.push_str(text),
            _ => self.line.push(Run { x: self.x, text: text.into(), is_strong }),
        }
        self.x += width;
    }

    fn put_word(&mut self, mut word: &str, is_strong: bool, has_space: bool) {
        let font = face(self.ruler, is_strong);
        let space = if has_space && !self.line.is_empty() { font.text_width(" ") } else { 0 };
        if self.x + space + font.text_width(word) > self.width && !self.line.is_empty() {
            self.end_line();
        } else if space > 0 {
            self.put(" ", is_strong);
        }
        while self.x + font.text_width(word) > self.width {
            let (head, tail) = split_word(font, word, self.width - self.x);
            self.put(head, is_strong);
            if tail.is_empty() {
                return;
            }
            self.end_line();
            word = tail;
        }
        self.put(word, is_strong);
    }

    fn put_spans(&mut self, spans: &[Span], is_strong: bool) {
        // A space between two words counts whichever span it stands in.
        let mut has_space = false;
        for span in spans {
            let is_strong = is_strong || span.style.lettering.is_strong;
            has_space |= span.text.starts_with(char::is_whitespace);
            for word in span.text.split_whitespace() {
                self.put_word(word, is_strong, has_space);
                has_space = true;
            }
            has_space = span.text.ends_with(char::is_whitespace);
        }
    }

    fn end_block(&mut self) {
        if !self.line.is_empty() {
            self.end_line();
        }
    }

    fn put_row(&mut self, names: Option<&Vec<Vec<Span>>>, cells: &[Vec<Span>]) {
        for (at, cell) in cells.iter().enumerate().filter(|(_, cell)| !cell.is_empty()) {
            if let Some(name) = names.and_then(|names| names.get(at)).filter(|name| at > 0 && !name.is_empty()) {
                self.put_spans(name, false);
                self.put(": ", false);
            }
            self.put_spans(cell, at == 0);
            self.end_block();
        }
    }

    fn put_block(&mut self, block: &Block) {
        (self.left, self.x) = (0, 0);
        match block {
            Block::Heading(_, spans) => self.put_spans(spans, true),
            Block::Paragraph(spans) => self.put_spans(spans, false),
            Block::Item { mark, depth, text } => {
                self.x = (*depth).min(MOST_DEEP) as i32 * INDENT;
                self.left = self.x + INDENT.max(self.ruler.reading.text_width(mark) + INDENT / 3);
                self.put(mark, false);
                self.x = self.left;
                // The words stand clear of the mark, in a run of their own.
                self.line.push(Run { x: self.x, text: String::new(), is_strong: false });
                self.put_spans(text, false);
            }
            Block::Rule => {
                self.flow.lines.push(Line { y: self.flow.height + GAP / 2, runs: Vec::new() });
                self.flow.height += GAP;
            }
            // A table is read a row at a time, each cell under its column's name.
            Block::Table { has_names, rows } => {
                let names = rows.first().filter(|_| *has_names);
                for (at, row) in rows.iter().enumerate().skip(usize::from(*has_names)) {
                    if at > usize::from(*has_names) {
                        self.flow.height += GAP / 2;
                    }
                    self.put_row(names, row);
                }
            }
        }
        self.end_block();
    }
}

impl Flow {
    /// Lays out a text written in Markdown.
    pub(super) fn of(ruler: &Ruler, text: &str, width: i32) -> Flow {
        let mut layer = Layer { ruler, width: width.max(1), flow: Flow::default(), line: Vec::new(), left: 0, x: 0 };
        let mut was_item = false;
        for (block, _) in Blocks::new(text, 0) {
            let is_item = matches!(block, Block::Item { .. });
            if layer.flow.height > 0 {
                layer.flow.height += if is_item && was_item { GAP / 3 } else { GAP };
            }
            layer.put_block(&block);
            was_item = is_item;
        }
        layer.flow
    }

    // The lines that touch the rows from `top` to `foot`.
    pub(super) fn visible(&self, top: i32, foot: i32) -> &[Line] {
        let first = self.lines.partition_point(|line| line.y + LINE <= top);
        let last = self.lines.partition_point(|line| line.y < foot);
        &self.lines[first..last.max(first)]
    }
}

/// A text on as many lines as it takes, `most` at the most.
pub(super) fn wrap(font: &Font, text: &str, width: i32, most: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        let is_last = lines.len() == most;
        if let Some(line) = lines.last_mut() {
            let length = line.len();
            line.push(' ');
            line.push_str(word);
            if font.text_width(line) <= width || is_last {
                continue;
            }
            line.truncate(length);
        }
        lines.push(word.into());
    }
    lines.into_iter().map(|line| cut(font, &line, width)).collect()
}

/// As much of a text as a line that wide holds.
pub(super) fn cut(font: &Font, text: &str, width: i32) -> String {
    if font.text_width(text) <= width {
        return text.into();
    }
    let (head, _) = split_word(font, text, width - font.text_width(DOTS));
    let mut line = String::from(head.trim_end());
    line.push_str(DOTS);
    line
}
