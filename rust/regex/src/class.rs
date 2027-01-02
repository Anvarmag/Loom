use crate::category;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Class {
    bytes: [u64; 4],
    wide: Wide,
    pub(crate) spans: Option<Spans>,
    pub(crate) literal: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
enum Wide {
    None,
    All,
    Set(Box<Set>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Set {
    pub(crate) categories: u8,
    inverted: bool,
    parts: usize,
    ascii: u128,
    ranges: Vec<(u32, u32)>,
}

const SPANS: usize = 4;

pub(crate) type Spans = [(u8, u8); SPANS];

pub(crate) const DIGIT: &[(u32, u32)] = &[(48, 57)];
pub(crate) const WORD: &[(u32, u32)] = &[(48, 57), (65, 90), (95, 95), (97, 122)];
pub(crate) const SPACE: &[(u32, u32)] = &[(9, 13), (32, 32)];

pub(crate) fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

pub(crate) fn decode(text: &[u8], at: usize) -> (u32, usize) {
    let next = |index: usize| u32::from(text.get(at + index).copied().unwrap_or(0) & 0x3F);
    let lead = u32::from(text[at]);
    match lead {
        0..0x80 => (lead, at + 1),
        0x80..0xE0 => ((lead & 0x1F) << 6 | next(1), at + 2),
        0xE0..0xF0 => ((lead & 0x0F) << 12 | next(1) << 6 | next(2), at + 3),
        _ => ((lead & 0x07) << 18 | next(1) << 12 | next(2) << 6 | next(3), at + 4),
    }
}

pub(crate) fn before(text: &[u8], mut at: usize) -> usize {
    at -= 1;
    while at > 0 && text[at] & 0xC0 == 0x80 {
        at -= 1;
    }
    at
}

pub(crate) fn after(text: &[u8], mut at: usize) -> usize {
    at += 1;
    while at < text.len() && text[at] & 0xC0 == 0x80 {
        at += 1;
    }
    at
}

pub(crate) fn scalars(text: &[u8]) -> usize {
    text.iter().filter(|&&byte| byte & 0xC0 != 0x80).count()
}

pub(crate) fn find_byte(text: &[u8], from: usize, needle: u8) -> Option<usize> {
    let mut at = from;
    let (whole, rest) = text.get(from..)?.as_chunks::<16>();
    for chunk in whole {
        let mut found = 0u16;
        for index in 0..16 {
            found |= u16::from(chunk[index] == needle) << index;
        }
        if found != 0 {
            return Some(at + found.trailing_zeros() as usize);
        }
        at += 16;
    }
    rest.iter().position(|&byte| byte == needle).map(|index| at + index)
}

#[inline]
fn find_const_spans<const N: usize>(text: &[u8], from: usize, spans: [(u8, u8); N]) -> Option<usize> {
    let mut at = from;
    let (chunks, rest) = text.get(from..)?.as_chunks::<32>();
    for chunk in chunks {
        let mut any = 0u8;
        for &byte in chunk {
            let mut hit = 0u8;
            for &(low, width) in &spans {
                hit |= u8::from(byte.wrapping_sub(low) <= width);
            }
            any |= hit;
        }
        if any != 0 {
            return chunk
                .iter()
                .position(|&byte| spans.iter().any(|&(low, width)| byte.wrapping_sub(low) <= width))
                .map(|index| at + index);
        }
        at += 32;
    }
    rest.iter()
        .position(|&byte| spans.iter().any(|&(low, width)| byte.wrapping_sub(low) <= width))
        .map(|index| at + index)
}

pub(crate) fn find_in_spans(text: &[u8], from: usize, spans: Spans) -> Option<usize> {
    let [s0, s1, s2, s3] = spans;
    if s1 == s0 && s2 == s0 && s3 == s0 {
        if s0.1 == 0 {
            return find_byte(text, from, s0.0);
        }
        return find_const_spans(text, from, [s0]);
    }
    if s3 == s0 {
        return find_const_spans(text, from, [s0, s1, s2]);
    }
    find_const_spans(text, from, spans)
}

pub(crate) fn spans_of(bytes: [u64; 4]) -> Option<Spans> {
    let mut out = [(0u8, 0u8); SPANS];
    let mut count = 0usize;
    let mut start = 0usize;
    let mut in_run = false;
    for byte in 0..256usize {
        let set = bytes[byte >> 6] >> (byte & 63) & 1 != 0;
        if set && !in_run {
            if count == SPANS {
                return None;
            }
            start = byte;
            in_run = true;
        } else if !set && in_run {
            out[count] = (start as u8, (byte - 1 - start) as u8);
            count += 1;
            in_run = false;
        }
    }
    if in_run {
        out[count] = (start as u8, (255 - start) as u8);
        count += 1;
    }
    if count == 0 {
        return None;
    }
    for index in count..SPANS {
        out[index] = out[0];
    }
    Some(out)
}

pub(crate) fn has_any(text: &[u8], spans: &Spans) -> bool {
    find_in_spans(text, 0, *spans).is_some()
}

pub(crate) fn find(text: &[u8], from: usize, word: &[u8]) -> Option<usize> {
    let (&first, &last) = (word.first()?, word.last()?);
    if word.len() == 1 {
        return find_byte(text, from, first);
    }
    let (starts, ends) = (text.get(from..)?, text.get(from + word.len() - 1..)?);
    let (whole, rest) = ends.as_chunks::<16>();
    let mut at = from;
    for (starts, ends) in starts.as_chunks::<16>().0.iter().zip(whole) {
        let mut found = 0;
        for index in 0..16 {
            found |= u8::from(starts[index] == first) & u8::from(ends[index] == last);
        }
        if found != 0
            && let Some(index) = (0..16)
                .find(|&index| starts[index] == first && ends[index] == last && text[at + index..].starts_with(word))
        {
            return Some(at + index);
        }
        at += 16;
    }
    (at..at + rest.len()).find(|&at| text[at] == first && text[at..].starts_with(word))
}

impl Set {
    pub(crate) fn new(inverted: bool) -> Set {
        Set { inverted, ..Set::default() }
    }

    pub(crate) fn add(&mut self, low: u32, high: u32) {
        self.parts += 1;
        if low < 128 {
            self.ascii |= u128::MAX << low & u128::MAX >> (127 - high.min(127));
        }
        if high >= 128 {
            self.ranges.push((low, high));
        }
    }

    fn is_listed(&self) -> bool {
        self.categories == 0 && !self.inverted
    }

    fn leads(&self) -> [u64; 2] {
        let lead = |scalar: u32| match scalar {
            0..0x800 => 0xC0 | scalar >> 6,
            0x800..0x1_0000 => 0xE0 | scalar >> 12,
            _ => 0xF0 | scalar >> 18,
        };
        let mut leads = 0u128;
        for &(low, high) in &self.ranges {
            leads |= u128::MAX << (lead(low.max(128)) - 128) & u128::MAX >> (255 - lead(high));
        }
        [leads as u64, (leads >> 64) as u64]
    }
}

impl Class {
    pub(crate) fn new(set: Set) -> Class {
        let ascii = set.ascii | category::ascii(set.categories);
        let is_ascii = set.categories == 0 && set.ranges.is_empty();
        let literal = (is_ascii && !set.inverted && set.parts == 1 && ascii.is_power_of_two())
            .then(|| ascii.trailing_zeros() as u8);
        let ascii = if set.inverted { !ascii } else { ascii };
        let wide = match (is_ascii, set.inverted) {
            (true, false) => Wide::None,
            (true, true) => Wide::All,
            _ => Wide::Set(Box::new(set)),
        };
        Class::with(ascii, wide, literal)
    }

    fn with(ascii: u128, wide: Wide, literal: Option<u8>) -> Class {
        let upper = if wide == Wide::All { !0 } else { 0 };
        let bytes = [ascii as u64, (ascii >> 64) as u64, upper, upper];
        Class { spans: spans_of(bytes), bytes, wide, literal }
    }

    pub(crate) fn has(&self, byte: u8) -> bool {
        self.bytes[usize::from(byte >> 6)] >> (byte & 63) & 1 != 0
    }

    pub(crate) fn frequency(&self) -> u32 {
        let is_mark = self.literal.is_some_and(|byte| byte.is_ascii_punctuation());
        self.bytes.iter().map(|word| word.count_ones()).sum::<u32>() - u32::from(is_mark)
    }

    pub(crate) fn is_wide(&self) -> bool {
        self.wide != Wide::None
    }

    pub(crate) fn has_list(&self) -> bool {
        matches!(&self.wide, Wide::Set(set) if set.is_listed())
    }

    pub(crate) fn has_set(&self) -> bool {
        matches!(self.wide, Wide::Set(_))
    }

    pub(crate) fn accepts_wide(&self, scalar: u32) -> bool {
        match &self.wide {
            Wide::None => false,
            Wide::All => true,
            Wide::Set(set) => {
                let found = set.ranges.iter().any(|&(low, high)| (low..=high).contains(&scalar));
                (found || set.categories != 0 && category::has(set.categories, scalar)) != set.inverted
            }
        }
    }

    pub(crate) fn meets(&self, other: &Class) -> bool {
        self.bytes[0] & other.bytes[0] != 0 || self.bytes[1] & other.bytes[1] != 0 || self.is_wide() && other.is_wide()
    }

    fn starts(&self) -> [u64; 4] {
        let wide = if self.is_wide() { !0 } else { 0 };
        [self.bytes[0], self.bytes[1], wide, wide]
    }

    pub(crate) fn leads(&self) -> [u64; 4] {
        match &self.wide {
            Wide::Set(set) if set.is_listed() => {
                let [low, high] = set.leads();
                [self.bytes[0], self.bytes[1], low, high]
            }
            _ => self.starts(),
        }
    }

    pub(crate) fn union(&self, other: &Class) -> Option<Class> {
        let wide = match (&self.wide, &other.wide) {
            (Wide::All, _) | (_, Wide::All) => Wide::All,
            (Wide::None, wide) | (wide, Wide::None) => wide.clone(),
            (Wide::Set(a), Wide::Set(b)) if !a.inverted && !b.inverted => Wide::Set(Box::new(Set {
                categories: a.categories | b.categories,
                ranges: [&a.ranges[..], &b.ranges[..]].concat(),
                ..Set::default()
            })),
            _ => return None,
        };
        let ascii = |class: &Class| u128::from(class.bytes[0]) | u128::from(class.bytes[1]) << 64;
        Some(Class::with(ascii(self) | ascii(other), wide, None))
    }

    #[inline]
    pub(crate) fn step(&self, text: &[u8], at: usize) -> Option<usize> {
        let byte = *text.get(at)?;
        if byte < 128 {
            return self.has(byte).then_some(at + 1);
        }
        let (scalar, next) = decode(text, at);
        self.accepts_wide(scalar).then_some(next)
    }

    #[inline(never)]
    fn run_far(&self, text: &[u8], mut at: usize) -> usize {
        if self.bytes == [u64::MAX; 4] {
            return text.len();
        }
        if let Some(spans) = self.spans {
            for chunk in text[at..].as_chunks::<32>().0 {
                let mut is_inside = [false; 32];
                for (low, width) in spans {
                    for (inside, byte) in is_inside.iter_mut().zip(chunk) {
                        *inside |= byte.wrapping_sub(low) <= width;
                    }
                }
                if !is_inside.iter().fold(true, |all, inside| all & inside) {
                    break;
                }
                at += 32;
            }
        }
        text[at..].iter().position(|&byte| !self.has(byte)).map_or(text.len(), |index| at + index)
    }

    pub(crate) fn run(&self, text: &[u8], mut at: usize) -> usize {
        loop {
            let near = text.len().min(at + 32);
            at = match text[at..near].iter().position(|&byte| !self.has(byte)) {
                Some(index) => at + index,
                None => self.run_far(text, near),
            };
            match self.wide {
                Wide::Set(_) if at < text.len() && text[at] >= 128 => match self.step(text, at) {
                    Some(next) => at = next,
                    None => return at,
                },
                _ => return at,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(ranges: &[(u8, u8)]) -> [u64; 4] {
        let mut words = [0u64; 4];
        for &(lo, hi) in ranges {
            for byte in lo..=hi {
                words[usize::from(byte >> 6)] |= 1u64 << (byte & 63);
            }
        }
        words
    }

    fn contains(words: [u64; 4], byte: u8) -> bool {
        words[usize::from(byte >> 6)] >> (byte & 63) & 1 != 0
    }

    #[test]
    fn spans_of_matches_bitmap_across_boundaries() {
        assert_eq!(spans_of([0; 4]), None);
        assert_eq!(spans_of([u64::MAX; 4]), Some([(0, 255); SPANS]));
        let cases: &[&[(u8, u8)]] = &[
            &[(0, 0)],
            &[(127, 127)],
            &[(128, 128)],
            &[(255, 255)],
            &[(60, 70)],
            &[(120, 140)],
            &[(190, 200)],
            &[(240, 255)],
            &[(0, 5), (250, 255)],
            &[(9, 13), (32, 32)],
            &[(b'0', b'9'), (b'A', b'Z'), (b'a', b'z')],
            &[(b'0', b'9'), (b'A', b'Z'), (b'_', b'_'), (b'a', b'z')],
        ];
        for ranges in cases {
            let words = bitmap(ranges);
            let spans = spans_of(words).expect("fits in four spans");
            for byte in 0..=255u8 {
                let via_spans = spans.iter().any(|&(low, width)| byte.wrapping_sub(low) <= width);
                assert_eq!(via_spans, contains(words, byte), "{ranges:?} byte={byte}");
            }
        }
        let five = bitmap(&[(1, 1), (3, 3), (5, 5), (7, 7), (9, 9)]);
        assert_eq!(spans_of(five), None);
    }

    #[test]
    fn find_byte_matches_scalar_at_all_offsets() {
        let mut text = vec![b'a'; 80];
        for pos in [0usize, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 79] {
            text.fill(b'a');
            text[pos] = b'!';
            for len in 0..=80 {
                let slice = &text[..len];
                for from in 0..=len + 2 {
                    let expected = slice.get(from..).and_then(|tail| {
                        tail.iter().position(|&b| b == b'!').map(|idx| from + idx)
                    });
                    assert_eq!(find_byte(slice, from, b'!'), expected, "pos={pos} len={len} from={from}");
                }
            }
        }
        for len in 0..=80 {
            assert_eq!(find_byte(&vec![b'a'; len], 0, 255), None);
            assert_eq!(find_byte(&vec![255u8; len], 0, 255), (len > 0).then_some(0));
        }
    }

    #[test]
    fn find_in_spans_matches_scalar_for_one_to_four_spans() {
        let sets: &[&[(u8, u8)]] = &[
            &[(0, 0)],
            &[(255, 255)],
            &[(b'0', b'9')],
            &[(9, 13), (32, 32)],
            &[(0, 3), (252, 255)],
            &[(b'0', b'9'), (b'A', b'Z'), (b'a', b'z')],
            &[(b'0', b'9'), (b'A', b'Z'), (b'_', b'_'), (b'a', b'z')],
            &[(0, 255)],
        ];
        let mut text = vec![b'-'; 96];
        for ranges in sets {
            let words = bitmap(ranges);
            let spans = spans_of(words).expect("fits");
            for &hit in &[ranges[0].0, ranges[ranges.len() - 1].1] {
                for pos in [0usize, 15, 16, 17, 31, 32, 33, 63, 64, 65, 95] {
                    text.fill(b'-');
                    text[pos] = hit;
                    for from in [0usize, 1, 15, 16, 31, 32, 64, 95, 96, 98] {
                        let expected = text.get(from..).and_then(|tail| {
                            tail.iter().position(|&b| contains(words, b)).map(|idx| from + idx)
                        });
                        assert_eq!(
                            find_in_spans(&text, from, spans),
                            expected,
                            "{ranges:?} hit={hit} pos={pos} from={from}"
                        );
                    }
                    assert_eq!(has_any(&text, &spans), true);
                }
            }
            if !contains(words, b'-') {
                text.fill(b'-');
                assert_eq!(find_in_spans(&text, 0, spans), None);
                assert!(!has_any(&text, &spans));
            }
        }
    }

    #[test]
    fn find_single_byte_matches_scalar() {
        let mut text = vec![b'x'; 70];
        for pos in [0usize, 14, 15, 16, 31, 32, 47, 48, 69] {
            text.fill(b'x');
            text[pos] = b'@';
            for from in [0usize, 1, 15, 16, 32, 69, 70, 71] {
                let expected = text.get(from..).and_then(|tail| {
                    tail.iter().position(|&b| b == b'@').map(|idx| from + idx)
                });
                assert_eq!(find(&text, from, b"@"), expected);
            }
        }
    }

    #[test]
    fn search_and_sequence_preserve_unicode_and_ascii_matches() {
        let mixed = format!("{}привет-123 {} !ж9 {} z_9", "abc ".repeat(40), "🚀".repeat(30), "!!! ".repeat(40));
        assert_eq!(crate::find_all(&mixed, r"[а-яА-Я]+-[0-9]+", 8, 0), Some(vec!["привет-123"]));
        assert_eq!(crate::matches(&mixed, r"([а-я]|ё)+[0-9]"), Some(true));
        assert_eq!(crate::find_all(&mixed, r"[A-Za-z0-9_]+", 8, 0).unwrap().last(), Some(&"abc"));
        assert_eq!(crate::find_all(&"!!! --- ".repeat(20), r"[A-Za-z0-9_]+", 8, 0), Some(vec![]));
        let tail_word = format!("{}word_42", "!!! --- ".repeat(20));
        assert_eq!(crate::find_all(&tail_word, r"[A-Za-z0-9_]+", 8, 0), Some(vec!["word_42"]));
        let ws = format!("{}\t\n x", "abcdef".repeat(30));
        assert_eq!(crate::matches(&ws, r"\s+[a-z]"), Some(true));
        assert_eq!(crate::matches(&"abcdef".repeat(30), r"\s+[a-z]"), Some(false));
    }

    #[test]
    fn negated_ascii_classes_excluding_del_keep_non_ascii_bytes() {
        for (pattern, expect_spans) in [
            ("[^\x7f]", true),
            ("[^\x7e-\x7f]", true),
            ("[^\x00-\x7f]", true),
            ("[^a-zA-Z0-9\x7f]", false),
        ] {
            let parsed = crate::pattern::Pattern::parse(pattern).expect("valid pattern");
            let class = &parsed.classes[0];
            assert!(!class.has_set());
            assert_eq!(class.spans.is_some(), expect_spans, "{pattern:?}");
            if let Some(spans) = class.spans {
                for byte in 0..=255u8 {
                    let in_spans = spans.iter().any(|&(low, width)| byte.wrapping_sub(low) <= width);
                    assert_eq!(in_spans, class.has(byte), "{pattern:?} byte={byte}");
                }
                assert!(has_any("é".as_bytes(), &spans), "{pattern:?}");
            }
            assert_eq!(crate::matches("é", pattern), Some(true), "{pattern:?}");
            assert_eq!(
                crate::find_all("\x7f\x7eéa\x7f", pattern, 8, 0).unwrap().contains(&"é"),
                true,
                "{pattern:?}"
            );
            assert_eq!(crate::matches("\x7f", pattern), Some(false), "{pattern:?}");
            assert_eq!(crate::matches(&format!("{}é", "\x7f".repeat(40)), pattern), Some(true), "{pattern:?}");
        }
        assert_eq!(crate::matches(&format!("{}é", "\x7f".repeat(40)), "^[^\x7f]+$"), Some(false));
        assert_eq!(crate::matches(&format!("{}é", "\x7f".repeat(40)), "[^\x7f]+$"), Some(true));
        assert_eq!(crate::find_all(&format!("{}é", "\x7f".repeat(40)), "[^\x7f]+", 8, 0), Some(vec!["é"]));
        assert_eq!(crate::matches(&format!("{}é", "\x7f".repeat(40)), "([^\x7f]|[^\x7e-\x7f])"), Some(true));
        assert_eq!(crate::matches(&format!("{}é", "\x7f".repeat(40)), "([^a-zA-Z0-9\x7f]|Z)"), Some(true));
    }
}
