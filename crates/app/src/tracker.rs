//! Remembers what was typed in the current field. Pure logic: no Windows calls here.

use engine::Lesson;

/// How much typed text is kept for context, in characters.
const KEEP: usize = 400;

#[derive(Default)]
pub struct Tracker {
    /// Text since the last moment we lost track of the cursor.
    text: String,
    /// `text` begins where the message begins.
    from_start: bool,
    /// The cursor may stand inside an existing word, so the first chunk is not judged.
    unsure: bool,
    /// The program in front has been asked what stands before the cursor. Until it answers the
    /// first chunk waits: letters typed before may belong to the same word.
    asked: bool,
    /// Changes on every edit; suggestions for an older value are stale.
    pub version: u64,
    /// Length in bytes of `text` that is already judged and needs no second look.
    judged: usize,
    pub last: Option<Applied>,
    /// Bytes already cut off the front of `text`.
    cut: usize,
    /// Finished words that can still be changed by hand.
    done: Vec<Done>,
    /// The word the person has gone back into.
    open: Option<Done>,
    /// Words after it were erased too: the text is being written anew.
    more: bool,
    lessons: Vec<Lesson>,
    /// The word being written, as it was before letters of it were erased, and where it begins.
    draft: Option<(usize, String)>,
    /// Text to the right of the cursor, when the person went back with the arrows.
    after: String,
    /// The text as it was before they went back.
    trip: Option<Trip>,
    /// The capital that came too late was dealt with: never a second time in one text.
    caught: bool,
}

/// The text at the moment the person went back into it, to see later which words they changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trip {
    /// Every chunk as it stood there, and as it was typed at first.
    words: Vec<(String, String)>,
}

/// The same but for signs and capitals.
fn same_word(a: &str, b: &str) -> bool {
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    bare(a) == bare(b)
}

impl Trip {
    /// Words that stand in place of others now. Nothing when the texts have little in common:
    /// then it is another text, not a correction.
    pub fn changed(&self, now: &str) -> Vec<Lesson> {
        let a = &self.words;
        let b: Vec<&str> = now.split_whitespace().collect();
        let (n, m) = (a.len(), b.len());
        if n == 0 || m == 0 || m > 600 {
            return vec![];
        }
        // Longest common subsequence of words.
        let mut d = vec![vec![0u16; m + 1]; n + 1];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                d[i][j] = if a[i].0 == b[j] { d[i + 1][j + 1] + 1 } else { d[i + 1][j].max(d[i][j + 1]) };
            }
        }
        let (mut i, mut j, mut v) = (0, 0, vec![]);
        let (mut from_i, mut from_j) = (0, 0);
        loop {
            let same = i < n && j < m && a[i].0 == b[j];
            if same || i == n && j == m {
                // Words changed one for one are a correction. Among words added besides, only the
                // one that resembles the old word can be.
                if i - from_i == j - from_j {
                    v.extend((from_i..i).zip(from_j..j));
                } else {
                    let like = |i: usize, j: usize| engine::habits::near(&engine::habits::bare(&a[i].0), &engine::habits::bare(b[j]));
                    for i in from_i..i {
                        let mut near = (from_j..j).filter(|&j| like(i, j));
                        if let (Some(j), None) = (near.next(), near.next()) {
                            v.push((i, j));
                        }
                    }
                }
                if !same {
                    break;
                }
                (i, j) = (i + 1, j + 1);
                (from_i, from_j) = (i, j);
            } else if j == m || i < n && d[i + 1][j] >= d[i][j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
        let common = d[0][0] as usize;
        if v.is_empty() || v.len() > 3 || common < v.len() && !(n == 1 && m == 1) {
            return vec![];
        }
        v.into_iter()
            .filter(|&(i, j)| !same_word(&a[i].0, b[j]))
            .map(|(i, j)| Lesson::Rewrote { typed: a[i].1.clone(), offered: a[i].0.clone(), wanted: b[j].to_string() })
            .collect()
    }
}

/// A finished word: what was typed, what stands there, and what we had offered.
#[derive(Clone, Debug, PartialEq)]
struct Done {
    /// Place counted from the start of the field, whatever was cut off since.
    at: usize,
    typed: String,
    shown: String,
    /// A fix of ours that was taken back.
    refused: Option<String>,
    /// The person went back into the finished word and wrote it as it stands now.
    by_hand: bool,
}

/// A correction that can still be taken back.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub restore_layout: Option<engine::Lang>,
    pub saved: u32,
    /// Byte offset in the text where the replaced part starts.
    at: usize,
    pub was: String,
    pub now: String,
    /// The person took the correction back: `now` is their own word and `was` is ours.
    pub taken_back: bool,
    /// Nothing has been typed since (besides the separator that caused it).
    pub fresh: bool,
}

/// The two differ in capital letters at most.
pub fn only_capitals(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// What to do on screen: delete characters before the cursor, then type text.
#[derive(Debug, PartialEq, Clone)]
pub struct Edit {
    pub delete: usize,
    pub insert: String,
}

impl Tracker {
    pub fn new() -> Self {
        Tracker { unsure: true, ..Default::default() }
    }

    /// The cursor moved or something else changed the text: forget everything. `word_start` means
    /// the next letter most likely begins a word (a click or a new field, not an arrow key).
    pub fn lose(&mut self, word_start: bool) {
        let v = self.version + 1;
        *self = Tracker { unsure: !word_start, version: v, ..Default::default() };
    }

    /// All the text was selected and is erased or typed over: the field begins here.
    pub fn emptied(&mut self) {
        *self = Tracker { from_start: true, version: self.version + 1, ..Default::default() };
    }

    /// Nothing is known about what stands before the cursor.
    pub fn lost(&self) -> bool {
        self.text.is_empty() && !self.from_start
    }

    /// The field has been asked and has not answered.
    pub fn awaiting(&self) -> bool {
        self.asked
    }

    /// Enter was pressed: a message was sent or a new line begun. The lines before stay as context,
    /// because in chats a sentence often runs over several messages.
    pub fn restart(&mut self) {
        let start = self.text.len().saturating_sub(240);
        let start = (start..=self.text.len()).find(|&i| self.text.is_char_boundary(i)).unwrap_or(0);
        let mut text = self.text.split_off(start);
        if text.trim().is_empty() {
            *self = Tracker { from_start: true, version: self.version + 1, ..Default::default() };
            return;
        }
        text.push('\n');
        *self = Tracker {
            from_start: start == 0 && self.from_start,
            version: self.version + 1,
            judged: text.len(),
            text,
            ..Default::default()
        };
    }

    /// The first chunk waits for `stands_before`.
    pub fn await_field(&mut self) -> bool {
        self.asked |= self.text.is_empty();
        self.asked
    }

    /// The keyboard brought the cursor to another field and nothing was seen before it: the text
    /// begins here unless the field says otherwise, however late it answers or if it never does.
    pub fn assume_start(&mut self) {
        if self.text.is_empty() && !self.unsure {
            self.from_start = true;
        }
    }

    /// Ask the field about the text anew, as after the focus has moved in mid-word.
    pub fn ask_again(&mut self) {
        self.asked = true;
    }

    /// `field`, the text before the cursor, ends with the word being typed, or with its beginning
    /// when the answer is older than the last letters: the focus moved but the word is still there.
    /// When the field does not show what was typed before the word, that part is forgotten: a
    /// correction must never reach back into text that is not there.
    pub fn shown_in(&mut self, field: &str) -> bool {
        let (before, word) = self.split();
        let ends = |t: &str| t.char_indices().rev().map(|(i, c)| i + c.len_utf8()).find(|&i| field.ends_with(&t[..i]));
        if word.is_empty() {
            return !self.text.is_empty() && field.ends_with(&self.text);
        }
        let Some(seen) = ends(word) else { return false };
        let older = &field[..field.len() - seen];
        // The field shows only its last characters, so a long enough tail of the old text will do.
        let same = older.ends_with(before) || older.chars().count() >= 8 && before.ends_with(older);
        if !same {
            let word = word.to_string();
            self.lose(true);
            word.chars().for_each(|c| self.push(c));
            self.asked = true;
        }
        true
    }

    /// The field says what stands before the cursor (its last characters; `whole` when that is all
    /// there is), or nothing when it cannot tell. The answer may be older than the last letters.
    pub fn stands_before(&mut self, field: Option<&str>, whole: bool) {
        self.asked = false;
        let Some(field) = field else { return };
        if self.cut > 0 || self.text.contains('\n') || self.inside() {
            return;
        }
        let seen = std::iter::once(self.text.len())
            .chain(self.text.char_indices().rev().map(|(i, _)| i))
            .find(|&i| field.ends_with(&self.text[..i]))
            .unwrap_or(0);
        let older = &field[..field.len() - seen];
        match older.chars().next_back() {
            // An empty field of a browser may hold a line break or a hard space: still the start.
            _ if whole && older.trim().is_empty() => {
                self.from_start = true;
                self.unsure = false;
            }
            None => {}
            // A letter of the same word was typed before we began to look.
            Some(c) => {
                // A new line, or a sentence that has ended, begins here. Trusted only when the field
                // shows our own letters right after it, or none have been typed yet.
                let line = older.trim_end_matches([' ', '\t', '\u{a0}']);
                let found = seen > 0 || self.text.is_empty();
                self.from_start = found && c.is_whitespace() && line.ends_with(['\n', '\u{2028}', '\u{2029}', '!', '?']);
                self.unsure = !c.is_whitespace();
            }
        }
    }

    /// Text before the current chunk, and the chunk itself.
    pub fn split(&self) -> (&str, &str) {
        let at = engine::token::chunk_start(&self.text);
        self.text.split_at(at)
    }
    pub fn from_start(&self) -> bool {
        self.from_start
    }
    /// The chunk may be judged: we saw it from its first letter and did not judge it before.
    pub fn ready(&self) -> bool {
        let (before, chunk) = self.split();
        // After our own Enter the field is known to be empty: no need to wait for it to say so.
        let waiting = self.unsure || self.asked && !self.from_start;
        !(chunk.is_empty() || before.is_empty() && waiting || self.inside() || self.untouched())
            && self.text[self.judged.min(self.text.len())..].chars().any(char::is_alphanumeric)
    }
    /// The word at the cursor is finished and stands as it was left: only the space after it was
    /// erased. There is nothing to judge anew, and a word the person took back stays theirs.
    fn untouched(&self) -> bool {
        let shown = |d: &Done| d.at.checked_sub(self.cut).and_then(|at| self.text.get(at..)) == Some(d.shown.as_str());
        self.done.last().is_some_and(shown)
    }
    pub fn mark_judged(&mut self) {
        self.judged = self.text.len();
    }

    /// The person erased `.1` here, typed as `.0`, and is writing the word anew.
    pub fn rewriting(&self) -> Option<(&str, &str)> {
        let at = self.cut + self.split().0.len();
        // Our capital went with a longer piece of text: that is no refusal of it.
        let open = self.open.as_ref().filter(|o| o.at == at && !(self.more && only_capitals(&o.typed, &o.shown)));
        open.map(|o| (o.typed.as_str(), o.shown.as_str()))
    }

    /// A word is finished. `typed` is what stood there before a fix, if there was one.
    pub fn finished(&mut self, fixed: bool) {
        let (at, typed, shown) = match &self.last {
            // Words before the finished one were changed too: each is remembered on its own.
            Some(l) if fixed && l.was.contains(char::is_whitespace) && l.now.contains(char::is_whitespace) => {
                let typed = l.was[engine::token::chunk_start(&l.was)..].to_string();
                let from = self.cut + l.at;
                let (text, cut) = (&self.text, self.cut);
                self.done.retain_mut(|d| {
                    if d.at + d.shown.len() >= from {
                        let now = d.at.checked_sub(cut).and_then(|i| text.get(i..)).unwrap_or("");
                        d.shown = now.split(char::is_whitespace).next().unwrap_or("").to_string();
                    }
                    d.at <= from && !d.shown.is_empty()
                });
                let (b, c) = self.split();
                (b.len(), typed, c.to_string())
            }
            Some(l) if fixed => (l.at, l.was.clone(), l.now.clone()),
            _ => {
                let (b, c) = self.split();
                (b.len(), c.to_string(), c.to_string())
            }
        };
        let at = self.cut + at;
        let by_hand = self.open.as_ref().is_some_and(|o| o.at == at);
        self.more = false;
        if let Some(o) = self.open.take().filter(|o| o.at == at && o.shown != shown) {
            self.lessons.push(if shown == o.typed {
                // Our word was erased and the first one written again.
                Lesson::Returned { typed: o.typed, offered: o.shown }
            } else {
                Lesson::Rewrote { typed: o.typed, offered: o.shown, wanted: shown.clone() }
            });
        }
        if let Some((from, was)) = self.draft.take()
            && from == at
            && !fixed
            && was != shown
        {
            self.lessons.push(Lesson::Draft { typed: was, wanted: shown.clone() });
        }
        self.done.retain(|d| d.at < at);
        if self.done.len() > 60 {
            self.done.remove(0);
        }
        self.done.push(Done { at, typed, shown, refused: None, by_hand });
    }

    /// The word before the current one, as it was typed and as it stands now, if one plain space
    /// lies between them and the person has not decided about it themselves.
    pub fn previous(&self) -> Option<engine::Before<'_>> {
        let before = self.split().0.strip_suffix(' ')?;
        let d = self.done.last()?;
        let at = d.at.checked_sub(self.cut)?;
        let plain = |w: &str| !w.is_empty() && !w.contains(char::is_whitespace);
        (d.refused.is_none() && !d.by_hand && before.get(at..)? == d.shown && plain(&d.typed) && plain(&d.shown))
            .then_some(engine::Before { typed: &d.typed, shown: &d.shown })
    }

    /// The space just typed: the second one in a row after a word.
    pub fn second_space(&self) -> bool {
        self.text.strip_suffix(' ').is_some_and(|t| t.ends_with(|c: char| !c.is_whitespace())) && !self.inside()
    }

    /// The cursor stands inside the text typed before.
    pub fn inside(&self) -> bool {
        self.trip.is_some()
    }

    /// The text as it is now, for comparing later.
    pub fn trip(&self) -> Trip {
        let mut words = vec![];
        // The lines above are only context: in a chat they are sent and gone from the field.
        let mut at = self.line();
        for w in self.text[at..].split_whitespace() {
            at += self.text[at..].find(w).unwrap_or(0);
            // The first word may be only the end of one.
            if at > 0 || !self.unsure && self.cut == 0 {
                let done = self.done.iter().find(|d| d.at == self.cut + at && d.shown == w);
                words.push((w.to_string(), done.map_or(w, |d| &d.typed).to_string()));
            }
            at += w.len();
        }
        Trip { words: words.split_off(words.len().saturating_sub(80)) }
    }

    /// Where the last line begins.
    fn line(&self) -> usize {
        self.text.rfind('\n').map_or(0, |i| i + 1)
    }

    fn go_back(&mut self) {
        if self.trip.is_none() {
            self.trip = Some(self.trip());
            self.last = None;
            self.open = None;
            self.draft = None;
            self.keep_refusals();
        }
    }

    /// Arrow left. False when the cursor leaves the text we know.
    pub fn left(&mut self) -> bool {
        if self.text.is_empty() || self.text.ends_with('\n') {
            return false;
        }
        self.go_back();
        self.version += 1;
        let c = self.text.pop().unwrap_or(' ');
        self.after.insert(0, c);
        true
    }
    /// Arrow right.
    pub fn right(&mut self) -> bool {
        if self.after.is_empty() {
            return false;
        }
        self.version += 1;
        let c = self.after.remove(0);
        self.text.push(c);
        self.arrived();
        true
    }
    /// The Delete key.
    pub fn delete(&mut self) -> bool {
        if self.after.is_empty() {
            return false;
        }
        self.version += 1;
        self.after.remove(0);
        self.arrived();
        true
    }
    fn arrived(&mut self) {
        if self.after.is_empty() {
            self.settle();
        }
    }

    /// Back at the end of the text: what did the person change there?
    pub fn settle(&mut self) -> bool {
        let Some(trip) = self.trip.take() else { return false };
        self.version += 1;
        let after = std::mem::take(&mut self.after);
        self.text.push_str(&after);
        self.lessons.extend(trip.changed(&self.text[self.line()..]));
        self.judged = self.text.len();
        true
    }

    /// Words changed by hand: known at once.
    pub fn changes(&mut self) -> Vec<Lesson> {
        std::mem::take(&mut self.lessons)
    }

    fn keep_refusals(&mut self) {
        let mut v = vec![];
        for d in self.done.drain(..) {
            if let Some(offered) = d.refused {
                v.push(Lesson::Returned { typed: d.typed, offered });
            } else if d.typed != d.shown {
                v.push(Lesson::Accepted { typed: d.typed, wanted: d.shown });
            }
        }
        self.lessons.extend(v);
    }

    /// What can be learned from the text now that it is finished.
    pub fn lessons(&mut self) -> Vec<Lesson> {
        self.settle();
        self.keep_refusals();
        std::mem::take(&mut self.lessons)
    }

    /// Ctrl+Backspace: the last word goes as a whole. False when it is not clear what went.
    pub fn erase_word(&mut self) -> bool {
        let t = self.text.trim_end_matches(' ');
        let start = engine::token::chunk_start(t);
        let word = &t[start..];
        if word.is_empty() || self.text.len() - t.len() > 1 || !word.chars().all(char::is_alphanumeric) {
            return false;
        }
        for _ in 0..self.text[start..].chars().count() {
            self.backspace();
        }
        true
    }

    pub fn push(&mut self, c: char) {
        self.version += 1;
        if let Some(l) = &mut self.last {
            l.fresh = false;
        }
        self.text.push(c);
        if self.text.len() > KEEP * 4 {
            let cut = self.text.len() - KEEP * 2;
            let cut = (cut..self.text.len()).find(|&i| self.text.is_char_boundary(i)).unwrap_or(0);
            self.text.drain(..cut);
            self.cut += cut;
            self.judged = self.judged.saturating_sub(cut);
            self.from_start = false;
            self.last = self.last.take().filter(|l| l.at >= cut).map(|l| Applied { at: l.at - cut, ..l });
        }
    }

    pub fn backspace(&mut self) {
        self.version += 1;
        let (before, chunk) = self.split();
        let at = self.cut + before.len();
        // A finished word gone back into is remembered as a whole already.
        if !chunk.is_empty() && !self.inside() && self.open.is_none() {
            let finished = self.done.last().is_some_and(|d| d.at == at);
            let longer = self.draft.as_ref().is_none_or(|d| d.0 != at || d.1.len() < chunk.len());
            if !finished && longer {
                self.draft = Some((at, chunk.to_string()));
            }
        }
        match self.text.pop() {
            None if self.inside() => return self.lose(false),
            // In a chat the line above is already sent, in an editor the lines join: unknown.
            Some('\n') => return self.lose(false),
            None => {
                self.from_start = false;
                self.unsure = true;
            }
            _ => {}
        }
        self.judged = self.judged.min(self.text.len());
        if let Some(l) = &mut self.last {
            l.fresh = false;
            if self.text.len() < l.at + l.now.len() {
                self.last = None;
            }
        }
        let end = self.cut + self.text.len();
        while self.done.last().is_some_and(|d| end < d.at + d.shown.len()) {
            self.more |= self.open.is_some();
            self.open = self.done.pop();
        }
        if self.open.as_ref().is_some_and(|o| end < o.at) {
            self.open = None;
            self.more = true;
        }
        // Back inside a word that was already finished: look at it again when it ends.
        let (before, _) = self.split();
        self.judged = self.judged.min(before.len());
    }

    /// Replace the current chunk (and `back` characters before it). Returns the screen edit.
    /// The last replacement began where the message begins: it deleted everything there is.
    pub fn replaced_at_start(&self) -> bool {
        self.from_start() && self.cut == 0 && self.last.as_ref().is_some_and(|l| l.at == 0)
    }

    pub fn replace(&mut self, back: usize, with: &str) -> Edit {
        let (before, _) = self.split();
        let at = before.char_indices().rev().take(back).last().map_or(before.len(), |(i, _)| i);
        let was = self.text[at..].to_string();
        let edit = diff(&was, with);
        self.text.truncate(at);
        self.text.push_str(with);
        self.version += 1;
        self.judged = self.text.len();
        let saved = (edit.delete + edit.insert.chars().count()) as u32;
        self.last = Some(Applied { at, was, now: with.to_string(), taken_back: false, fresh: true, restore_layout: None, saved });
        edit
    }

    /// The last word at the cursor, with the spaces after it, put through `change`. It is never
    /// judged again: the person has said how it should look.
    pub fn recase_last(&mut self, change: impl FnOnce(&str) -> String) -> Option<Edit> {
        if self.inside() {
            return None;
        }
        let end = self.text.trim_end_matches(' ').len();
        let at = engine::token::chunk_start(&self.text[..end]);
        if at == end {
            return None;
        }
        let word = &self.text[at..end];
        let new = change(word);
        if new == word {
            return None;
        }
        let edit = diff(&self.text[at..], &format!("{new}{}", &self.text[end..]));
        self.text.replace_range(at..end, &new);
        self.version += 1;
        self.judged = self.text.len();
        if let Some(d) = self.done.iter_mut().find(|d| d.at == self.cut + at) {
            (d.shown, d.by_hand) = (new, true);
        }
        self.last = None;
        Some(edit)
    }

    /// The first word of the text, when it has gone by and the text turns out to begin the field:
    /// the word, and whether it was judged. Only short texts, which can be typed over.
    pub fn late_first(&self) -> Option<(&str, bool)> {
        if self.caught || !self.from_start || self.cut > 0 || self.inside() {
            return None;
        }
        if self.text.contains('\n') || self.text.chars().count() > 60 {
            return None;
        }
        let word = &self.text[..self.text.find(char::is_whitespace)?];
        let done = self.done.first().filter(|d| d.at == 0);
        // Taken back or written by hand: the person has decided.
        if !word.starts_with(char::is_lowercase) || done.is_some_and(|d| d.refused.is_some() || d.by_hand) {
            return None;
        }
        Some((word, done.is_some()))
    }

    /// Put `new` in place of the first word; what was typed after it stays.
    pub fn rewrite_first(&mut self, new: &str) -> Option<Edit> {
        let word = self.late_first()?.0.to_string();
        self.caught = true;
        if word == new {
            return None;
        }
        let end = word.len();
        let now = format!("{new}{}", &self.text[end..]);
        let edit = diff(&self.text, &now);
        let moved = |at: usize| at + new.len() - end;
        self.text = now;
        self.version += 1;
        self.judged = if self.judged >= end { moved(self.judged) } else { new.len() };
        for d in self.done.iter_mut().filter(|d| d.at >= end) {
            d.at = moved(d.at);
        }
        match self.done.first_mut().filter(|d| d.at == 0) {
            Some(d) => d.shown = new.to_string(),
            None => {
                let done = Done { at: 0, typed: word.clone(), shown: new.to_string(), refused: None, by_hand: false };
                self.done.insert(0, done);
            }
        }
        // A later correction stays the one to take back.
        match &mut self.last {
            Some(l) if l.at >= end => l.at = moved(l.at),
            _ => {
                let saved = (edit.delete + edit.insert.chars().count()) as u32;
                let now = new.to_string();
                self.last = Some(Applied { at: 0, was: word, now, taken_back: false, fresh: false, restore_layout: None, saved });
            }
        }
        Some(edit)
    }

    /// The original space is already on screen. Recreate it as a separator, so undo
    /// restores exactly the original words, even for a correction that crossed a space.
    pub fn confirm(&mut self, fix: &engine::Fix) -> Option<Edit> {
        let body = self.text.strip_suffix(' ')?;
        let at = engine::token::chunk_start(body);
        if at == body.len() || self.inside() || body[..at].rsplit('\n').next()?.chars().count() < fix.back {
            return None;
        }
        self.text.pop();
        let mut edit = self.replace(fix.back, &fix.text);
        if let Some(applied) = &mut self.last {
            applied.restore_layout = fix.layout.map(|l| if l == engine::Lang::Ru { engine::Lang::En } else { engine::Lang::Ru });
        }
        self.finished(true);
        self.changes();
        self.push_separator(' ');
        edit.delete += 1;
        edit.insert.push(' ');
        Some(edit)
    }

    /// Text typed by us after the cursor: an accepted suggestion.
    pub fn insert(&mut self, s: &str) {
        for c in s.chars() {
            self.push(c);
        }
        self.mark_judged();
    }

    /// The separator that followed a correction does not make it stale.
    pub fn push_separator(&mut self, c: char) {
        let fresh = self.last.as_ref().is_some_and(|l| l.fresh);
        self.push(c);
        if let Some(l) = &mut self.last {
            l.fresh = fresh;
        }
    }

    /// Put the person's own word back in place of the last correction, or our word again when it was
    /// taken back already. What was typed after it stays.
    pub fn toggle(&mut self) -> Option<(Applied, Edit)> {
        let l = self.last.take()?;
        let end = l.at + l.now.len();
        if self.inside() || self.text.get(l.at..end).is_none_or(|t| t != l.now) {
            return None;
        }
        let after = self.text[end..].to_string();
        let edit = diff(&format!("{}{after}", l.now), &format!("{}{after}", l.was));
        self.text.truncate(l.at);
        self.text.push_str(&l.was);
        self.text.push_str(&after);
        self.version += 1;
        self.judged = self.text.len();
        let at = self.cut + l.at;
        self.done.retain(|d| d.at < at);
        self.done.push(if l.taken_back {
            Done { at, typed: l.now.clone(), shown: l.was.clone(), refused: None, by_hand: true }
        } else {
            Done { at, typed: l.was.clone(), shown: l.was.clone(), refused: Some(l.now.clone()), by_hand: false }
        });
        self.open = None;
        let other = |x| if x == engine::Lang::Ru { engine::Lang::En } else { engine::Lang::Ru };
        self.last = Some(Applied {
            was: l.now.clone(),
            now: l.was.clone(),
            taken_back: !l.taken_back,
            restore_layout: l.restore_layout.map(other),
            fresh: false,
            ..l
        });
        Some((l, edit))
    }

    /// Position of the end of the text that stays valid when old text is cut off.
    pub fn end(&self) -> usize {
        self.cut + self.text.len()
    }
    pub fn since(&self, at: usize) -> &str {
        let i = at.saturating_sub(self.cut).min(self.text.len());
        self.text.get(i..).unwrap_or("")
    }

    /// What was typed after the last correction.
    pub fn since_last(&self) -> &str {
        self.last.as_ref().and_then(|l| self.text.get(l.at + l.now.len()..)).unwrap_or("")
    }

    /// The whole text typed so far.
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Keep the common beginning, retype the rest.
pub fn diff(was: &str, now: &str) -> Edit {
    let same: usize = was.chars().zip(now.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    Edit { delete: was[same..].chars().count(), insert: now[same..].to_string() }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_word_stays_only_in_a_field_that_shows_it() {
        let typed = |text: &str| {
            let mut t = Tracker::new();
            t.lose(true);
            text.chars().for_each(|c| t.push(c));
            t
        };
        // The editing box of a table cell, maybe answering before the last letters.
        let mut t = typed("ghb");
        assert!(t.shown_in("ghb") && t.shown_in("g"));
        // The next box of a code field, or another field altogether.
        assert!(!t.shown_in("") && !t.shown_in("12"));
        // A new cell shows the word alone: what was typed before it is forgotten.
        let mut t = typed("привет g");
        assert!(t.shown_in("g") && t.split() == ("", "g"));
        // The same field shows the old text too.
        let mut t = typed("привет g");
        assert!(t.shown_in("привет g") && t.split() == ("привет ", "g"));
    }

    use super::*;

    fn typed(s: &str) -> Tracker {
        let mut t = Tracker::new();
        t.restart();
        s.chars().for_each(|c| t.push(c));
        t
    }

    #[test]
    fn unicode_spaces_and_undo_across_words() {
        let mut t = typed("тест\u{a0}пр ивет");
        assert_eq!(t.replace(3, "привет").insert, "ивет");
        t.push_separator(' ');
        let (fix, _) = t.toggle().unwrap();
        assert_eq!(fix.was, "пр ивет");
        assert_eq!(t.text(), "тест\u{a0}пр ивет ");
        let mut t = typed("первое\u{202f}второе");
        assert_eq!(t.split().1, "второе");
        assert!(t.erase_word());
        assert_eq!(t.text(), "первое\u{202f}");
    }

    #[test]
    fn the_field_tells_what_we_missed() {
        let ask = |typed: &str, field: Option<&str>, whole: bool| {
            let mut t = Tracker::new();
            t.lose(true);
            t.await_field();
            typed.chars().for_each(|c| t.push(c));
            assert!(!t.ready());
            t.stands_before(field, whole);
            (t.ready(), t.from_start())
        };
        assert_eq!(ask("привет", Some("пр"), true), (true, true));
        assert_eq!(ask("привет", Some(""), true), (true, true));
        // The focus jumped after the first letter: `ривет` is not a word of its own.
        assert_eq!(ask("ривет", Some("п"), true), (false, false));
        assert_eq!(ask("ривет", Some("прив"), true), (false, false));
        assert_eq!(ask("ривет", Some("ну п"), true), (false, false));
        // In the middle of older text.
        assert_eq!(ask("превет", Some("ну пре"), true), (true, false));
        assert_eq!(ask("превет", Some("ну превет"), false), (true, false));
        // A program that does not say is trusted as before.
        assert_eq!(ask("превет", None, false), (true, false));
    }

    /// The ways the first letter of a message lost its capital.
    #[test]
    fn a_message_is_known_to_begin() {
        let letters = |t: &mut Tracker, s: &str| s.chars().for_each(|c| t.push(c));
        // Ctrl+A and Backspace, or typing over the selection.
        let mut t = typed("старое");
        t.emptied();
        assert!(t.from_start() && !t.lost());
        t.await_field();
        letters(&mut t, "я");
        assert!(t.ready() && t.from_start());
        // Erased past the beginning: the field is asked again, and its answer is heard.
        let mut t = typed("я");
        t.backspace();
        t.backspace();
        assert!(t.lost() && t.await_field() && t.awaiting());
        letters(&mut t, "я");
        assert!(!t.ready());
        t.stands_before(Some(""), true);
        assert!(!t.awaiting() && t.ready() && t.from_start());
        // A click to a new line or after the end of a sentence.
        let ask = |typed: &str, field: &str| {
            let mut t = Tracker::new();
            t.lose(true);
            t.await_field();
            typed.chars().for_each(|c| t.push(c));
            t.stands_before(Some(field), true);
            t.from_start()
        };
        assert!(ask("я", "Привет\nя") && ask("", "Привет\n") && ask("я", "Ура! я") && ask("я", "Ты где? я"));
        // In doubt nothing is assumed: mid-sentence, after a dot, or letters that are not there.
        assert!(!ask("я", "Привет, я") && !ask("я", "ул. я") && !ask("я", "Привет!я"));
        assert!(!ask("мир", "Привет миp\n"));
    }

    #[test]
    fn a_message_written_anew_gets_its_capital_again() {
        // Only the word itself erased and typed once more: the person wants it small.
        let mut t = typed("");
        word(&mut t, "я", Some("Я"));
        t.backspace();
        t.backspace();
        assert_eq!(t.rewriting(), Some(("я", "Я")));
        // The whole message erased: a new message, not a refusal.
        let mut t = typed("");
        word(&mut t, "я", Some("Я"));
        word(&mut t, "тут", None);
        (0..6).for_each(|_| t.backspace());
        assert_eq!(t.rewriting(), None);
        assert!(only_capitals("я", "Я") && !only_capitals("превет", "Привет"));
    }

    #[test]
    fn erasing_the_space_changes_nothing() {
        let mut t = typed("");
        word(&mut t, "превет", Some("привет"));
        t.backspace();
        assert_eq!(t.text(), "привет");
        assert!(!t.ready());
        t.push(' ');
        assert!(t.last.is_some());
        // Taken back, then the space again: still the person's own word.
        t.toggle().unwrap();
        assert_eq!(t.text(), "превет ");
        t.backspace();
        assert!(!t.ready());
        t.push(' ');
        assert_eq!(t.text(), "превет ");
        // A letter added makes it a new word.
        t.backspace();
        t.push('и');
        assert!(t.ready());
        // The same for a correction that reached over a space.
        let mut t = typed("пр ивет");
        t.replace(3, "привет");
        t.finished(true);
        t.push_separator(' ');
        t.toggle().unwrap();
        t.backspace();
        assert_eq!(t.text(), "пр ивет");
        assert!(!t.ready());
    }

    /// Windows did not wait and gave the space to the program: the correction steps over it.
    #[test]
    fn a_late_correction_leaves_no_letter_behind() {
        for was in ["привет", "превет"] {
            let mut t = typed(was);
            t.mark_judged();
            t.finished(false);
            t.push_separator(' ');
            let mut screen = format!("{was} ");
            let fix = engine::Fix { back: 0, text: "Привет".into(), layout: None, kind: engine::Kind::Typo };
            let e = t.confirm(&fix).unwrap();
            for _ in 0..e.delete {
                screen.pop();
            }
            screen.push_str(&e.insert);
            assert_eq!((screen.as_str(), t.text()), ("Привет ", "Привет "));
            t.toggle().unwrap();
            assert_eq!(t.text(), format!("{was} "));
        }
    }

    #[test]
    fn back_and_forth() {
        let mut t = typed("ну ");
        word(&mut t, "ghbdtn", Some("привет"));
        t.last.as_mut().unwrap().restore_layout = Some(engine::Lang::En);
        "как".chars().for_each(|c| t.push(c));
        for _ in 0..3 {
            let (l, e) = t.toggle().unwrap();
            assert!(!l.taken_back && l.restore_layout == Some(engine::Lang::En));
            assert_eq!((t.text(), e.insert.as_str()), ("ну ghbdtn как", "ghbdtn как"));
            let (l, e) = t.toggle().unwrap();
            assert!(l.taken_back && l.restore_layout == Some(engine::Lang::Ru));
            assert_eq!((t.text(), e.insert.as_str()), ("ну привет как", "привет как"));
        }
    }

    #[test]
    fn confirmed_change_matches_the_screen_and_is_reversible() {
        for (was, back, now) in [("я првиет ", 0, "привет"), ("я пр ивет ", 3, "привет"), ("я какдела ", 0, "как дела")] {
            let mut t = typed(was);
            let fix = engine::Fix { back, text: now.into(), layout: None, kind: engine::Kind::Typo };
            let edit = t.confirm(&fix).unwrap();
            let mut screen = was.chars().take(was.chars().count() - edit.delete).collect::<String>();
            screen.push_str(&edit.insert);
            assert_eq!(screen, format!("я {now} "));
            assert_eq!(screen, t.text());
            assert!(t.last.as_ref().unwrap().fresh);
            t.toggle().unwrap();
            assert_eq!(t.text(), was);
            assert!(typed(was.trim_end()).confirm(&fix).is_none());
        }
    }

    #[test]
    fn fix_and_undo() {
        let mut t = typed("я првиет");
        assert_eq!(t.split(), ("я ", "првиет"));
        assert_eq!(t.replace(0, "привет"), Edit { delete: 4, insert: "ивет".into() });
        t.push_separator(' ');
        assert!(t.last.as_ref().unwrap().fresh);
        let (a, e) = t.toggle().unwrap();
        assert_eq!(a.was, "првиет");
        assert_eq!(e, Edit { delete: 5, insert: "виет ".into() });
        assert_eq!(t.text(), "я првиет ");
    }

    /// Type a word and finish it, with or without a fix.
    fn word(t: &mut Tracker, w: &str, fix: Option<&str>) {
        w.chars().for_each(|c| t.push(c));
        t.mark_judged();
        if let Some(f) = fix {
            t.replace(0, f);
        }
        t.finished(fix.is_some());
        t.push_separator(' ');
    }

    #[test]
    fn a_refusal_counts_only_if_it_stays() {
        let mut t = typed("");
        word(&mut t, "превед", Some("привет"));
        t.toggle();
        assert_eq!(t.lessons(), [Lesson::Returned { typed: "превед".into(), offered: "привет".into() }]);
        // An accident: the person then fixes the word by hand.
        let mut t = typed("");
        word(&mut t, "првиет", Some("привет"));
        t.toggle();
        (0..5).for_each(|_| t.backspace());
        word(&mut t, "ивет", None);
        let want = Lesson::Rewrote {
            typed: "првиет".into(), offered: "првиет".into(), wanted: "привет".into()
        };
        assert_eq!(t.lessons(), [want]);
    }

    #[test]
    fn own_fixes_are_noticed() {
        let mut t = typed("");
        word(&mut t, "ну", None);
        word(&mut t, "кринжово", Some("кружево"));
        assert!(t.erase_word());
        assert_eq!(t.text(), "ну ");
        assert_eq!(t.rewriting(), Some(("кринжово", "кружево")));
        word(&mut t, "кринжово", None);
        assert_eq!(t.lessons(), [Lesson::Returned { typed: "кринжово".into(), offered: "кружево".into() }]);
        // Erasing everything and writing something else teaches nothing.
        let mut t = typed("");
        word(&mut t, "привет", None);
        word(&mut t, "друг", None);
        (0..12).for_each(|_| t.backspace());
        word(&mut t, "пока", None);
        assert!(t.lessons().iter().all(|l| matches!(l, Lesson::Rewrote { typed, .. } if typed == "привет")));
    }

    fn rewrote(a: &str, b: &str, c: &str) -> Lesson {
        Lesson::Rewrote { typed: a.into(), offered: b.into(), wanted: c.into() }
    }

    #[test]
    fn a_letter_changed_with_the_arrows() {
        let mut t = typed("");
        word(&mut t, "скажи", None);
        word(&mut t, "првед", None);
        word(&mut t, "друг", None);
        (0..8).for_each(|_| assert!(t.left()));
        assert!(t.inside() && !t.ready());
        t.backspace();
        t.push('в');
        t.push('и');
        t.delete();
        t.push('е');
        assert!(t.changes().is_empty());
        (0..20).take_while(|_| t.right()).count();
        assert!(!t.inside());
        assert_eq!(t.text(), "скажи првиед друг ");
        assert_eq!(t.changes(), [rewrote("првед", "првед", "првиед")]);
        assert_eq!(typed("раньше\nа тут").trip(), typed("а тут").trip());
        // The text goes on as if nothing had happened.
        "првиет".chars().for_each(|c| t.push(c));
        assert!(t.ready());
        assert_eq!(t.split(), ("скажи првиед друг ", "првиет"));
    }

    #[test]
    fn a_word_erased_before_it_was_finished() {
        let mut t = typed("ну првие");
        (0..5).for_each(|_| t.backspace());
        word(&mut t, "привет", None);
        assert_eq!(t.changes(), [Lesson::Draft { typed: "првие".into(), wanted: "привет".into() }]);
        word(&mut t, "друг", None);
        assert!(t.changes().is_empty());
    }

    #[test]
    fn our_word_changed_with_the_arrows() {
        let mut t = typed("");
        word(&mut t, "эта", None);
        word(&mut t, "кринж", Some("крыж"));
        (0..5).for_each(|_| assert!(t.left()));
        (0..4).for_each(|_| assert!(t.delete()));
        "кринж".chars().for_each(|c| t.push(c));
        // Sent right away, without going back to the end.
        let l = t.lessons();
        assert!(l.contains(&rewrote("кринж", "крыж", "кринж")), "{l:?}");
        assert_eq!(t.text(), "эта кринж ");
    }

    #[test]
    fn only_corrections_are_lessons() {
        let trip = |s: &str| typed(s).trip();
        let t = trip("ну привет как дила");
        assert_eq!(t.changed("ну привет как дела"), [rewrote("дила", "дила", "дела")]);
        assert_eq!(t.changed("ну привет, как дила"), []);
        assert_eq!(t.changed("вчера: ну привет, как дила сегодня"), []);
        assert_eq!(t.changed("ну привет слушай как дела у тебя"), [rewrote("дила", "дила", "дела")]);
        assert_eq!(t.changed(""), []);
        assert_eq!(t.changed("совсем другой текст тут"), []);
        assert_eq!(trip("првиет").changed("привет"), [rewrote("првиет", "првиет", "привет")]);
        assert_eq!(trip("првиет").changed("привет друг мой"), []);
    }

    #[test]
    fn undo_after_more_text() {
        let mut t = typed("првиет");
        t.replace(0, "привет");
        t.push_separator(' ');
        "как".chars().for_each(|c| t.push(c));
        assert!(!t.last.as_ref().unwrap().fresh);
        let (_, e) = t.toggle().unwrap();
        assert_eq!(e, Edit { delete: 8, insert: "виет как".into() });
    }

    #[test]
    fn the_word_before_can_be_looked_at_again() {
        let see = |t: &Tracker| t.previous().map(|b| (b.typed.to_string(), b.shown.to_string()));
        let pair = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        let mut t = typed("");
        word(&mut t, "превед", Some("привет"));
        "ка".chars().for_each(|c| t.push(c));
        assert_eq!(see(&t), pair("превед", "привет"));
        // The previous word is changed together with this one: both stay known.
        t.mark_judged();
        t.replace(7, "приветы как");
        t.finished(true);
        t.push_separator(' ');
        assert_eq!(see(&t), pair("ка", "как"));
        assert_eq!(t.done[0], Done { at: 0, typed: "превед".into(), shown: "приветы".into(), refused: None, by_hand: false });
        // Taken back: hands off.
        t.toggle().unwrap();
        assert_eq!(see(&t), None);
        // Written once more by the person after our fix.
        let mut t = typed("");
        word(&mut t, "кринжово", Some("кружево"));
        assert!(t.erase_word());
        word(&mut t, "кринжово", None);
        assert_eq!(see(&t), None);
        // A comma put before the word.
        let mut t = typed("");
        word(&mut t, "знаю", None);
        "что".chars().for_each(|c| t.push(c));
        t.mark_judged();
        t.replace(1, ", что");
        t.finished(true);
        assert_eq!(t.done[0].shown, "знаю,");
        t.push_separator(' ');
        assert_eq!((t.text(), see(&t)), ("знаю, что ", pair("что", "что")));
        assert!(t.second_space());
        t.push(' ');
        assert!(!t.second_space() && see(&t).is_none());
    }

    #[test]
    fn layout_takes_previous_word() {
        let mut t = typed("z gjitk");
        assert_eq!(t.replace(2, "я пошел"), Edit { delete: 7, insert: "я пошел".into() });
        assert_eq!(t.text(), "я пошел");
    }

    #[test]
    fn unsure_word_is_left_alone() {
        let mut t = Tracker::new();
        "вет".chars().for_each(|c| t.push(c));
        assert!(!t.ready());
        t.push(' ');
        "првиет".chars().for_each(|c| t.push(c));
        assert!(t.ready());
        t.mark_judged();
        t.push(',');
        assert!(!t.ready());
    }

    #[test]
    fn a_word_replaced_at_the_start_of_a_message_is_told_apart() {
        for (typed, start) in [("nice", true), ("so nice", false)] {
            let mut t = Tracker::new();
            t.lose(true);
            t.emptied();
            typed.chars().for_each(|c| t.push(c));
            t.replace(0, "Nice");
            assert_eq!(t.replaced_at_start(), start, "{typed}");
        }
    }

    /// A click into a field of a browser, which answers late, in part or not at all.
    fn clicked_into(letters: &str) -> Tracker {
        let mut t = Tracker::new();
        t.lose(true);
        t.await_field();
        letters.chars().for_each(|c| t.push(c));
        t
    }

    #[test]
    fn a_slow_browser_gets_the_capital_after_the_word() {
        // The word has gone by unjudged; then the field says that it began with it.
        let mut t = clicked_into("привет ");
        assert_eq!(t.late_first(), None);
        t.stands_before(Some("привет "), true);
        assert_eq!(t.late_first(), Some(("привет", false)));
        let mut screen = t.text().to_string();
        "как".chars().for_each(|c| {
            t.push(c);
            screen.push(c);
        });
        let e = t.rewrite_first("Привет").unwrap();
        (0..e.delete).for_each(|_| _ = screen.pop());
        screen.push_str(&e.insert);
        assert_eq!((screen.as_str(), t.text()), ("Привет как", "Привет как"));
        assert!(t.ready() && t.from_start());
        // Once only, and it can be taken back.
        assert_eq!(t.late_first(), None);
        t.toggle().unwrap();
        assert_eq!((t.text(), t.late_first()), ("привет как", None));
        // An answer read before the last letters arrived says the same.
        let mut t = clicked_into("привет ");
        t.stands_before(Some("прив"), true);
        assert!(t.late_first().is_some());
        // An empty field may hold a line break or a hard space.
        for field in ["\n", "\u{a0}"] {
            let mut t = clicked_into("пр");
            t.stands_before(Some(field), true);
            assert!(t.ready() && t.from_start(), "{field:?}");
        }
    }

    #[test]
    fn the_middle_of_a_field_gets_no_capital() {
        // The click was into older text and the answer is late, partial or absent.
        let answers: [(Option<&str>, bool); 5] = [
            (None, false),
            (Some("давно написано и привет "), false),
            (Some("ну привет "), true),
            (Some("привет "), false),
            (Some(""), false),
        ];
        for (field, whole) in answers {
            let mut t = clicked_into("привет ");
            t.stands_before(field, whole);
            assert!(!t.from_start() && t.late_first().is_none(), "{field:?}");
        }
        // No answer at all.
        let t = clicked_into("привет ");
        assert!(!t.from_start() && t.late_first().is_none() && !t.ready());
        // An arrow or a click in the middle of typing assumes nothing either.
        let mut t = Tracker::new();
        t.lose(false);
        t.assume_start();
        assert!(!t.from_start());
    }

    #[test]
    fn a_field_reached_by_tab_begins_a_sentence_until_it_says_otherwise() {
        let tabbed = || {
            let mut t = Tracker::new();
            t.lose(true);
            t.assume_start();
            t.await_field();
            "привет".chars().for_each(|c| t.push(c));
            t
        };
        // Judged at once, with or without an answer.
        assert!(tabbed().ready() && tabbed().from_start());
        for (field, whole) in [(None, false), (Some(""), false), (Some("при"), true)] {
            let mut t = tabbed();
            t.stands_before(field, whole);
            assert!(t.ready() && t.from_start(), "{field:?}");
        }
        // The field shows text before the cursor: not the start after all.
        let mut t = tabbed();
        t.stands_before(Some("ну и привет"), true);
        assert!(!t.from_start());
    }

    #[test]
    fn a_word_the_person_took_back_gets_no_late_capital() {
        let mut t = clicked_into("");
        word(&mut t, "превет", Some("привет"));
        t.toggle().unwrap();
        t.stands_before(Some("превет "), true);
        assert_eq!(t.late_first(), None);
        // A fix made before the answer keeps its undo when the capital comes later.
        let mut t = clicked_into("");
        word(&mut t, "ну", None);
        word(&mut t, "превет", Some("привет"));
        t.stands_before(Some("ну привет "), true);
        t.rewrite_first("Ну").unwrap();
        assert_eq!(t.last.as_ref().unwrap().was, "превет");
        t.toggle().unwrap();
        assert_eq!(t.text(), "Ну превет ");
    }

    #[test]
    fn backspace_into_old_word_reopens_it() {
        let mut t = typed("привет");
        t.mark_judged();
        t.push(' ');
        t.backspace();
        t.backspace();
        assert!(t.ready());
        for _ in 0..9 {
            t.backspace();
        }
        t.push('а');
        assert!(!t.ready());
    }

    #[test]
    fn earlier_messages_stay_as_context() {
        let mut t = typed("я маму");
        t.restart();
        assert!(!t.ready());
        "твою".chars().for_each(|c| t.push(c));
        assert_eq!(t.split(), ("я маму\n", "твою"));
        assert!(t.ready());
        (0..5).for_each(|_| t.backspace());
        assert_eq!(t.text(), "");
    }

    #[test]
    fn long_text_is_trimmed_safely() {
        let mut t = typed("");
        for _ in 0..300 {
            "слово ".chars().for_each(|c| t.push(c));
        }
        "првиет".chars().for_each(|c| t.push(c));
        t.replace(0, "привет");
        for _ in 0..40 {
            t.push('a');
        }
        assert!(t.toggle().is_some());
        assert!(t.text().len() < KEEP * 5);
    }
}
