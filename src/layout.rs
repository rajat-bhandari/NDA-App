//! Places the agreement on A4 pages. Distances are in points, measured from
//! the top left corner of the page.

use crate::fonts::{width, Font};
use crate::model::{Details, Field, Part};
use crate::nda;

pub const PAGE_W: f32 = 595.28;
pub const PAGE_H: f32 = 841.89;
const LEFT: f32 = 62.0;
const RIGHT: f32 = PAGE_W - LEFT;
const TOP: f32 = 56.0;
const BOTTOM: f32 = PAGE_H - 62.0;
const LABEL_W: f32 = 84.0;
const COL_W: f32 = (RIGHT - LEFT - LABEL_W) / 2.0;

const BODY: f32 = 10.5;
const LEADING: f32 = 13.6;
const CELL: f32 = 10.0;
const CELL_LEADING: f32 = 12.4;

/// A signature at 100 % fits in this box, and may be enlarged to 150 %.
pub const SIGN_W: f32 = 150.0;
pub const SIGN_H: f32 = 42.0;
pub const SIGN_MAX: f32 = 1.5;

pub type Word = Vec<(Font, String)>;

#[derive(Clone, Debug)]
pub enum Item {
    Text { x: f32, y: f32, size: f32, gray: f32, extra: f32, words: Vec<Word> },
    Line { x1: f32, y1: f32, x2: f32, y2: f32, w: f32, gray: f32 },
    Fill { x: f32, y: f32, w: f32, h: f32, gray: f32 },
    Signature { party: usize, x: f32, y: f32, w: f32, h: f32 },
    Input { field: Field, x: f32, y: f32, w: f32, h: f32 },
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub items: Vec<Item>,
}

/// Size of a signature image: pixels, and the enlargement the user picked.
#[derive(Clone, Copy, Debug)]
pub struct SignSize {
    pub w: u32,
    pub h: u32,
    pub scale: f32,
}

impl SignSize {
    /// Printed size in points.
    pub fn printed(self) -> (f32, f32) {
        let (w, h) = (self.w.max(1) as f32, self.h.max(1) as f32);
        let k = (SIGN_W / w).min(SIGN_H / h) * self.scale.clamp(0.4, SIGN_MAX);
        let k = k.min((COL_W - 12.0) / w);
        (w * k, h * k)
    }
}

/// Either the blank form, or finished details with any signatures.
pub enum Content<'a> {
    Blank,
    Final { details: &'a Details, signatures: [Option<SignSize>; 2] },
}

struct TextLine {
    words: Vec<Word>,
    natural: f32,
    last: bool,
}

/// Turns `**bold**` markup into words made of pieces in one font each.
fn words(text: &str, base: Font) -> Vec<Word> {
    let mut out: Vec<Word> = vec![vec![]];
    for (i, part) in text.split("**").enumerate() {
        let font = if i % 2 == 1 { Font::Bold } else { base };
        for (j, w) in part.split(' ').enumerate() {
            if j > 0 {
                out.push(vec![]);
            }
            if !w.is_empty() {
                out.last_mut().unwrap().push((font, w.to_string()));
            }
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

fn plain(text: &str, font: Font) -> Vec<Word> {
    text.split(' ').filter(|w| !w.is_empty()).map(|w| vec![(font, w.to_string())]).collect()
}

fn word_width(w: &Word, size: f32) -> f32 {
    w.iter().map(|(f, s)| width(*f, size, s)).sum()
}

/// Splits a word that is wider than a whole line.
fn split_long(word: Word, size: f32, max: f32) -> Vec<Word> {
    if word_width(&word, size) <= max {
        return vec![word];
    }
    let (mut out, mut cur, mut used): (Vec<Word>, Word, f32) = (vec![], vec![], 0.0);
    for (font, text) in word {
        for c in text.chars() {
            let cw = width(font, size, c.encode_utf8(&mut [0; 4]));
            if used + cw > max && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                used = 0.0;
            }
            match cur.last_mut() {
                Some((f, s)) if *f == font => s.push(c),
                _ => cur.push((font, c.to_string())),
            }
            used += cw;
        }
    }
    out.push(cur);
    out
}

fn wrap(input: Vec<Word>, size: f32, max: f32) -> Vec<TextLine> {
    let space = width(Font::Regular, size, " ");
    let mut lines: Vec<TextLine> = vec![];
    let mut cur = TextLine { words: vec![], natural: 0.0, last: false };
    for w in input.into_iter().flat_map(|w| split_long(w, size, max)) {
        let ww = word_width(&w, size);
        if !cur.words.is_empty() && cur.natural + space + ww > max + 0.01 {
            lines.push(std::mem::replace(&mut cur, TextLine { words: vec![], natural: 0.0, last: false }));
        }
        if !cur.words.is_empty() {
            cur.natural += space;
        }
        cur.natural += ww;
        cur.words.push(w);
    }
    if !cur.words.is_empty() {
        lines.push(cur);
    }
    if let Some(l) = lines.last_mut() {
        l.last = true;
    }
    lines
}

/// Wraps a filled-in value, keeping its own line breaks.
fn wrap_value(text: &str, font: Font, size: f32, max: f32) -> Vec<TextLine> {
    text.lines().flat_map(|l| wrap(plain(l, font), size, max)).collect()
}

struct Builder {
    pages: Vec<Page>,
    y: f32,
}

impl Builder {
    fn put(&mut self, item: Item) {
        self.pages.last_mut().unwrap().items.push(item);
    }

    fn new_page(&mut self) {
        self.pages.push(Page::default());
        self.y = TOP;
    }

    fn text(&mut self, x: f32, y: f32, size: f32, gray: f32, words: Vec<Word>) {
        self.put(Item::Text { x, y, size, gray, extra: 0.0, words });
    }

    /// A justified paragraph, with an optional label hanging to its left.
    fn para(&mut self, text: &str, x: f32, label: Option<(f32, &str, Font)>, after: f32) {
        let max = RIGHT - x;
        let lines = wrap(words(text, Font::Regular), BODY, max);
        let n = lines.len();
        for (i, l) in lines.into_iter().enumerate() {
            // Never leave one line of a paragraph alone at the foot or head of a page.
            let need = if (i == 0 && n > 1) || (n > 2 && i + 2 == n) { 2.0 } else { 1.0 };
            if self.y + need * LEADING > BOTTOM {
                self.new_page();
            }
            let y = self.y + BODY;
            if let (0, Some((lx, t, f))) = (i, label) {
                self.text(lx, y, BODY, 0.0, plain(t, f));
            }
            let gaps = l.words.len().saturating_sub(1) as f32;
            let extra = if l.last || gaps == 0.0 { 0.0 } else { ((max - l.natural) / gaps).min(9.0) };
            self.put(Item::Text { x, y, size: BODY, gray: 0.0, extra, words: l.words });
            self.y += LEADING;
        }
        self.y += after;
    }

    fn rule(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.put(Item::Line { x1, y1, x2, y2, w: 0.6, gray: 0.55 });
    }

    fn cell_text(&mut self, x: f32, y: f32, lines: Vec<TextLine>) {
        for (i, l) in lines.into_iter().enumerate() {
            self.text(x, y + CELL + i as f32 * CELL_LEADING, CELL, 0.0, l.words);
        }
    }

    fn input(&mut self, field: Field, x: f32, y: f32, w: f32, h: f32) {
        self.put(Item::Fill { x, y, w, h, gray: 0.945 });
        self.put(Item::Input { field, x, y, w, h });
    }

    /// The table of party details.
    fn details(&mut self, content: &Content) {
        const PAD: f32 = 5.0;
        let xs = [LEFT, LEFT + LABEL_W, LEFT + LABEL_W + COL_W, RIGHT];
        let top = self.y;

        // Effective date, across both columns.
        let h = 21.0;
        self.text(LEFT + PAD, self.y + 14.0, CELL, 0.0, plain("Effective Date", Font::Bold));
        match content {
            Content::Blank => {
                self.input(Field::EffectiveDate, xs[1] + 3.0, self.y + 3.0, COL_W - 6.0, h - 6.0);
                self.text(xs[2] + PAD, self.y + 14.0, 9.0, 0.35, plain("Write the month in words, like 10 April 2026", Font::Regular));
            }
            Content::Final { details, .. } => {
                self.text(xs[1] + PAD, self.y + 14.0, CELL, 0.0, plain(&details.effective_date, Font::Regular))
            }
        }
        self.y += h;
        let date_bottom = self.y;
        self.rule(LEFT, self.y, RIGHT, self.y);

        let h = 19.0;
        self.put(Item::Fill { x: LEFT, y: self.y + 0.3, w: RIGHT - LEFT, h: h - 0.6, gray: 0.9 });
        for p in 0..2 {
            self.text(xs[p + 1] + PAD, self.y + 13.2, CELL, 0.0, plain(["First Party", "Second Party"][p], Font::Bold));
        }
        self.y += h;

        for (part, label, blank_h) in [
            (Part::Name, "Name", 33.0),
            (Part::Kind, "Type of party", 21.0),
            (Part::Address, "Address", 70.0),
            (Part::Email, "Email", 21.0),
        ] {
            self.rule(LEFT, self.y, RIGHT, self.y);
            self.text(LEFT + PAD, self.y + 14.0, CELL, 0.0, plain(label, Font::Bold));
            let mut h: f32 = blank_h;
            match content {
                Content::Blank => {
                    for p in 0..2 {
                        self.input(Field::Party(p, part), xs[p + 1] + 3.0, self.y + 3.0, COL_W - 6.0, h - 6.0);
                    }
                }
                Content::Final { details, .. } => {
                    let font = if part == Part::Name { Font::Bold } else { Font::Regular };
                    let cells = [0, 1].map(|p| wrap_value(details.get(Field::Party(p, part)), font, CELL, COL_W - 2.0 * PAD));
                    h = cells.iter().map(|c| c.len()).max().unwrap_or(1).max(1) as f32 * CELL_LEADING + 8.6;
                    for (p, c) in cells.into_iter().enumerate() {
                        self.cell_text(xs[p + 1] + PAD, self.y + 4.0, c);
                    }
                }
            }
            self.y += h;
        }
        let bottom = self.y;
        self.rule(LEFT, top, RIGHT, top);
        self.rule(LEFT, bottom, RIGHT, bottom);
        self.rule(LEFT, top, LEFT, bottom);
        self.rule(RIGHT, top, RIGHT, bottom);
        self.rule(xs[1], top, xs[1], bottom);
        self.rule(xs[2], date_bottom, xs[2], bottom);
        self.y += 12.0;
    }

    /// Two signing columns, always kept together on one page.
    fn signing(&mut self, content: &Content) {
        const GAP: f32 = 26.0;
        const SPACE: f32 = SIGN_H * SIGN_MAX + 6.0;
        const FIELD_X: f32 = 64.0;
        let col = (RIGHT - LEFT - GAP) / 2.0;
        let rows = [(Part::Signatory, "Name"), (Part::Designation, "Designation"), (Part::SignedOn, "Date")];

        // Measure first.
        let mut names: [Vec<TextLine>; 2] = [vec![], vec![]];
        let mut values: Vec<[Vec<TextLine>; 2]> = vec![];
        if let Content::Final { details, .. } = content {
            names = [0, 1].map(|p| wrap_value(&details.parties[p].name, Font::Regular, CELL, col));
            for (part, _) in rows {
                values.push([0, 1].map(|p| wrap_value(details.get(Field::Party(p, part)), Font::Regular, CELL, col - FIELD_X)));
            }
        }
        let name_h = names.iter().map(|n| n.len()).max().unwrap_or(0) as f32 * CELL_LEADING;
        let row_h = |i: usize| -> f32 {
            let lines = values.get(i).map_or(1, |v| v[0].len().max(v[1].len()).max(1));
            (lines as f32 * CELL_LEADING + 6.0).max(21.0)
        };
        let closing = wrap(words(nda::CLOSING, Font::Regular), BODY, RIGHT - LEFT).len() as f32 * LEADING + 10.0;
        let total = closing + 16.0 + name_h + SPACE + 8.0 + row_h(0) + row_h(1) + row_h(2);
        if self.y + total > BOTTOM {
            self.new_page();
        }
        self.para(nda::CLOSING, LEFT, None, 10.0);

        let top = self.y;
        let mut names = names.into_iter();
        for p in 0..2 {
            let x = LEFT + p as f32 * (col + GAP);
            self.text(x, top + 11.0, BODY, 0.0, plain(["For the First Party", "For the Second Party"][p], Font::Bold));
            self.cell_text(x, top + 15.0, names.next().unwrap_or_default());
            let base = top + 16.0 + name_h + SPACE;
            if let Content::Final { signatures, .. } = content {
                if let Some(s) = signatures[p] {
                    let (w, h) = s.printed();
                    self.put(Item::Signature { party: p, x: x + 4.0, y: base - h - 1.0, w, h });
                }
            }
            self.put(Item::Line { x1: x, y1: base, x2: x + col, y2: base, w: 0.7, gray: 0.0 });
            self.text(x, base + 9.5, 8.0, 0.35, plain("Signature", Font::Regular));
            let mut y = base + 14.0;
            for (i, (part, label)) in rows.into_iter().enumerate() {
                let h = row_h(i);
                self.text(x, y + 13.0, CELL, 0.0, plain(label, Font::Bold));
                match content {
                    Content::Blank => self.input(Field::Party(p, part), x + FIELD_X, y + 2.0, col - FIELD_X, h - 5.0),
                    Content::Final { details, .. } => {
                        let v = details.get(Field::Party(p, part));
                        if v.is_empty() {
                            // Left to be written by hand.
                            self.put(Item::Line { x1: x + FIELD_X, y1: y + 15.0, x2: x + col, y2: y + 15.0, w: 0.5, gray: 0.3 });
                        } else {
                            self.cell_text(x + FIELD_X, y + 3.0, wrap_value(v, Font::Regular, CELL, col - FIELD_X));
                        }
                    }
                }
                y += h;
            }
            self.y = y;
        }
    }
}

pub fn build(content: &Content) -> Vec<Page> {
    let mut b = Builder { pages: vec![Page::default()], y: TOP };
    let title = nda::TITLE.to_uppercase();
    let size = 15.0;
    b.text((PAGE_W - width(Font::Bold, size, &title)) / 2.0, b.y + 14.0, size, 0.0, plain(&title, Font::Bold));
    b.y += 32.0;
    b.para(nda::OPENING, LEFT, None, 8.0);
    b.details(content);

    const TEXT_X: f32 = LEFT + 20.0;
    const POINT_X: f32 = TEXT_X + 20.0;
    for (i, c) in nda::CLAUSES.iter().enumerate() {
        let number = format!("{}.", i + 1);
        let lead = format!("**{}.** {}", c.heading, c.text);
        // Keep a lead-in such as "Each Party shall:" with its first points.
        if !c.points.is_empty() && b.y + 4.0 * LEADING > BOTTOM {
            b.new_page();
        }
        b.para(&lead, TEXT_X, Some((LEFT, &number, Font::Bold)), if c.points.is_empty() { 5.0 } else { 1.5 });
        for (j, point) in c.points.iter().enumerate() {
            let letter = format!("({})", (b'a' + j as u8) as char);
            let last = j + 1 == c.points.len() && c.tail.is_empty();
            b.para(point, POINT_X, Some((TEXT_X, &letter, Font::Regular)), if last { 5.0 } else { 1.0 });
        }
        if !c.tail.is_empty() {
            b.para(c.tail, TEXT_X, None, 5.0);
        }
    }
    b.y += 5.0;
    b.signing(content);

    let n = b.pages.len();
    for (i, page) in b.pages.iter_mut().enumerate() {
        let y = PAGE_H - 34.0;
        let mut foot = |x: f32, t: &str| {
            page.items.push(Item::Text { x, y, size: 8.5, gray: 0.35, extra: 0.0, words: plain(t, Font::Regular) })
        };
        foot(LEFT, nda::TITLE);
        let t = format!("Page {} of {n}", i + 1);
        foot(RIGHT - width(Font::Regular, 8.5, &t), &t);
    }
    b.pages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::sample;

    fn check_inside(pages: &[Page]) {
        for p in pages {
            for i in &p.items {
                if let Item::Text { x, y, size, extra, words, .. } = i {
                    let gaps = words.len().saturating_sub(1) as f32;
                    let w: f32 = words.iter().map(|w| word_width(w, *size)).sum::<f32>()
                        + gaps * (width(Font::Regular, *size, " ") + extra);
                    assert!(x + w <= RIGHT + 0.5, "too wide: {words:?}");
                    assert!(*y <= PAGE_H - 30.0 && *x >= LEFT - 0.1);
                }
            }
        }
    }

    #[test]
    fn blank_form_has_each_field_once_and_fits_two_pages() {
        let pages = build(&Content::Blank);
        assert_eq!(pages.len(), 2);
        check_inside(&pages);
        let mut keys: Vec<String> = pages.iter().flat_map(|p| &p.items)
            .filter_map(|i| if let Item::Input { field, .. } = i { Some(field.key()) } else { None }).collect();
        let mut want: Vec<String> = Field::all().map(|f| f.key()).collect();
        keys.sort();
        want.sort();
        assert_eq!(keys, want);
    }

    #[test]
    fn longest_allowed_values_stay_inside_the_page() {
        for pat in ["Wide Words Here ", "W"] {
            let mut d = sample();
            for f in Field::all().filter(|f| !f.is_date()) {
                d.set(f, pat.repeat(400).chars().take(f.max_len()).collect());
            }
            let s = Some(SignSize { w: 900, h: 50, scale: 9.0 });
            let pages = build(&Content::Final { details: &d, signatures: [s, s] });
            check_inside(&pages);
            assert!(pages.len() <= 4, "{}", pages.len());
        }
    }

    #[test]
    fn signature_size_is_kept_in_proportion_and_in_its_box() {
        let (w, h) = SignSize { w: 600, h: 200, scale: 1.0 }.printed();
        assert!((w / h - 3.0).abs() < 0.01 && h <= SIGN_H + 0.01);
        let (w, h) = SignSize { w: 10, h: 4000, scale: 99.0 }.printed();
        assert!(h <= SIGN_H * SIGN_MAX + 0.01 && w > 0.0);
    }
}
