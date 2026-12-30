//! Reads the details back out of a blank form that was filled in with a PDF reader.

use crate::model::{Details, Field, KINDS};
use lopdf::{Dictionary, Document, Object};
use std::collections::{HashMap, HashSet};

pub const MAX_FILE: usize = 15 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct Imported {
    pub details: Details,
    /// Something was drawn or typed on the page outside the form fields.
    pub extra_marks: bool,
}

const UNRELATED: &str = "This PDF is not the blank form from this app. Please choose the filled-in copy of that form";

pub fn read(bytes: &[u8]) -> Result<Imported, String> {
    if bytes.is_empty() {
        return Err("This file is empty. Please choose the form again".into());
    }
    if bytes.len() > MAX_FILE {
        return Err("This file is larger than 15 MB, so it cannot be the form from this app".into());
    }
    if !bytes[..bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        return Err("This is not a PDF file. Please choose the filled-in form".into());
    }
    let doc = Document::load_mem(bytes)
        .map_err(|e| {
            let e = e.to_string().to_lowercase();
            if e.contains("password") || e.contains("crypt") {
                "This PDF is protected with a password. Please save it without one and try again".to_string()
            } else {
                "This PDF cannot be opened. It may be damaged or only partly saved".to_string()
            }
        })?;
    if doc.trailer.has(b"Encrypt") && doc.is_encrypted() {
        return Err("This PDF is protected with a password. Please save it without one and try again".into());
    }

    let mut found = Found::default();
    if let Some(root) = doc.catalog().ok() {
        if let Some(form) = dict(&doc, root.get(b"AcroForm").ok()) {
            for f in array(&doc, form.get(b"Fields").ok()) {
                walk(&doc, f, "", None, None, 0, &mut found);
            }
        }
    }
    let mut extra_marks = false;
    for (_, id) in doc.get_pages() {
        let Ok(page) = doc.get_dictionary(id) else { continue };
        // Some readers keep the field on the page but drop it from the form's own list.
        for a in array(&doc, page.get(b"Annots").ok()) {
            let Some(d) = dict(&doc, Some(a)) else { continue };
            match d.get(b"Subtype").and_then(|s| s.as_name()).unwrap_or(b"") {
                b"Widget" => {
                    let parent = dict(&doc, d.get(b"Parent").ok());
                    if !d.has(b"Parent") {
                        walk(&doc, a, "", None, None, 0, &mut found);
                    } else if let (Some(p), false) = (parent, d.has(b"T")) {
                        if !p.has(b"Parent") {
                            walk(&doc, d.get(b"Parent").unwrap_or(&Object::Null), "", None, None, 0, &mut found);
                        }
                    }
                }
                b"Link" | b"Popup" => {}
                _ => extra_marks = true,
            }
        }
        // The form itself has no pictures or stamps, so any are additions.
        let res = page.get(b"Resources").ok();
        if dict(&doc, res).and_then(|r| dict(&doc, r.get(b"XObject").ok())).is_some_and(|x| !x.is_empty()) {
            extra_marks = true;
        }
    }

    if found.signed {
        return Err("This PDF carries a digital signature. A new copy made here would lose it, so please keep the signed file as your final copy".into());
    }
    let ours = Field::all().filter(|f| found.values.contains_key(&f.key())).count();
    if ours == 0 {
        let title = dict(&doc, doc.trailer.get(b"Info").ok()).and_then(|i| i.get(b"Title").ok()).map(|t| string(&doc, t)).unwrap_or_default();
        return Err(if title == crate::nda::TITLE {
            "This is already a final PDF, so there is nothing left to finalise".into()
        } else if title.starts_with(crate::nda::TITLE) {
            "This copy no longer has fields that can be read. It was probably printed to PDF. Please use Save or Save as in your PDF reader and choose that file".into()
        } else {
            UNRELATED.into()
        });
    }
    if ours < Field::all().count() {
        return Err("Some fields of the form are missing from this file. Please fill in a fresh copy of the blank form".into());
    }

    let mut details = Details::default();
    for f in Field::all() {
        let mut v = found.values.remove(&f.key()).unwrap_or_default();
        if let Some(k) = KINDS.iter().find(|k| k.eq_ignore_ascii_case(v.trim())) {
            v = k.to_string();
        }
        details.set(f, v);
    }
    Ok(Imported { details: details.cleaned(), extra_marks })
}

#[derive(Default)]
struct Found {
    values: HashMap<String, String>,
    seen: HashSet<lopdf::ObjectId>,
    signed: bool,
}

fn walk(doc: &Document, obj: &Object, prefix: &str, value: Option<&Object>, kind: Option<&[u8]>, depth: usize, out: &mut Found) {
    if depth > 12 {
        return;
    }
    if let Object::Reference(id) = obj {
        if !out.seen.insert(*id) {
            return;
        }
    }
    let Some(d) = dict(doc, Some(obj)) else { return };
    let own = d.get(b"T").map(|t| string(doc, t)).unwrap_or_default();
    let name = match (prefix.is_empty(), own.is_empty()) {
        (_, true) => prefix.to_string(),
        (true, _) => own,
        _ => format!("{prefix}.{own}"),
    };
    let value = d.get(b"V").ok().or(value);
    let kind = d.get(b"FT").ok().and_then(|t| t.as_name().ok()).or(kind);
    if kind == Some(b"Sig") {
        out.signed |= value.is_some_and(|v| dict(doc, Some(v)).is_some());
        return;
    }
    if !name.is_empty() && matches!(kind, Some(b"Tx" | b"Ch")) {
        // A reader may rename the parent, so only the last part is matched.
        let key = name.rsplit('.').next().unwrap_or("").to_string();
        let v = value.map(|v| string(doc, v)).unwrap_or_default();
        let slot = out.values.entry(key).or_default();
        if slot.is_empty() {
            *slot = v;
        }
    }
    for kid in array(doc, d.get(b"Kids").ok()) {
        walk(doc, kid, &name, value, kind, depth + 1, out);
    }
}

fn dict<'a>(doc: &'a Document, obj: Option<&'a Object>) -> Option<&'a Dictionary> {
    match doc.dereference(obj?).ok()?.1 {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn array<'a>(doc: &'a Document, obj: Option<&'a Object>) -> &'a [Object] {
    obj.and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| o.as_array().ok()).map_or(&[], |v| v.as_slice())
}

/// Readers store text as a string, a name, a stream, or a list with one choice.
fn string(doc: &Document, obj: &Object) -> String {
    match doc.dereference(obj).map(|x| x.1) {
        Ok(Object::String(s, _)) => decode(s),
        Ok(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
        Ok(Object::Stream(s)) => decode(&s.decompressed_content_with_limit(100_000).unwrap_or_else(|_| s.content.clone())),
        Ok(Object::Array(a)) if a.len() == 1 && !matches!(a[0], Object::Array(_)) => string(doc, &a[0]),
        _ => String::new(),
    }
}

fn decode(s: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = s[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect();
        strip_escapes(&String::from_utf16_lossy(&units))
    };
    match s {
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => s.iter().map(|&b| pdf_doc_char(b)).collect(),
    }
}

/// A language code may be tucked between escape characters.
fn strip_escapes(s: &str) -> String {
    s.split('\u{1b}').enumerate().filter(|(i, _)| i % 2 == 0).map(|(_, p)| p).collect()
}

fn pdf_doc_char(b: u8) -> char {
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const HIGH: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚', '™', 'ﬁ', 'ﬂ',
        'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{fffd}', '€',
    ];
    match b {
        0x18..=0x1f => LOW[b as usize - 0x18],
        0x80..=0xa0 => HIGH[b as usize - 0x80],
        _ => b as char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{tests::sample, Part};
    use crate::pdf::{self, Now};
    use lopdf::StringFormat;

    const NOW: Now = Now { year: 2026, month: 12, day: 29, hour: 1, minute: 2, second: 3 };

    fn utf16(s: &str) -> Object {
        let b = [0xfe, 0xff].into_iter().chain(s.encode_utf16().flat_map(|u| u.to_be_bytes())).collect();
        Object::String(b, StringFormat::Hexadecimal)
    }

    /// Fills the blank form the way a reader would.
    fn fill(d: &Details, value: impl Fn(&str) -> Object) -> Document {
        let mut doc = Document::load_mem(&pdf::blank(NOW)).unwrap();
        for o in doc.objects.values_mut() {
            let Object::Dictionary(o) = o else { continue };
            let Ok(Object::String(t, _)) = o.get(b"T") else { continue };
            let key = String::from_utf8(t.clone()).unwrap();
            if let Some(f) = Field::all().find(|f| f.key() == key) {
                if !d.get(f).is_empty() {
                    o.set("V", value(d.get(f)));
                }
            }
        }
        doc
    }

    fn save(mut doc: Document) -> Vec<u8> {
        let mut out = vec![];
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn round_trip_with_the_ways_readers_store_text() {
        let want = sample().cleaned();
        // A stream has to be an object of its own.
        let mut streamed = fill(&want, utf16);
        let ids: Vec<_> = streamed.objects.iter().filter(|(_, o)| matches!(o, Object::Dictionary(d) if d.has(b"V"))).map(|(id, _)| *id).collect();
        for id in ids {
            let v = string(&streamed, streamed.get_dictionary(id).unwrap().get(b"V").unwrap());
            let v = streamed.add_object(lopdf::Stream::new(Dictionary::new(), [b"\xef\xbb\xbf", v.as_bytes()].concat()));
            streamed.get_object_mut(id).unwrap().as_dict_mut().unwrap().set("V", v);
        }
        let utf8 = |s: &str| Object::String([b"\xef\xbb\xbf", s.as_bytes()].concat(), StringFormat::Literal);
        for bytes in [save(fill(&want, utf16)), save(streamed), save(fill(&want, utf8))] {
            let got = read(&bytes).unwrap();
            assert_eq!(got.details, want);
            assert!(!got.extra_marks);
        }
        let mut latin = want.clone();
        latin.set(Field::Party(1, Part::Name), "Łukasz €".into());
        let doc = fill(&latin, |s| {
            Object::String(s.chars().map(|c| match c { 'Ł' => 0x95, '€' => 0xa0, '\n' => b'\r', c => c as u32 as u8 }).collect(), StringFormat::Literal)
        });
        assert_eq!(read(&save(doc)).unwrap().details, latin);
    }

    #[test]
    fn fields_missing_from_the_form_list_are_found_on_the_page() {
        let mut doc = fill(&sample(), utf16);
        let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        doc.get_object_mut(root).unwrap().as_dict_mut().unwrap().remove(b"AcroForm");
        assert_eq!(read(&save(doc)).unwrap().details, sample().cleaned());
    }

    #[test]
    fn untouched_and_partly_filled_forms() {
        assert!(read(&pdf::blank(NOW)).unwrap().details.is_blank());
        let mut d = Details::default();
        d.set(Field::Party(0, Part::Name), "Example Widgets".into());
        let got = read(&save(fill(&d, utf16))).unwrap();
        assert_eq!(got.details, d);
        assert!(!got.details.problems([false; 2]).is_empty());
    }

    #[test]
    fn other_files_are_refused_in_plain_words() {
        let msg = |b: &[u8]| read(b).err().unwrap_or_default();
        assert!(msg(b"").contains("empty"));
        assert!(msg(b"PK\x03\x04 a word file").contains("not a PDF"));
        assert!(msg(b"%PDF-1.7 nothing else").contains("cannot be opened"));
        let done = pdf::finished(&sample().finished([false; 2]).unwrap(), [None, None], NOW);
        assert!(msg(&done).contains("already a final PDF"));
        // An unrelated PDF.
        let mut other = Document::load_mem(&done).unwrap();
        let info = other.trailer.get(b"Info").unwrap().as_reference().unwrap();
        other.get_object_mut(info).unwrap().as_dict_mut().unwrap().set("Title", Object::string_literal("Invoice"));
        assert!(msg(&save(other)).contains("not the blank form"));
        // Printed to PDF: the title stays, the fields are gone.
        let mut flat = Document::load_mem(&pdf::blank(NOW)).unwrap();
        flat.objects.retain(|_, o| !matches!(o, Object::Dictionary(d) if d.has(b"T")));
        assert!(msg(&save(flat)).contains("printed to PDF"));
    }

    #[test]
    fn digital_signatures_and_drawings_are_noticed() {
        let mut doc = fill(&sample(), utf16);
        let sig = doc.add_object(lopdf::dictionary! { "Type" => "Sig" });
        let field = doc.add_object(lopdf::dictionary! { "FT" => "Sig", "T" => Object::string_literal("Sig1"), "V" => sig, "Subtype" => "Widget" });
        let ink = doc.add_object(lopdf::dictionary! { "Type" => "Annot", "Subtype" => "Ink" });
        let page = doc.get_pages()[&2];
        let annots = doc.get_object_mut(page).unwrap().as_dict_mut().unwrap().get_mut(b"Annots").unwrap().as_array_mut().unwrap();
        annots.push(ink.into());
        assert!(read(&save(doc.clone())).unwrap().extra_marks);
        let annots = doc.get_object_mut(page).unwrap().as_dict_mut().unwrap().get_mut(b"Annots").unwrap().as_array_mut().unwrap();
        annots.push(field.into());
        assert!(read(&save(doc)).unwrap_err().contains("digital signature"));
    }

    #[test]
    fn damaged_files_never_crash() {
        let good = save(fill(&sample(), utf16));
        let mut seed = 7u32;
        let mut rnd = || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; seed as usize };
        for i in 0..150 {
            let mut b = good.clone();
            for _ in 0..1 + i % 20 {
                let at = rnd() % b.len();
                b[at] = rnd() as u8;
            }
            if i % 3 == 0 {
                b.truncate(rnd() % good.len());
            }
            let _ = read(&b);
        }
    }
}
