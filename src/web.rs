//! The page: form, signature editor, downloads. All work happens in the browser.

use crate::date::{Date, DateError};
use crate::layout::{SignSize, SIGN_MAX};
use crate::model::{clean, Details, Field, Part, Problem, KINDS};
use crate::pdf::{self, Now, Signature};
use crate::signature::{self, Edit, Source};
use crate::{fonts, import};
use image::RgbaImage;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{
    Blob, BlobPropertyBag, Document, Element, Event, File, HtmlElement, HtmlInputElement, HtmlSelectElement,
    HtmlTextAreaElement, KeyboardEvent, PointerEvent, Url, Window,
};

const OTHER: &str = "Other";
const PARTY: [&str; 2] = ["First Party", "Second Party"];
/// A second click this soon (milliseconds) is taken as a double click.
const DOUBLE_CLICK: f64 = 1200.0;

struct Sign {
    source: Source,
    edit: Edit,
    history: Vec<Edit>,
    /// The question about the background has been answered.
    answered: bool,
    /// Turned picture for the current settings, before trimming.
    preview: RgbaImage,
    visible: bool,
    sliding: bool,
    urls: [String; 2],
}

struct Drag {
    party: usize,
    corner: Option<usize>,
    from: (f64, f64),
    start: Edit,
}

#[derive(Default)]
struct State {
    signs: [Option<Sign>; 2],
    /// Fields the user has left, whose mistakes may now be shown.
    touched: HashSet<Field>,
    /// Download was pressed, so everything missing is pointed out.
    attempted: bool,
    /// Dates in an opened form that could not be placed in a date box.
    unread: HashMap<Field, String>,
    drag: Option<Drag>,
    last_url: String,
    last_download: f64,
    saved: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn window() -> Window {
    web_sys::window().expect("window")
}

fn doc() -> Document {
    window().document().expect("document")
}

fn el(id: &str) -> Element {
    doc().get_element_by_id(id).unwrap_or_else(|| panic!("missing element {id}"))
}

fn show(id: &str, on: bool) {
    let e = el(id);
    if on {
        let _ = e.remove_attribute("hidden");
    } else {
        let _ = e.set_attribute("hidden", "");
    }
}

fn text(id: &str, value: &str) {
    let e = el(id);
    // Leaving unchanged text alone keeps screen readers quiet.
    if e.text_content().as_deref() != Some(value) {
        e.set_text_content(Some(value));
    }
}

fn style(e: &Element, name: &str, value: &str) {
    let _ = e.unchecked_ref::<HtmlElement>().style().set_property(name, value);
}

#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys_error(&info.to_string());
        if let Some(note) = window().document().and_then(|d| d.get_element_by_id("notice")) {
            note.set_class_name("note bad");
            let _ = note.remove_attribute("hidden");
            note.set_text_content(Some("Something went wrong in the app. Please copy anything you need from the form, then reload the page."));
        }
    }));
    build_page();
    listen();
    // A browser may put earlier entries back after a reload.
    refresh();
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn web_sys_error(s: &str);
}

// ---------------------------------------------------------------- the page

fn field_html(f: Field) -> String {
    let id = f.key();
    let control = match f {
        _ if f.is_date() => format!(r#"<input id="{id}" name="{id}" type="date" min="2000-01-01" max="2100-12-31" autocomplete="off" aria-describedby="{id}_hint {id}_msg">"#),
        Field::Party(_, Part::Address) => format!(r#"<textarea id="{id}" name="{id}" rows="3" autocomplete="off" aria-describedby="{id}_msg"></textarea>"#),
        Field::Party(p, Part::Kind) => {
            let options: String = KINDS.iter().map(|k| format!("<option>{k}</option>")).collect();
            format!(
                r#"<select id="{id}" name="{id}" autocomplete="off" aria-describedby="{id}_msg"><option value="">Choose one</option>{options}<option value="{OTHER}">Other (type it)</option></select>
<input class="other" id="{id}_other" name="{id}_other" type="text" autocomplete="off" aria-label="Type of party, in your own words, {}" hidden>"#,
                PARTY[p]
            )
        }
        Field::Party(_, Part::Email) => format!(r#"<input id="{id}" name="{id}" type="text" inputmode="email" autocapitalize="off" autocorrect="off" spellcheck="false" placeholder="name@example.com" autocomplete="off" aria-describedby="{id}_msg">"#),
        _ => format!(r#"<input id="{id}" name="{id}" type="text" autocomplete="off" aria-describedby="{id}_hint {id}_msg">"#),
    };
    let hint = match f {
        Field::EffectiveDate => "The day the agreement starts.",
        Field::Party(_, Part::SignedOn) => "Needed only if you add a signature picture. Otherwise leave it empty to sign and date by hand.",
        _ => "",
    };
    format!(
        r#"<div class="field" id="{id}_box"><label for="{id}">{} <span class="opt" id="{id}_opt"></span></label>{control}<p class="hint" id="{id}_hint">{hint}</p><p class="msg" id="{id}_msg"></p></div>"#,
        f.label()
    )
}

fn slider(p: usize, name: &str, label: &str, min: i32, max: i32) -> String {
    format!(
        r#"<div class="slider" id="s{p}_{name}_box"><label for="s{p}_{name}"><span>{label}</span><output id="s{p}_{name}_out"></output></label><input type="range" id="s{p}_{name}" data-slide="{name}" data-party="{p}" min="{min}" max="{max}" step="1" autocomplete="off"></div>"#
    )
}

fn sign_html(p: usize) -> String {
    let b = |act: &str, label: &str, class: &str| format!(r#"<button type="button" class="{class}" id="s{p}_{act}" data-act="{act}" data-party="{p}">{label}</button>"#);
    let corners: String = ["Top left", "Top right", "Bottom left", "Bottom right"].iter().enumerate()
        .map(|(i, n)| format!(r#"<button type="button" class="corner" data-corner="{i}" data-party="{p}" aria-label="{n} corner of the trim box. Move with the arrow keys"></button>"#)).collect();
    format!(
        r#"<div class="sign"><h3>Signature <span class="opt">(optional)</span></h3>
<div id="s{p}_empty"><p class="hint">Add a photo or scan of the signature, or leave a blank line to sign by hand.</p><div class="row">{pick}</div></div>
<input type="file" id="s{p}_file" data-party="{p}" accept="image/png,image/jpeg,image/webp" aria-label="Signature picture, {party}">
<p class="msg" id="s{p}_msg" role="alert"></p>
<div id="s{p}_editor" hidden>
<div class="ask" id="s{p}_ask"><p><strong>Remove the background of this signature?</strong></p><p class="hint">This clears the paper and shadows and keeps only the ink.</p><div class="row">{yes}{no}</div></div>
<div class="stagebox"><div class="stage checks"><img id="s{p}_img" alt="Signature picture being edited"><div class="shade"><div class="hole" id="s{p}_hole"></div></div><div class="crop" id="s{p}_crop" data-party="{p}">{corners}</div></div></div>
<p class="hint">Drag the corners to keep only the signature.</p>
<div class="row">{left}{right}{trim}{undo}</div>
<div class="row" id="s{p}_bgrow">{bg}</div>
{strength}{darkness}{tilt}{scale}
<p class="label">How it will print</p><div class="printed"><img id="s{p}_print" alt="Signature as it will print on the signing line"></div><p class="hint">Signature line</p>
<div class="row">{reset}{replace}{remove}</div>
</div></div>"#,
        party = PARTY[p],
        pick = b("pick", "Add signature picture", ""),
        yes = b("bg_yes", "Yes, remove it", "main"),
        no = b("bg_no", "No, keep it", ""),
        left = b("left", "Turn left", ""),
        right = b("right", "Turn right", ""),
        trim = b("trim", "Trim to ink", ""),
        undo = b("undo", "Undo", ""),
        bg = b("bg", "Remove background", ""),
        strength = slider(p, "strength", "Background clearing", 0, 100),
        darkness = slider(p, "darkness", "Ink darkness", 0, 100),
        tilt = slider(p, "tilt", "Straighten", -20, 20),
        scale = slider(p, "scale", "Printed size", 40, (SIGN_MAX * 100.0) as i32),
        reset = b("reset", "Start again", "plain"),
        replace = b("replace", "Use another picture", "plain"),
        remove = b("remove", "Delete signature", "plain"),
    )
}

fn build_page() {
    let parties: String = (0..2)
        .map(|p| {
            let fields: String = Part::ALL.iter().map(|&f| field_html(Field::Party(p, f))).collect();
            format!(r#"<section class="card" aria-labelledby="h{p}"><h2 id="h{p}">{}</h2>{fields}{}</section>"#, PARTY[p], sign_html(p))
        })
        .collect();
    let html = format!(
        r#"<section class="card ways" aria-labelledby="hw"><h2 id="hw">Two ways to use it</h2>
<p><strong>Blank form:</strong> leave everything below empty and download a PDF that both parties can fill in later.</p>
<p><strong>Final PDF:</strong> fill in the details of both parties here and download the finished agreement, with no fields left to edit.</p>
<div class="line"><button type="button" id="open" data-act="open">Open a filled-in form</button><span>Turns a blank form that was filled in with a PDF reader into the final PDF.</span></div>
<input type="file" id="open_file" accept="application/pdf,.pdf" aria-label="Filled-in form">
</section>
<div id="notice" class="note" role="status" tabindex="-1" hidden></div>
<form id="form" novalidate autocomplete="off">
<section class="card" aria-labelledby="hd"><h2 id="hd">Agreement</h2>{date}</section>
<div class="parties">{parties}</div>
</form>
<details><summary>Good to know</summary>
<p>Your entries and pictures stay on this device. The app sends nothing anywhere and forgets everything when you close or reload the page.</p>
<p>A form that you fill in and save with a PDF reader can still be edited, because the reader decides how it saves. To get a final copy with no fields, use “Open a filled-in form” above and download it again. The final PDF is in PDF/A, a format made for long-term keeping.</p>
<p>Names and addresses print in Latin, Greek and Cyrillic letters, accents included. Please write other scripts in Latin letters.</p>
</details>
<div class="bar"><p><span id="status" role="status"></span> <a id="again" hidden>Save it again</a></p><button type="button" class="plain" id="clear" data-act="clear">Clear all</button><button type="button" class="main" id="download" data-act="download">Download</button></div>"#,
        date = field_html(Field::EffectiveDate),
    );
    el("app").set_inner_html(&html);
}

// ---------------------------------------------------------------- reading and writing the form

fn input_value(id: &str) -> String {
    let e = el(id);
    if let Some(i) = e.dyn_ref::<HtmlInputElement>() {
        i.value()
    } else if let Some(s) = e.dyn_ref::<HtmlSelectElement>() {
        s.value()
    } else if let Some(t) = e.dyn_ref::<HtmlTextAreaElement>() {
        t.value()
    } else {
        String::new()
    }
}

fn set_input(id: &str, value: &str) {
    let e = el(id);
    if let Some(i) = e.dyn_ref::<HtmlInputElement>() {
        i.set_value(value);
    } else if let Some(s) = e.dyn_ref::<HtmlSelectElement>() {
        s.set_value(value);
    } else if let Some(t) = e.dyn_ref::<HtmlTextAreaElement>() {
        t.set_value(value);
    }
}

fn read_form() -> Details {
    let mut d = Details::default();
    for f in Field::all() {
        let key = f.key();
        let mut v = input_value(&key);
        if let Field::Party(_, Part::Kind) = f {
            if v == OTHER {
                v = input_value(&format!("{key}_other"));
            }
        }
        if f.is_date() && v.is_empty() {
            // A date typed only in part has no value yet, but it is not empty.
            if let Some(i) = el(&key).dyn_ref::<HtmlInputElement>() {
                if i.validity().bad_input() {
                    v = "?".into();
                }
            }
        }
        d.set(f, v);
    }
    d
}

fn write_form(d: &Details, unread: &mut HashMap<Field, String>) {
    for f in Field::all() {
        let (key, v) = (f.key(), d.get(f));
        if f.is_date() {
            match Date::parse(v) {
                Ok(date) => set_input(&key, &date.iso()),
                Err(e) => {
                    set_input(&key, "");
                    if !v.is_empty() {
                        let why = if e == DateError::Ambiguous { "could mean two dates" } else { "is not a date this app can read" };
                        unread.insert(f, format!("The form says “{v}”, which {why}. Please choose the date here"));
                    }
                }
            }
        } else if let Field::Party(_, Part::Kind) = f {
            let known = v.is_empty() || KINDS.contains(&v);
            set_input(&key, if known { v } else { OTHER });
            set_input(&format!("{key}_other"), if known { "" } else { v });
        } else {
            set_input(&key, v);
        }
    }
}

/// Mistakes in the form, together with dates that could not be read from an opened file.
fn find_problems(st: &State, d: &Details) -> Vec<Problem> {
    let signed = [st.signs[0].is_some(), st.signs[1].is_some()];
    let mut out = d.problems(signed);
    for (f, m) in &st.unread {
        out.retain(|p| p.field != *f);
        out.push(Problem { field: *f, missing: false, message: m.clone() });
    }
    let order: Vec<Field> = Field::all().collect();
    out.sort_by_key(|p| order.iter().position(|f| *f == p.field));
    out
}

fn sign_problem(s: &Sign) -> Option<&'static str> {
    if !s.answered {
        Some("Please choose whether to remove the background")
    } else if !s.visible {
        Some("Nothing of the signature is left with these settings. Undo the last change or start again")
    } else {
        None
    }
}

fn is_started(st: &State, d: &Details) -> bool {
    let other = (0..2).any(|p| input_value(&Field::Party(p, Part::Kind).key()) == OTHER);
    !d.is_blank() || other || !st.unread.is_empty() || st.signs.iter().any(|s| s.is_some())
}

// ---------------------------------------------------------------- showing the current state

fn refresh() {
    STATE.with_borrow_mut(|st| {
        let d = read_form();
        let started = is_started(st, &d);
        if !started {
            st.touched.clear();
            st.attempted = false;
        }
        let problems = if started { find_problems(st, &d) } else { vec![] };
        let signed = [st.signs[0].is_some(), st.signs[1].is_some()];

        for f in Field::all() {
            let key = f.key();
            let problem = problems.iter().find(|p| p.field == f);
            let unread = st.unread.contains_key(&f);
            let show_text = problem.is_some_and(|p| st.attempted || unread || (!p.missing && st.touched.contains(&f)));
            let class = match problem {
                Some(p) if show_text && !p.missing => "field wrong",
                Some(p) if p.missing && show_text => "field wrong",
                Some(p) if p.missing => "field todo",
                _ => "field",
            };
            let box_ = el(&format!("{key}_box"));
            if box_.class_name() != class {
                box_.set_class_name(class);
            }
            text(&format!("{key}_msg"), if show_text { &problem.unwrap().message } else { "" });
            let _ = el(&key).set_attribute("aria-invalid", if show_text { "true" } else { "false" });
            let optional = match f {
                Field::Party(p, Part::Signatory | Part::Designation) if d.is_individual(p) => "(optional)",
                Field::Party(p, Part::SignedOn) if !signed[p] => "(optional)",
                _ => "",
            };
            text(&format!("{key}_opt"), optional);
            match f {
                Field::Party(p, Part::Signatory) => {
                    text(&format!("{key}_hint"), if d.is_individual(p) { "Leave empty if this person signs for themselves." } else { "" })
                }
                Field::Party(_, Part::Kind) => show(&format!("{key}_other"), input_value(&key) == OTHER),
                _ if f.is_date() => {
                    // Browsers show dates in different orders, so the month is spelt out as well.
                    let hint = match Date::parse(&input_value(&key)) {
                        Ok(date) => format!("Will print as {}.", date.words()),
                        Err(_) if f == Field::EffectiveDate => "The day the agreement starts.".into(),
                        Err(_) if matches!(f, Field::Party(p, _) if signed[p]) => "The day this person signs.".into(),
                        Err(_) => "Needed only if you add a signature picture. Otherwise leave it empty to sign and date by hand.".into(),
                    };
                    text(&format!("{key}_hint"), &hint);
                }
                _ => {}
            }
        }

        let sign_problems = st.signs.iter().flatten().filter(|s| sign_problem(s).is_some()).count();
        for p in 0..2 {
            if let Some(s) = &st.signs[p] {
                text(&format!("s{p}_msg"), sign_problem(s).filter(|_| st.attempted || !s.visible).unwrap_or(""));
            }
        }

        let missing = problems.iter().filter(|p| p.missing).count() + sign_problems;
        let wrong = problems.len() + sign_problems - missing;
        let many = |n: usize, one: &str, more: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {more}") };
        let status = match (started, missing, wrong) {
            (false, ..) if st.saved => "The blank form has been downloaded.".to_string(),
            (false, ..) => "Nothing is filled in, so you will get the blank form.".to_string(),
            (true, 0, 0) if st.saved => "The final PDF has been downloaded.".to_string(),
            (true, 0, 0) => "Everything is complete.".to_string(),
            (true, m, 0) => format!("{} to go. Both parties’ details are needed.", many(m, "detail", "details")),
            (true, 0, w) => format!("{} to correct.", many(w, "detail", "details")),
            (true, m, w) => format!("{} to go and {w} to correct.", many(m, "detail", "details")),
        };
        text("status", &status);
        text("download", if started { "Download final PDF" } else { "Download blank form" });
        // Not `disabled`, so that pressing it can point out what is missing.
        let _ = el("download").set_attribute("aria-disabled", if missing + wrong > 0 { "true" } else { "false" });
        show("clear", started);
        // An earlier download stays on offer only while it matches the form.
        show("again", st.saved);
    });
}

fn notice(kind: &str, message: &str) {
    let n = el("notice");
    n.set_class_name(&format!("note {kind}"));
    n.set_text_content(None);
    let p = doc().create_element("p").unwrap();
    p.set_text_content(Some(message));
    let _ = n.append_child(&p);
    show("notice", !message.is_empty());
}

fn scroll_to(e: &Element) {
    let o = web_sys::ScrollIntoViewOptions::new();
    o.set_block(web_sys::ScrollLogicalPosition::Center);
    e.scroll_into_view_with_scroll_into_view_options(&o);
}

/// The form changed, so an earlier download no longer matches it.
fn changed() {
    STATE.with_borrow_mut(|st| st.saved = false);
}

// ---------------------------------------------------------------- signatures

fn make_url(bytes: &[u8], mime: &str) -> String {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let o = BlobPropertyBag::new();
    o.set_type(mime);
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &o).expect("blob");
    Url::create_object_url_with_blob(&blob).expect("url")
}

fn set_image(id: &str, slot: &mut String, img: &RgbaImage) {
    let url = make_url(&signature::to_png(img), "image/png");
    let _ = el(id).set_attribute("src", &url);
    if !slot.is_empty() {
        let _ = Url::revoke_object_url(slot);
    }
    *slot = url;
}

/// Redraws one signature editor. `picture` is false when only the trim or size changed.
fn draw_sign(st: &mut State, p: usize, picture: bool) {
    let present = st.signs[p].is_some();
    show(&format!("s{p}_editor"), present);
    show(&format!("s{p}_empty"), !present);
    let Some(s) = &mut st.signs[p] else { return };
    if picture {
        s.preview = s.source.preview(&s.edit);
        set_image(&format!("s{p}_img"), &mut s.urls[0], &s.preview);
    }
    let e = s.edit;
    let [l, t, r, b] = e.crop.map(|v| v * 100.0);
    for id in ["hole", "crop"] {
        let x = el(&format!("s{p}_{id}"));
        style(&x, "left", &format!("{l:.3}%"));
        style(&x, "top", &format!("{t:.3}%"));
        style(&x, "width", &format!("{:.3}%", r - l));
        style(&x, "height", &format!("{:.3}%", b - t));
    }
    let cut = signature::crop(&s.preview, e.crop);
    s.visible = cut.is_some();
    let print = format!("s{p}_print");
    show(&print, s.visible);
    if let Some(cut) = cut {
        let (w, _) = SignSize { w: cut.width(), h: cut.height(), scale: e.scale }.printed();
        // The line on the page is 222.6 points long.
        style(&el(&print), "width", &format!("{:.2}%", w / 222.6 * 100.0));
        set_image(&print, &mut s.urls[1], &cut);
    }
    show(&format!("s{p}_ask"), !s.answered);
    show(&format!("s{p}_bgrow"), s.answered && !s.source.transparent);
    text(&format!("s{p}_bg"), if e.remove_background { "Put the background back" } else { "Remove background" });
    show(&format!("s{p}_strength_box"), e.remove_background);
    for (name, value, unit) in [
        ("strength", e.strength * 100.0, "%"),
        ("darkness", e.darkness * 100.0, "%"),
        ("tilt", e.tilt, "°"),
        ("scale", e.scale * 100.0, "%"),
    ] {
        let v = format!("{}", value.round() as i32);
        if input_value(&format!("s{p}_{name}")) != v {
            set_input(&format!("s{p}_{name}"), &v);
        }
        text(&format!("s{p}_{name}_out"), &format!("{v}{unit}"));
    }
    let undo = el(&format!("s{p}_undo"));
    if s.history.is_empty() {
        let _ = undo.set_attribute("disabled", "");
    } else {
        let _ = undo.remove_attribute("disabled");
    }
}

fn change_sign(p: usize, f: impl FnOnce(&mut Sign)) {
    STATE.with_borrow_mut(|st| {
        if let Some(s) = &mut st.signs[p] {
            let before = s.edit;
            f(s);
            if s.edit != before {
                s.history.push(before);
            }
            draw_sign(st, p, true);
        }
    });
    changed();
    refresh();
}

fn drop_sign(st: &mut State, p: usize) {
    if let Some(s) = st.signs[p].take() {
        for u in s.urls {
            let _ = Url::revoke_object_url(&u);
        }
        for id in ["img", "print"] {
            let _ = el(&format!("s{p}_{id}")).remove_attribute("src");
        }
    }
    draw_sign(st, p, false);
    text(&format!("s{p}_msg"), "");
}

fn load_sign(p: usize, bytes: &[u8]) {
    match Source::open(bytes) {
        Ok(source) => STATE.with_borrow_mut(|st| {
            drop_sign(st, p);
            let mut edit = Edit::default();
            let answered = source.transparent;
            if answered {
                edit.crop = source.trim(&edit).unwrap_or(edit.crop);
            }
            st.signs[p] = Some(Sign {
                source,
                edit,
                history: vec![],
                answered,
                preview: RgbaImage::new(1, 1),
                visible: true,
                sliding: false,
                urls: Default::default(),
            });
            draw_sign(st, p, true);
        }),
        // A picture that was already there stays as it is.
        Err(message) => {
            changed();
            refresh();
            text(&format!("s{p}_msg"), &format!("{message}."));
            return;
        }
    }
    changed();
    refresh();
}

fn sign_action(p: usize, act: &str) {
    match act {
        "pick" | "replace" => el(&format!("s{p}_file")).unchecked_into::<HtmlElement>().click(),
        "bg_yes" => change_sign(p, |s| {
            s.answered = true;
            s.edit.remove_background = true;
            s.edit.crop = s.source.trim(&s.edit).unwrap_or(s.edit.crop);
        }),
        "bg_no" => change_sign(p, |s| s.answered = true),
        "bg" => change_sign(p, |s| s.edit.remove_background = !s.edit.remove_background),
        "left" => change_sign(p, |s| s.edit = s.edit.turned(false)),
        "right" => change_sign(p, |s| s.edit = s.edit.turned(true)),
        "trim" => change_sign(p, |s| s.edit.crop = s.source.trim(&s.edit).unwrap_or(s.edit.crop)),
        "reset" => change_sign(p, |s| {
            s.edit = Edit::default();
            s.answered = s.source.transparent;
        }),
        "undo" => {
            STATE.with_borrow_mut(|st| {
                if let Some(s) = &mut st.signs[p] {
                    if let Some(e) = s.history.pop() {
                        s.edit = e;
                    }
                    draw_sign(st, p, true);
                }
            });
            changed();
            refresh();
        }
        "remove" => {
            STATE.with_borrow_mut(|st| drop_sign(st, p));
            changed();
            refresh();
            let _ = el(&format!("s{p}_pick")).unchecked_into::<HtmlElement>().focus();
        }
        _ => {}
    }
}

fn slide(p: usize, name: &str, value: f32) {
    STATE.with_borrow_mut(|st| {
        let Some(s) = &mut st.signs[p] else { return };
        if !s.sliding {
            s.sliding = true;
            s.history.push(s.edit);
        }
        match name {
            "strength" => s.edit.strength = value / 100.0,
            "darkness" => s.edit.darkness = value / 100.0,
            "tilt" => s.edit.tilt = value,
            _ => s.edit.scale = value / 100.0,
        }
        draw_sign(st, p, name != "scale");
    });
    changed();
    refresh();
}

/// Moves one corner, or the whole trim box, by a share of the picture's size.
fn moved(start: [f32; 4], corner: Option<usize>, dx: f32, dy: f32) -> [f32; 4] {
    const MIN: f32 = 0.05;
    let [mut l, mut t, mut r, mut b] = start;
    match corner {
        None => {
            let dx = dx.clamp(-l, 1.0 - r);
            let dy = dy.clamp(-t, 1.0 - b);
            (l, r, t, b) = (l + dx, r + dx, t + dy, b + dy);
        }
        Some(c) => {
            if c % 2 == 0 { l = (l + dx).clamp(0.0, (r - MIN).max(0.0)) } else { r = (r + dx).clamp((l + MIN).min(1.0), 1.0) }
            if c < 2 { t = (t + dy).clamp(0.0, (b - MIN).max(0.0)) } else { b = (b + dy).clamp((t + MIN).min(1.0), 1.0) }
        }
    }
    [l, t, r, b]
}

fn drag_start(ev: &PointerEvent) {
    let Some(target) = target(ev) else { return };
    let corner = target.get_attribute("data-corner").and_then(|c| c.parse().ok());
    if corner.is_none() && !target.class_list().contains("crop") {
        return;
    }
    let Some(party) = party_of(&target) else { return };
    ev.prevent_default();
    let _ = target.set_pointer_capture(ev.pointer_id());
    STATE.with_borrow_mut(|st| {
        if let Some(s) = &st.signs[party] {
            st.drag = Some(Drag { party, corner, from: (ev.client_x() as f64, ev.client_y() as f64), start: s.edit });
        }
    });
}

fn drag_move(ev: &PointerEvent) {
    STATE.with_borrow_mut(|st| {
        let Some(d) = &st.drag else { return };
        let p = d.party;
        let size = el(&format!("s{p}_img")).get_bounding_client_rect();
        if size.width() < 1.0 || size.height() < 1.0 {
            return;
        }
        let dx = (ev.client_x() as f64 - d.from.0) / size.width();
        let dy = (ev.client_y() as f64 - d.from.1) / size.height();
        let crop = moved(d.start.crop, d.corner, dx as f32, dy as f32);
        if let Some(s) = &mut st.signs[p] {
            s.edit.crop = crop;
        }
        draw_sign(st, p, false);
    });
}

fn drag_end() {
    let done = STATE.with_borrow_mut(|st| {
        let Some(d) = st.drag.take() else { return false };
        let Some(s) = &mut st.signs[d.party] else { return false };
        if s.edit == d.start {
            return false;
        }
        s.history.push(d.start);
        draw_sign(st, d.party, false);
        true
    });
    if done {
        changed();
        refresh();
    }
}

fn corner_key(ev: &KeyboardEvent) {
    let Some(target) = target(ev) else { return };
    let (Some(c), Some(p)) = (target.get_attribute("data-corner").and_then(|c| c.parse().ok()), party_of(&target)) else { return };
    let step = if ev.shift_key() { 0.05 } else { 0.01 };
    let (dx, dy) = match ev.key().as_str() {
        "ArrowLeft" => (-step, 0.0),
        "ArrowRight" => (step, 0.0),
        "ArrowUp" => (0.0, -step),
        "ArrowDown" => (0.0, step),
        _ => return,
    };
    ev.prevent_default();
    change_sign(p, |s| s.edit.crop = moved(s.edit.crop, Some(c), dx, dy));
}

// ---------------------------------------------------------------- downloads and opened forms

fn now() -> Now {
    let d = js_sys::Date::new_0();
    Now {
        year: d.get_utc_full_year() as u16,
        month: d.get_utc_month() as u8 + 1,
        day: d.get_utc_date() as u8,
        hour: d.get_utc_hours() as u8,
        minute: d.get_utc_minutes() as u8,
        second: d.get_utc_seconds() as u8,
    }
}

fn save_file(bytes: &[u8], name: &str) -> String {
    let url = make_url(bytes, "application/pdf");
    let a = doc().create_element("a").unwrap();
    let _ = a.set_attribute("href", &url);
    let _ = a.set_attribute("download", name);
    show_none(&a);
    let body = doc().body().expect("body");
    let _ = body.append_child(&a);
    a.unchecked_ref::<HtmlElement>().click();
    let _ = body.remove_child(&a);
    url
}

fn show_none(e: &Element) {
    let _ = e.set_attribute("hidden", "");
}

fn download() {
    let d = read_form();
    let time = js_sys::Date::now();
    let mut target: Option<String> = None;
    STATE.with_borrow_mut(|st| {
        let started = is_started(st, &d);
        if time - st.last_download < DOUBLE_CLICK {
            return;
        }
        let (bytes, name) = if !started {
            (pdf::blank(now()), pdf::file_name(None))
        } else {
            let signed = [st.signs[0].is_some(), st.signs[1].is_some()];
            if let Some(p) = find_problems(st, &d).first() {
                target = Some(p.field.key());
            } else if let Some(p) = (0..2).find(|&p| st.signs[p].as_ref().is_some_and(|s| sign_problem(s).is_some())) {
                target = Some(format!("s{p}_bg_yes"));
            }
            let details = if target.is_none() { d.finished(signed) } else { None };
            let Some(details) = details else {
                st.attempted = true;
                return;
            };
            let signs = [0, 1].map(|p| {
                let s = st.signs[p].as_ref()?;
                let img = s.source.result(&s.edit)?;
                Some(Signature { w: img.width(), h: img.height(), rgba: img.into_raw(), scale: s.edit.scale })
            });
            let name = pdf::file_name(Some(&details));
            (pdf::finished(&details, signs, now()), name)
        };
        let url = save_file(&bytes, &name);
        if !st.last_url.is_empty() {
            let _ = Url::revoke_object_url(&st.last_url);
        }
        let again = el("again");
        let _ = again.set_attribute("href", &url);
        let _ = again.set_attribute("download", &name);
        st.last_url = url;
        st.last_download = js_sys::Date::now();
        st.saved = true;
    });
    let ready = target.is_none();
    refresh();
    if ready {
        // Messages about an opened form have served their purpose.
        notice("", "");
    }
    if let Some(id) = target {
        let e = el(&id);
        scroll_to(&e);
        let _ = e.unchecked_ref::<HtmlElement>().focus();
    }
}

fn open_form(bytes: &[u8]) {
    let got = match import::read(bytes) {
        Ok(got) => got,
        Err(message) => return tell("bad", &format!("{message}.")),
    };
    if got.details.is_blank() {
        let more = if got.extra_marks { " Something was typed or drawn on the page outside its fields, which cannot be read." } else { "" };
        return tell("bad", &format!("Nothing is filled in in this form.{more} If you did fill it in, please save it in your PDF reader first and then open it here."));
    }
    let busy = STATE.with_borrow(|st| is_started(st, &read_form()));
    if busy && !window().confirm_with_message("Replace what is on this page with the details from the form?").unwrap_or(false) {
        return;
    }
    let ready = STATE.with_borrow_mut(|st| {
        for p in 0..2 {
            drop_sign(st, p);
        }
        st.unread.clear();
        st.touched.clear();
        st.saved = false;
        let mut unread = HashMap::new();
        write_form(&got.details, &mut unread);
        st.unread = unread;
        let ready = find_problems(st, &read_form()).is_empty();
        // Point out at once what a partly filled form still lacks.
        st.attempted = !ready;
        ready
    });
    refresh();
    let marks = if got.extra_marks {
        " Something was drawn or typed on the PDF outside its fields, such as a signature. That cannot be carried over, so please add signature pictures below."
    } else {
        ""
    };
    if ready {
        tell("good", &format!("The form is complete. Check the details below, add signatures if you like, then download the final PDF.{marks}"));
    } else {
        tell("", &format!("The form is open, but some details are missing or need correcting. They are marked below.{marks}"));
    }
}

fn tell(kind: &str, message: &str) {
    notice(kind, message);
    let n = el("notice");
    scroll_to(&n);
    let _ = n.unchecked_ref::<HtmlElement>().focus();
}

fn clear_all() {
    if !window().confirm_with_message("Clear everything on this page?").unwrap_or(false) {
        return;
    }
    STATE.with_borrow_mut(|st| {
        for p in 0..2 {
            drop_sign(st, p);
        }
        write_form(&Details::default(), &mut HashMap::new());
        st.unread.clear();
        st.saved = false;
    });
    notice("", "");
    refresh();
}

fn read_file(input: HtmlInputElement, then: impl FnOnce(Result<Vec<u8>, String>) + 'static, limit: usize) {
    let Some(file) = input.files().and_then(|f| f.get(0)) else { return };
    let file: File = file;
    // So that choosing the same file again is noticed.
    let size = file.size();
    let promise = file.array_buffer();
    input.set_value("");
    if size > limit as f64 {
        return then(Err(format!("This file is larger than {} MB. Please choose a smaller one.", limit / 1024 / 1024)));
    }
    wasm_bindgen_futures::spawn_local(async move {
        match wasm_bindgen_futures::JsFuture::from(promise).await {
            Ok(buffer) => then(Ok(js_sys::Uint8Array::new(&buffer).to_vec())),
            Err(_) => then(Err("This file could not be read. Please try again.".into())),
        }
    });
}

// ---------------------------------------------------------------- events

fn target(ev: &Event) -> Option<Element> {
    ev.target()?.dyn_into::<Element>().ok()
}

fn party_of(e: &Element) -> Option<usize> {
    e.get_attribute("data-party")?.parse().ok().filter(|p| *p < 2)
}

fn field_of(e: &Element) -> Option<Field> {
    let id = e.id();
    let id = id.strip_suffix("_other").unwrap_or(&id);
    Field::all().find(|f| f.key() == id)
}

fn on<E: JsCast + 'static>(name: &str, f: impl Fn(E) + 'static) {
    let c = Closure::<dyn Fn(Event)>::new(move |e: Event| f(e.unchecked_into()));
    let _ = doc().add_event_listener_with_callback(name, c.as_ref().unchecked_ref());
    c.forget();
}

fn listen() {
    on("click", |ev: Event| {
        let Some(b) = target(&ev).and_then(|t| t.closest("[data-act]").ok().flatten()) else { return };
        let act = b.get_attribute("data-act").unwrap_or_default();
        match (act.as_str(), party_of(&b)) {
            (a, Some(p)) => sign_action(p, a),
            ("download", _) => download(),
            ("clear", _) => clear_all(),
            ("open", _) => el("open_file").unchecked_into::<HtmlElement>().click(),
            _ => {}
        }
    });
    on("input", |ev: Event| {
        let Some(t) = target(&ev) else { return };
        if let (Some(name), Some(p)) = (t.get_attribute("data-slide"), party_of(&t)) {
            let v = t.unchecked_ref::<HtmlInputElement>().value().parse().unwrap_or(0.0);
            slide(p, &name, v);
        } else if let Some(f) = field_of(&t) {
            STATE.with_borrow_mut(|st| st.unread.remove(&f));
            changed();
            refresh();
        }
    });
    on("change", |ev: Event| {
        let Some(t) = target(&ev) else { return };
        if t.id() == "open_file" {
            let then = |r: Result<Vec<u8>, String>| match r {
                Ok(b) => open_form(&b),
                Err(m) => tell("bad", &m),
            };
            read_file(t.unchecked_into(), then, import::MAX_FILE);
        } else if t.has_attribute("data-slide") {
            if let Some(p) = party_of(&t) {
                STATE.with_borrow_mut(|st| {
                    if let Some(s) = &mut st.signs[p] {
                        s.sliding = false;
                    }
                });
            }
        } else if let (true, Some(p)) = (t.id().ends_with("_file"), party_of(&t)) {
            let then = move |r: Result<Vec<u8>, String>| match r {
                Ok(b) => load_sign(p, &b),
                Err(m) => text(&format!("s{p}_msg"), &m),
            };
            read_file(t.unchecked_into(), then, signature::MAX_FILE);
        } else if let Some(f) = field_of(&t) {
            // Some browsers report a picked date or option only here.
            STATE.with_borrow_mut(|st| st.unread.remove(&f));
            refresh();
        }
    });
    on("focusout", |ev: Event| {
        let Some(t) = target(&ev) else { return };
        if let Some(f) = field_of(&t) {
            let filled = !clean(&input_value(&t.id()), false).is_empty();
            if filled || f.is_date() {
                STATE.with_borrow_mut(|st| st.touched.insert(f));
                refresh();
            }
        }
    });
    on("submit", |ev: Event| ev.prevent_default());
    on("pointerdown", |ev: PointerEvent| drag_start(&ev));
    on("pointermove", |ev: PointerEvent| drag_move(&ev));
    on("pointerup", |_: PointerEvent| drag_end());
    on("pointercancel", |_: PointerEvent| drag_end());
    on("keydown", |ev: KeyboardEvent| corner_key(&ev));

    // Entries are not stored anywhere, so ask before they are lost.
    let c = Closure::<dyn Fn(Event)>::new(|ev: Event| {
        let unsaved = STATE.with_borrow(|st| !st.saved && is_started(st, &read_form()));
        if unsaved {
            ev.prevent_default();
        }
    });
    let _ = window().add_event_listener_with_callback("beforeunload", c.as_ref().unchecked_ref());
    c.forget();
    let _ = fonts::has_glyph('A');
}
