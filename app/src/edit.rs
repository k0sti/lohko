//! A text while a person writes it: the caret, what is selected, and the way back.

use std::ops::Range;

/// Most letters in a field.
pub(crate) const MOST: usize = 10_000;
const MOST_BACK: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
struct Was {
    text: String,
    from: usize,
    to: usize,
}

/// Places are counted in letters, not in bytes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Edit {
    now: Was,
    back: Vec<Was>,
    on: Vec<Was>,
    /// Does the next letter belong to the same change as the last one?
    goes_on: bool,
    /// More than one line?
    pub many: bool,
}

/// Where the caret goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Go {
    Left,
    Right,
    WordLeft,
    WordRight,
    First,
    Last,
    /// As the layout says.
    To(usize),
}

impl Edit {
    /// All of it is selected, so that writing starts anew.
    pub fn new(text: &str, many: bool) -> Self {
        let to = text.chars().count();
        Self {
            now: Was {
                text: text.to_owned(),
                from: if many { to } else { 0 },
                to,
            },
            many,
            ..Self::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.now.text
    }

    pub fn caret(&self) -> usize {
        self.now.to
    }

    /// Where the selection began. The caret is at its other end.
    pub fn anchor(&self) -> usize {
        self.now.from
    }

    pub fn selected(&self) -> Range<usize> {
        self.now.from.min(self.now.to)..self.now.from.max(self.now.to)
    }

    fn count(&self) -> usize {
        self.now.text.chars().count()
    }

    fn byte(&self, at: usize) -> usize {
        let mut all = self.now.text.char_indices();
        all.nth(at).map_or(self.now.text.len(), |(byte, _)| byte)
    }

    pub fn copy(&self) -> String {
        let Range { start, end } = self.selected();
        self.now.text[self.byte(start)..self.byte(end)].to_owned()
    }

    /// Someone else has changed it. What was selected stays, as far as it is there.
    pub fn adopt(&mut self, text: &str) {
        if self.now.text == text {
            return;
        }
        let end = self.now.to == self.count();
        self.now.text = text.to_owned();
        let count = self.count();
        self.now.to = if end { count } else { self.now.to.min(count) };
        self.now.from = self.now.to;
        self.back.clear();
        self.on.clear();
        self.goes_on = false;
    }

    /// All of it as another editor has it, as the page does.
    pub fn set(&mut self, text: &str, from: usize, to: usize) {
        self.now.text = self.fit(text, MOST);
        let count = self.count();
        (self.now.from, self.now.to) = (from.min(count), to.min(count));
    }

    fn fit(&self, text: &str, most: usize) -> String {
        let fits = |c: &char| !c.is_control() || (self.many && *c == '\n');
        let text = text.replace("\r\n", "\n");
        let line = |c: char| if c == '\n' && !self.many { ' ' } else { c };
        text.chars().map(line).filter(fits).take(most).collect()
    }

    fn keep(&mut self, goes_on: bool) {
        if !(goes_on && self.goes_on) {
            self.back.push(self.now.clone());
            if self.back.len() > MOST_BACK {
                self.back.remove(0);
            }
        }
        self.on.clear();
        self.goes_on = goes_on;
    }

    /// In the place of what is selected.
    pub fn write(&mut self, text: &str) {
        let Range { start, end } = self.selected();
        let text = self.fit(text, MOST - (self.count() - (end - start)).min(MOST));
        if text.is_empty() && start == end {
            return;
        }
        // Whole words are taken back at once.
        let letter = text.chars().count() == 1 && text != " " && start == end;
        self.keep(letter);
        let (a, b) = (self.byte(start), self.byte(end));
        self.now.text.replace_range(a..b, &text);
        self.now.to = start + text.chars().count();
        self.now.from = self.now.to;
    }

    /// Takes away what is selected, or what is between the caret and there.
    pub fn erase(&mut self, to: Go) {
        if self.selected().is_empty() {
            self.now.from = self.place(to);
        }
        let Range { start, end } = self.selected();
        if start == end {
            return;
        }
        self.keep(false);
        // `keep` holds the selection that was made just now, which would look odd.
        if let Some(last) = self.back.last_mut() {
            last.from = last.to;
        }
        let (a, b) = (self.byte(start), self.byte(end));
        self.now.text.replace_range(a..b, "");
        (self.now.from, self.now.to) = (start, start);
    }

    fn place(&self, to: Go) -> usize {
        let (at, count) = (self.now.to, self.count());
        let letters: Vec<char> = self.now.text.chars().collect();
        let word = |i: usize| letters[i].is_alphanumeric();
        match to {
            Go::Left => at.saturating_sub(1),
            Go::Right => (at + 1).min(count),
            Go::WordLeft => {
                let mut at = at;
                while at > 0 && !word(at - 1) {
                    at -= 1;
                }
                while at > 0 && word(at - 1) {
                    at -= 1;
                }
                at
            }
            Go::WordRight => {
                let mut at = at;
                while at < count && !word(at) {
                    at += 1;
                }
                while at < count && word(at) {
                    at += 1;
                }
                at
            }
            Go::First => 0,
            Go::Last => count,
            Go::To(at) => at.min(count),
        }
    }

    /// Whether the caret or what is selected is another one now.
    pub fn go(&mut self, to: Go, selects: bool) -> bool {
        let was = (self.now.from, self.now.to);
        let selected = self.selected();
        self.now.to = match to {
            Go::Left if !selects && !selected.is_empty() => selected.start,
            Go::Right if !selects && !selected.is_empty() => selected.end,
            _ => self.place(to),
        };
        if !selects {
            self.now.from = self.now.to;
        }
        self.goes_on = false;
        was != (self.now.from, self.now.to)
    }

    pub fn all(&mut self) {
        (self.now.from, self.now.to) = (0, self.count());
        self.goes_on = false;
    }

    pub fn undo(&mut self) {
        if let Some(was) = self.back.pop() {
            self.on.push(std::mem::replace(&mut self.now, was));
            self.goes_on = false;
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.on.pop() {
            self.back.push(std::mem::replace(&mut self.now, next));
            self.goes_on = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str) -> Edit {
        let mut edit = Edit::default();
        for c in text.chars() {
            edit.write(&c.to_string());
        }
        edit
    }

    #[test]
    fn words_are_written_and_taken_back() {
        let mut edit = written("hyvää yötä");
        assert_eq!((edit.text(), edit.caret()), ("hyvää yötä", 10));
        edit.undo();
        assert_eq!(edit.text(), "hyvää ");
        edit.undo();
        edit.undo();
        assert_eq!(edit.text(), "");
        edit.undo();
        edit.redo();
        assert_eq!(edit.text(), "hyvää");
        edit.write("!");
        edit.redo();
        assert_eq!(edit.text(), "hyvää!");
    }

    #[test]
    fn what_is_selected_is_copied_and_replaced() {
        let mut edit = written("one two three");
        edit.go(Go::WordLeft, false);
        edit.go(Go::WordLeft, true);
        assert_eq!(edit.copy(), "two ");
        edit.write("2 ");
        assert_eq!(edit.text(), "one 2 three");
        edit.all();
        edit.erase(Go::Left);
        assert_eq!(edit.text(), "");
        edit.undo();
        assert_eq!(edit.text(), "one 2 three");
        edit.go(Go::First, false);
        edit.erase(Go::WordRight);
        assert_eq!(edit.text(), " 2 three");
        edit.erase(Go::Left);
        assert_eq!(edit.text(), " 2 three");
    }

    #[test]
    fn a_field_with_one_line_has_no_others() {
        let mut edit = Edit::new("a", false);
        edit.write("x\r\ny\tz");
        assert_eq!(edit.text(), "x yz");
        let mut edit = Edit::new("a", true);
        edit.write("\nb");
        assert_eq!(edit.text(), "a\nb");
        edit.write(&"x".repeat(MOST * 2));
        assert_eq!(edit.count(), MOST);
    }

    #[test]
    fn what_others_write_comes_in() {
        let mut edit = written("abc");
        edit.adopt("abcdef");
        assert_eq!(edit.caret(), 6);
        edit.adopt("");
        assert_eq!((edit.caret(), edit.selected()), (0, 0..0));
        edit.undo();
        assert_eq!(edit.text(), "");
    }
}
