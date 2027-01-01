//! Conservative repairs of an accidental space across finished words.
use super::*;

/// Split off one complete, alphabetic word before one literal space. Never look through punctuation,
/// multiple spaces or newlines, which may delimit a name, an abbreviation or typed formatting.
fn prior_word(before: &str, lang: Lang) -> Option<(&str, &str)> {
    let b = before.strip_suffix(' ')?;
    let start = b.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
    let word = &b[start..];
    let letter = if lang == Lang::Ru { is_ru } else { is_en };
    (!word.is_empty() && word.chars().all(letter)).then_some((&b[..start], word))
}

fn moved_space<'a>(left: &str, right: &'a str) -> Option<(String, &'a str)> {
    let (prefix, right) = right.split_at(right.chars().next()?.len_utf8());
    // Only move one letter away from a short function word, and keep a lookahead word.
    matches!(right, "в" | "к" | "с" | "у" | "о" | "на" | "по" | "за" | "от" | "из" | "до")
        .then(|| (format!("{left}{prefix}"), right))
}

impl Engine {
    /// Two missing spaces. Enumerate dictionary boundaries first, then let the transformer
    /// see each preceding word. Bound the work even on highly ambiguous strings.
    pub(super) fn three_words(
        &mut self,
        tokens: &[u32],
        p: &Place,
        typed: &str,
        me: &Personal,
    ) -> Option<(f32, String)> {
        if !typed.chars().all(is_ru) {
            return None;
        }
        let lookup = |word: &str| {
            let id = self.vocab.id(word)?;
            let count = self.vocab.log_count(id);
            let min = match word.chars().count() {
                1 => 13.,
                2 => 11.,
                _ => 8.5,
            };
            (count >= min
                && self.vocab.flag(id) == 0
                && self.vocab.is_valid(word)
                && !self.vocab.restricted_id(id)
                && self.vocab.habit(word).is_none())
            .then_some((id, count))
        };
        let mut paths = vec![];
        for (i, _) in typed.char_indices().skip(1) {
            let (left, rest) = typed.split_at(i);
            let Some((a, ca)) = lookup(left) else { continue };
            for (j, _) in rest.char_indices().skip(1) {
                let (middle, end) = rest.split_at(j);
                let Some((b, cb)) = lookup(middle) else { continue };
                let Some((c, cc)) = lookup(end) else { continue };
                if ca + cb + cc >= 34. && [left, middle, end].iter().filter(|w| w.chars().count() == 1).count() <= 1 {
                    paths.push((ca + cb + cc, a, b, c));
                }
            }
        }
        paths.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut best = None;
        let mut runner = f32::MIN;
        for (_, a, b, c) in paths.into_iter().take(3) {
            let (x, y, z) = (self.vocab.word(a), self.vocab.word(b), self.vocab.word(c));
            let mut t = tokens.to_vec();
            t.push(a);
            let second = self.place(&t, Some(x.into()), me);
            let mid = self.lp_id(&second, me, b, y);
            if mid < -10. {
                continue;
            }
            t.push(b);
            let third = self.place(&t, Some(y.into()), me);
            let last = self.lp_id(&third, me, c, z);
            if last < -10. || mid + last < -15. {
                continue;
            }
            let score = self.rules.lm_weight * (self.lp_id(p, me, a, x) + mid + last) - self.rules.split_cost - 4.;
            if best.as_ref().is_none_or(|&(s, _)| score > s) {
                if let Some((s, _)) = best {
                    runner = s;
                }
                best = Some((score, format!("{x} {y} {z}")));
            } else {
                runner = runner.max(score);
            }
        }
        best.filter(|(s, _)| *s - runner > 2.5)
    }

    pub(super) fn fix_spacing(&mut self, f: &Field, word: &str, tail: &str, me: &Personal, o: &Options) -> Option<Fix> {
        let lang = word_lang(word)?;
        let letter = if lang == Lang::Ru { is_ru } else { is_en };
        if case_of(word) != Case::Lower || !word.chars().all(letter) {
            return None;
        }
        let (before, left) = prior_word(f.before, lang)?;
        let shape = case_of(left);
        if !matches!(shape, Case::Lower | Case::Title) || before.is_empty() && !f.from_start {
            return None;
        }
        let (a, b) = (fold(left), fold(word));
        let (a_n, b_n) = (a.chars().count(), b.chars().count());
        let clear = |w: &str, min| {
            self.vocab.is_valid(w)
                && self.vocab.id(w).is_some_and(|id| self.vocab.flag(id) == 0 && self.vocab.log_count(id) >= min)
        };
        let a_valid = self.known(me, &a);
        let b_valid = self.known(me, &b);

        // Ordinary pairs of valid words never get joined, even if their concatenation is a word.
        let decision = if !a_valid || !b_valid {
            // One letter torn off a word, `п ривет`: only a letter that is no word of its own.
            let torn = lang == Lang::Ru && a_n == 1 && b_n >= 3 && !b_valid && !"абвжикосуя".contains(&a);
            if a_n + b_n > 22 || a_n.min(b_n) < 2 && !torn {
                return None;
            }
            let joined = format!("{a}{b}");
            if !clear(&joined, 10.0) {
                return None;
            }
            let gain = self.spacing_score(f, before, &[&joined], me).0 - self.spacing_score(f, before, &[&a, &b], me).0;
            (gain >= if a_valid || b_valid { 10.0 } else { 6.0 }).then(|| {
                let typed = format!("{left}{word}");
                let text = if o.yo && !typed.contains(['ё', 'Ё']) {
                    self.vocab.yo(&joined).map_or(typed.clone(), |y| recase(y, &typed))
                } else {
                    typed
                };
                (before, left.len() + 1, text)
            })
        } else if lang == Lang::Ru && shape == Case::Lower && (2..=3).contains(&a_n) && b_n >= 3 {
            // "прост она улице": neither "прост" nor "она" alone is a typo. Only reconsider the
            // boundary when the next word supports a more likely reading. The original and
            // alternative paths contain the same number of words, so compare their full scores.
            let (prefix, prev) = prior_word(before, lang)?;
            if !matches!(case_of(prev), Case::Lower | Case::Title) || prefix.is_empty() && !f.from_start {
                return None;
            }
            let x = fold(prev);
            let (new_left, new_right) = moved_space(&x, &a)?;
            if !(3..=12).contains(&x.chars().count())
                || !self.vocab.is_valid(&x)
                || !clear(&new_left, 10.0)
                || !clear(new_right, 11.5)
            {
                return None;
            }
            let (repaired, repaired_next) = self.spacing_score(f, prefix, &[&new_left, new_right, &b], me);
            let (typed, typed_next) = self.spacing_score(f, prefix, &[&x, &a, &b], me);
            (repaired - typed >= 9.0 && repaired_next - typed_next >= 1.5).then(|| {
                let (moved, remains) = left.split_at(left.chars().next().unwrap().len_utf8());
                (prefix, prev.len() + 1 + left.len() + 1, format!("{prev}{moved} {remains} {word}"))
            })
        } else {
            None
        };
        let (prefix, bytes, mut text) = decision?;
        let context = Field { before: prefix, ..*f };
        let original = &f.before[f.before.len() - bytes..];
        if original.chars().next().is_some_and(char::is_uppercase) || o.capitals && self.sentence_start(&context) {
            text = title(&text);
        }
        let back = original.chars().count();
        text.push_str(tail);
        Some(Fix { back, text, kind: Kind::Split, layout: None })
    }

    fn spacing_score(&mut self, f: &Field, before: &str, words: &[&str], me: &Personal) -> (f32, f32) {
        let (mut tokens, mut prev) = self.tokens(&Field { before, ..*f });
        let (mut score, mut last) = (0.0, 0.0);
        for w in words {
            let p = self.place(&tokens, prev.take(), me);
            last = self.lp(&p, me, w);
            score += last;
            tokens.push(self.vocab.id(w).unwrap_or(UNK));
            prev = Some(w.to_string());
        }
        (score, last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::{Sec, write};

    // A tiny dictionary and fixed logits test the real correction pipeline without model.bin.
    fn fixture() -> Engine {
        let words =
            ["из", "кинг", "комната", "на", "она", "пар", "паркинг", "привет", "прост", "просто", "улице", "ушла"];
        let mut offsets = vec![0u32];
        for w in words {
            offsets.push(offsets.last().unwrap() + w.len() as u32);
        }
        let n = FIRST_WORD as usize + words.len();
        let mut bias = vec![-12.0f32; n];
        let mut emb = vec![0; n * 8];
        for (i, w) in words.iter().enumerate() {
            let row = FIRST_WORD as usize + i;
            bias[FIRST_WORD as usize + i] = match *w {
                "привет" => 8.0,
                "просто" | "на" => 4.0,
                "прост" | "она" => -3.0,
                _ => 0.0,
            };
            match *w {
                "на" | "улице" => emb[row * 8] = 3,
                "она" | "ушла" => emb[row * 8 + 1] = 3,
                _ => {}
            }
        }
        let valid = fst::Set::from_iter(words).unwrap().into_fst().into_inner();
        let u32s = |xs: &[u32]| xs.iter().flat_map(|x| x.to_le_bytes()).collect();
        let f32s = |xs: &[f32]| xs.iter().flat_map(|x| x.to_le_bytes()).collect();
        let data = write(&[
            (Sec::Config, u32s(&[n as u32, 8, 0, 1, 0, 16])),
            (Sec::Words, words.join("").into_bytes()),
            (Sec::WordOffsets, u32s(&offsets)),
            (Sec::Flags, vec![0; words.len()]),
            (Sec::LogCount, vec![120; words.len()]),
            (Sec::Sorted, u32s(&(0..words.len() as u32).collect::<Vec<_>>())),
            (Sec::Emb, emb),
            (Sec::EmbScale, f32s(&vec![1.; n])),
            (Sec::Bias, f32s(&bias)),
            (Sec::Dense, f32s(&[0.; 16 * 8].into_iter().chain([1.; 8]).collect::<Vec<_>>())),
            (Sec::Valid, valid),
            (Sec::Trigram, vec![0; 2 * TRI * TRI * TRI]),
        ]);
        Engine::open(Box::leak(data.into_boxed_slice())).unwrap()
    }

    #[test]
    fn restores_accidental_boundaries() {
        let mut e = fixture();
        let o = Options { layout: false, capitals: false, typos: false, ..Options::default() };
        let me = Personal::default();
        let field = |before| Field { before, from_start: true, troll: false };
        let f = e.correct(&field("пр "), "ивет!", &me, &o).unwrap();
        assert_eq!((f.back, f.text, f.kind), (3, "привет!".into(), Kind::Split));
        let f = e.correct(&field("Пр "), "ивет", &me, &o).unwrap();
        assert_eq!((f.back, f.text), (3, "Привет".into()));
        let f = e.correct(&field("прост она "), "улице", &me, &o).unwrap();
        assert_eq!((f.back, f.text, f.kind), (10, "просто на улице".into(), Kind::Split));
        assert!(e.correct(&field("прост "), "она", &me, &o).is_none());
    }

    #[test]
    fn preserves_explicit_or_uncertain_boundaries() {
        let mut e = fixture();
        let o = Options { layout: false, capitals: false, typos: false, ..Options::default() };
        let me = Personal::default();
        let field = |before| Field { before, from_start: true, troll: false };
        for (before, word) in [
            ("пр  ", "ивет"),
            ("пр\n", "ивет"),
            ("пр, ", "ивет"),
            ("пр ", "Ивет"),
            ("пр ", "ivet"),
            ("на ", "улице"),
            ("пар ", "кинг"),
            ("пар ", "Кинг"),
            ("прост, она ", "улице"),
            ("прост она ", "ушла"),
        ] {
            assert!(e.correct(&field(before), word, &me, &o).is_none(), "{before}{word}");
        }
        let off = Options { split: false, ..o.clone() };
        assert!(e.correct(&field("пр "), "ивет", &me, &off).is_none());
        let unknown_start = Field { from_start: false, ..field("пр ") };
        assert!(e.correct(&unknown_start, "ивет", &me, &o).is_none());
    }
}
