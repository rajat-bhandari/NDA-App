//! Writes the laid-out pages as a PDF: a fillable form, or a final PDF/A-2u.

use crate::fonts::{self, Font};
use crate::layout::{self, Item, Page, SignSize, PAGE_H, PAGE_W};
use crate::model::{Details, Field, Part, KINDS};
use crate::nda;
use pdf_writer::types::{
    AnnotationFlags, CidFontType, FieldFlags, FieldType, FontFlags, OutputIntentSubtype, SystemInfo, UnicodeCmap,
};
use pdf_writer::{Content, Date, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use std::collections::BTreeMap;

const ICC: &[u8] = include_bytes!("../assets/sRGB.icc");
const PRODUCER: &str = "NDA Maker";
const SYSTEM: SystemInfo = SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 };

/// Universal time, as shown in the document properties.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// A finished signature picture, not premultiplied.
#[derive(Clone)]
pub struct Signature {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub scale: f32,
}

/// The blank NDA with fields that any PDF reader can fill in.
pub fn blank(now: Now) -> Vec<u8> {
    write(&layout::build(&layout::Content::Blank), None, now)
}

/// The final NDA: no fields, nothing left to edit, PDF/A-2u.
/// `details` must come from [`Details::finished`].
pub fn finished(details: &Details, signatures: [Option<Signature>; 2], now: Now) -> Vec<u8> {
    let sizes = [0, 1].map(|p| signatures[p].as_ref().map(|s| SignSize { w: s.w, h: s.h, scale: s.scale }));
    let pages = layout::build(&layout::Content::Final { details, signatures: sizes });
    write(&pages, Some(signatures), now)
}

/// A file name that every system accepts.
pub fn file_name(details: Option<&Details>) -> String {
    let Some(d) = details else { return "NDA blank form.pdf".into() };
    let part = |s: &str| {
        let s: String = s.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' }).collect();
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        s.chars().take(40).collect::<String>().trim().to_string()
    };
    format!("NDA - {} - {}.pdf", part(&d.parties[0].name), part(&d.parties[1].name))
}

fn zip(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 8)
}

struct FontUse {
    remap: subsetter::GlyphRemapper,
    chars: BTreeMap<u16, char>,
}

impl FontUse {
    fn encode(&mut self, font: Font, text: &str) -> Vec<u8> {
        text.chars()
            .flat_map(|c| {
                let g = self.remap.remap(fonts::glyph(font, c).0);
                self.chars.entry(g).or_insert(c);
                g.to_be_bytes()
            })
            .collect()
    }
}

struct Refs(i32);
impl Refs {
    fn next(&mut self) -> Ref {
        self.0 += 1;
        Ref::new(self.0)
    }
}

const FONT_NAMES: [Name; 2] = [Name(b"F0"), Name(b"F1")];
const SIGN_NAMES: [Name; 2] = [Name(b"S0"), Name(b"S1")];

fn write(pages: &[Page], signatures: Option<[Option<Signature>; 2]>, now: Now) -> Vec<u8> {
    let is_final = signatures.is_some();
    let signatures = signatures.unwrap_or([None, None]);
    let mut refs = Refs(0);
    let mut pdf = Pdf::new();
    pdf.set_version(1, 7);
    pdf.set_binary_marker(b"\xe2\xe3\xcf\xd3");
    let (catalog, tree, info, meta, icc, helv) =
        (refs.next(), refs.next(), refs.next(), refs.next(), refs.next(), refs.next());
    let font_ids = [refs.next(), refs.next()];
    let sign_ids = [refs.next(), refs.next()];
    let page_ids: Vec<Ref> = pages.iter().map(|_| refs.next()).collect();
    let mut used = [0, 1].map(|_| FontUse { remap: subsetter::GlyphRemapper::new(), chars: BTreeMap::new() });
    let mut inputs: Vec<(Ref, usize, Field, Rect)> = vec![];

    for (n, page) in pages.iter().enumerate() {
        let content_id = refs.next();
        let body = zip(&draw(page, &mut used));
        pdf.stream(content_id, &body).filter(Filter::FlateDecode);
        let mut annots = vec![];
        for item in &page.items {
            if let Item::Input { field, x, y, w, h } = item {
                let id = refs.next();
                annots.push((*field, id));
                inputs.push((id, n, *field, Rect::new(*x, PAGE_H - y - h, x + w, PAGE_H - y)));
            }
        }
        // The Tab key follows this order: all of one party, then the other.
        annots.sort_by_key(|(f, _)| Field::all().position(|g| g == *f));

        let mut p = pdf.page(page_ids[n]);
        p.parent(tree).media_box(Rect::new(0.0, 0.0, PAGE_W, PAGE_H)).contents(content_id);
        if !annots.is_empty() {
            p.annotations(annots.into_iter().map(|a| a.1));
        }
        let mut res = p.resources();
        let mut f = res.fonts();
        for (name, id) in FONT_NAMES.iter().zip(font_ids) {
            f.pair(*name, id);
        }
        f.finish();
        let here: Vec<usize> = page.items.iter()
            .filter_map(|i| if let Item::Signature { party, .. } = i { Some(*party) } else { None }).collect();
        if !here.is_empty() {
            let mut x = res.x_objects();
            for p in here {
                x.pair(SIGN_NAMES[p], sign_ids[p]);
            }
        }
    }
    pdf.pages(tree).kids(page_ids.iter().copied()).count(pages.len() as i32);

    for (i, s) in signatures.iter().enumerate() {
        if let Some(s) = s {
            write_signature(&mut pdf, &mut refs, sign_ids[i], s);
        }
    }
    for (i, font) in [Font::Regular, Font::Bold].into_iter().enumerate() {
        write_font(&mut pdf, &mut refs, font_ids[i], font, &used[i]);
    }

    let field_ids: Vec<Ref> = {
        let mut v: Vec<_> = inputs.iter().map(|(id, _, f, _)| (Field::all().position(|g| g == *f), *id)).collect();
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    };
    for (id, page, field, rect) in &inputs {
        let ap = refs.next();
        write_input(&mut pdf, *id, ap, helv, page_ids[*page], *field, *rect);
    }

    let title = if is_final { nda::TITLE.to_string() } else { format!("{} (blank form)", nda::TITLE) };
    pdf.document_info(info)
        .title(TextStr(&title))
        .creator(TextStr(PRODUCER))
        .producer(TextStr(PRODUCER))
        .creation_date(
            Date::new(now.year).month(now.month).day(now.day).hour(now.hour).minute(now.minute).second(now.second)
                .utc_offset_hour(0).utc_offset_minute(0),
        );
    let xmp = xmp(&title, now, is_final);
    pdf.metadata(meta, xmp.as_bytes());

    if is_final {
        let data = zip(ICC);
        pdf.icc_profile(icc, &data).n(3).filter(Filter::FlateDecode);
    } else {
        pdf.type1_font(helv).base_font(Name(b"Helvetica")).encoding_predefined(Name(b"WinAnsiEncoding"));
    }

    let mut c = pdf.catalog(catalog);
    c.pages(tree).metadata(meta).lang(TextStr("en"));
    c.viewer_preferences().display_doc_title(true);
    if is_final {
        c.output_intents()
            .push()
            .subtype(OutputIntentSubtype::PDFA)
            .output_condition_identifier(TextStr("sRGB"))
            .info(TextStr("sRGB"))
            .registry_name(TextStr("http://www.color.org"))
            .dest_output_profile(icc);
    } else {
        let mut form = c.form();
        form.fields(field_ids);
        form.default_appearance(Str(b"/Helv 0 Tf 0 g"));
        form.default_resources().fonts().pair(Name(b"Helv"), helv);
    }
    c.finish();

    // An identifier that depends on the content and the time.
    let mut hash = 0x6c62272e07bb014262b821756295c58du128;
    for b in pdf.as_bytes() {
        hash = (hash ^ *b as u128).wrapping_mul(0x0000000001000000000000000000013b);
    }
    let id = hash.to_be_bytes().to_vec();
    pdf.set_file_id((id.clone(), id));
    pdf.finish()
}

fn draw(page: &Page, used: &mut [FontUse; 2]) -> Vec<u8> {
    let mut c = Content::new();
    for item in &page.items {
        match item {
            Item::Fill { x, y, w, h, gray } => {
                c.set_fill_gray(*gray).rect(*x, PAGE_H - y - h, *w, *h).fill_nonzero();
            }
            Item::Line { x1, y1, x2, y2, w, gray } => {
                c.set_stroke_gray(*gray).set_line_width(*w).move_to(*x1, PAGE_H - y1).line_to(*x2, PAGE_H - y2).stroke();
            }
            Item::Signature { party, x, y, w, h } => {
                c.save_state().transform([*w, 0.0, 0.0, *h, *x, PAGE_H - y - h]).x_object(SIGN_NAMES[*party]).restore_state();
            }
            Item::Input { .. } => {}
            Item::Text { x, y, size, gray, extra, words } => {
                // Join neighbouring pieces in the same font, spaces included.
                let mut runs: Vec<(Font, Vec<String>)> = vec![];
                for (i, w) in words.iter().enumerate() {
                    for (j, (font, s)) in w.iter().enumerate() {
                        if i > 0 && j == 0 {
                            // The space goes with the text before it; what follows starts a new piece.
                            runs.last_mut().unwrap().1.last_mut().unwrap().push(' ');
                        }
                        match runs.last_mut() {
                            Some((f, pieces)) if f == font && j == 0 => pieces.push(s.clone()),
                            Some((f, pieces)) if f == font => pieces.last_mut().unwrap().push_str(s),
                            _ => runs.push((*font, vec![s.clone()])),
                        }
                    }
                }
                c.begin_text().set_fill_gray(*gray).next_line(*x, PAGE_H - y);
                for (font, pieces) in runs {
                    c.set_font(FONT_NAMES[font as usize], *size);
                    let mut tj = c.show_positioned();
                    let mut items = tj.items();
                    for p in pieces {
                        items.show(Str(&used[font as usize].encode(font, &p)));
                        // Regular and bold spaces are equally wide in this family.
                        if *extra != 0.0 && p.ends_with(' ') {
                            items.adjust(-extra * 1000.0 / size);
                        }
                    }
                }
                c.end_text();
            }
        }
    }
    c.finish().into_vec()
}

fn write_font(pdf: &mut Pdf, refs: &mut Refs, id: Ref, font: Font, used: &FontUse) {
    let (cid, desc, file, cmap) = (refs.next(), refs.next(), refs.next(), refs.next());
    let face = fonts::face(font);
    let k = 1000.0 / face.units_per_em() as f32;
    let base = match font {
        Font::Regular => "NDAAAA+LiberationSerif",
        Font::Bold => "NDAAAB+LiberationSerif-Bold",
    };
    let base = Name(base.as_bytes());

    pdf.type0_font(id).base_font(base).encoding_predefined(Name(b"Identity-H")).descendant_font(cid).to_unicode(cmap);

    let mut f = pdf.cid_font(cid);
    f.subtype(CidFontType::Type2).base_font(base).system_info(SYSTEM).font_descriptor(desc).default_width(0.0);
    f.cid_to_gid_map_predefined(Name(b"Identity"));
    let widths = used.remap.remapped_gids().map(|g| face.glyph_hor_advance(ttf_parser::GlyphId(g)).unwrap_or(0) as f32 * k);
    f.widths().consecutive(0, widths);
    f.finish();

    let b = face.global_bounding_box();
    pdf.font_descriptor(desc)
        .name(base)
        .flags(FontFlags::SYMBOLIC | FontFlags::SERIF)
        .bbox(Rect::new(b.x_min as f32 * k, b.y_min as f32 * k, b.x_max as f32 * k, b.y_max as f32 * k))
        .italic_angle(0.0)
        .ascent(face.ascender() as f32 * k)
        .descent(face.descender() as f32 * k)
        .cap_height(face.capital_height().unwrap_or(1341) as f32 * k)
        .stem_v(if font == Font::Bold { 140.0 } else { 80.0 })
        .font_file2(file);

    let data = subsetter::subset(fonts::DATA[font as usize], 0, &used.remap).expect("built-in font");
    let len = data.len();
    pdf.stream(file, &zip(&data)).filter(Filter::FlateDecode).pair(Name(b"Length1"), len as i32);

    let mut map = UnicodeCmap::new(Name(b"Custom"), SYSTEM);
    for (g, c) in &used.chars {
        map.pair(*g, *c);
    }
    pdf.stream(cmap, &zip(&map.finish())).filter(Filter::FlateDecode);
}

fn write_signature(pdf: &mut Pdf, refs: &mut Refs, id: Ref, s: &Signature) {
    let mask = refs.next();
    let rgb: Vec<u8> = s.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let alpha: Vec<u8> = s.rgba.chunks_exact(4).map(|p| p[3]).collect();
    let (rgb, alpha) = (zip(&rgb), zip(&alpha));
    let mut x = pdf.image_xobject(id, &rgb);
    x.width(s.w as i32).height(s.h as i32).bits_per_component(8).s_mask(mask);
    x.filter(Filter::FlateDecode);
    x.color_space().device_rgb();
    x.finish();
    let mut m = pdf.image_xobject(mask, &alpha);
    m.width(s.w as i32).height(s.h as i32).bits_per_component(8);
    m.filter(Filter::FlateDecode);
    m.color_space().device_gray();
}

fn write_input(pdf: &mut Pdf, id: Ref, ap: Ref, helv: Ref, page: Ref, field: Field, rect: Rect) {
    let mut c = Content::new();
    c.begin_marked_content(Name(b"Tx")).end_marked_content();
    let c = c.finish();
    let mut x = pdf.form_xobject(ap, &c);
    x.bbox(Rect::new(0.0, 0.0, rect.x2 - rect.x1, rect.y2 - rect.y1));
    x.resources().fonts().pair(Name(b"Helv"), helv);
    x.finish();

    let tip = match field {
        Field::EffectiveDate => "Effective date, with the month in words, like 10 April 2026".to_string(),
        Field::Party(p, part) => {
            let hint = match part {
                Part::SignedOn => " (with the month in words, like 10 April 2026)",
                Part::Kind => " (choose from the list or type your own)",
                Part::Signatory | Part::Designation => " (may be left empty by an individual)",
                _ => "",
            };
            format!("{}: {}{hint}", ["First Party", "Second Party"][p], part.label())
        }
    };
    let key = field.key();
    let mut f = pdf.form_field(id);
    f.partial_name(TextStr(&key)).alternate_name(TextStr(&tip));
    match field {
        Field::Party(_, Part::Kind) => {
            f.field_type(FieldType::Choice).field_flags(FieldFlags::COMBO | FieldFlags::EDIT | FieldFlags::DO_NOT_SPELL_CHECK);
            f.choice_options().options(KINDS.map(TextStr));
        }
        Field::Party(_, Part::Name | Part::Address) => {
            f.field_type(FieldType::Text)
                .field_flags(FieldFlags::MULTILINE | FieldFlags::DO_NOT_SPELL_CHECK)
                .text_max_len(field.max_len() as i32);
        }
        _ => {
            f.field_type(FieldType::Text)
                .field_flags(FieldFlags::DO_NOT_SPELL_CHECK)
                .text_max_len(field.max_len() as i32);
        }
    }
    // Fixed size where text wraps; elsewhere the reader shrinks long text to fit.
    let da: &[u8] = match field {
        Field::Party(_, Part::Name | Part::Address) => b"/Helv 9.5 Tf 0 g",
        Field::EffectiveDate | Field::Party(_, Part::SignedOn) => b"/Helv 9.5 Tf 0 g",
        _ => b"/Helv 0 Tf 0 g",
    };
    f.vartext_default_appearance(Str(da));
    let mut a = f.into_annotation();
    a.rect(rect).flags(AnnotationFlags::PRINT).page(page);
    a.appearance().normal().stream(ap);
}

fn xmp(title: &str, now: Now, is_final: bool) -> String {
    let date = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00",
        now.year, now.month, now.day, now.hour, now.minute, now.second
    );
    let pdfa = if is_final {
        "<pdfaid:part>2</pdfaid:part><pdfaid:conformance>U</pdfaid:conformance>"
    } else {
        ""
    };
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\
<dc:format>application/pdf</dc:format>\
<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{title}</rdf:li></rdf:Alt></dc:title>\
<dc:language><rdf:Bag><rdf:li>en</rdf:li></rdf:Bag></dc:language>\
<xmp:CreatorTool>{PRODUCER}</xmp:CreatorTool><xmp:CreateDate>{date}</xmp:CreateDate>\
<pdf:Producer>{PRODUCER}</pdf:Producer>{pdfa}\
</rdf:Description></rdf:RDF></x:xmpmeta>\n<?xpacket end=\"r\"?>"
    )
}
