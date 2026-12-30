//! What the parties fill in, and the rules for when it is complete.

use crate::date::{Date, DateError};
use unicode_normalization::UnicodeNormalization;

/// Kinds of party offered in the list. Anything else can be typed.
pub const KINDS: [&str; 9] = [
    "Individual", "Sole proprietorship", "Partnership", "Limited liability partnership", "Company",
    "Trust", "Non-profit organisation", "University or research body", "Government body",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Name,
    Kind,
    Address,
    Email,
    Signatory,
    Designation,
    SignedOn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    EffectiveDate,
    Party(usize, Part),
}

impl Part {
    pub const ALL: [Part; 7] =
        [Part::Name, Part::Kind, Part::Address, Part::Email, Part::Signatory, Part::Designation, Part::SignedOn];

    pub fn label(self) -> &'static str {
        match self {
            Part::Name => "Full legal name",
            Part::Kind => "Type of party",
            Part::Address => "Address",
            Part::Email => "Email",
            Part::Signatory => "Name of person signing",
            Part::Designation => "Designation",
            Part::SignedOn => "Date of signing",
        }
    }

    pub fn max_len(self) -> usize {
        match self {
            Part::Name => 160,
            Part::Kind => 60,
            Part::Address => 300,
            Part::Email => 120,
            Part::Signatory | Part::Designation => 80,
            Part::SignedOn => 30,
        }
    }
}

impl Field {
    pub fn all() -> impl Iterator<Item = Field> {
        std::iter::once(Field::EffectiveDate).chain((0..2).flat_map(|p| Part::ALL.map(|f| Field::Party(p, f))))
    }

    /// The name used both for the form control in the page and the field in the PDF.
    pub fn key(self) -> String {
        match self {
            Field::EffectiveDate => "nda_effective_date".into(),
            Field::Party(p, f) => {
                let part = match f {
                    Part::Name => "name",
                    Part::Kind => "type",
                    Part::Address => "address",
                    Part::Email => "email",
                    Part::Signatory => "signatory",
                    Part::Designation => "designation",
                    Part::SignedOn => "signed_on",
                };
                format!("nda_{}_{part}", ["first", "second"][p])
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Field::EffectiveDate => "Effective date",
            Field::Party(_, f) => f.label(),
        }
    }

    pub fn is_date(self) -> bool {
        matches!(self, Field::EffectiveDate | Field::Party(_, Part::SignedOn))
    }

    pub fn max_len(self) -> usize {
        match self {
            Field::EffectiveDate => 30,
            Field::Party(_, f) => f.max_len(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Party {
    pub name: String,
    pub kind: String,
    pub address: String,
    pub email: String,
    pub signatory: String,
    pub designation: String,
    pub signed_on: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub effective_date: String,
    pub parties: [Party; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub field: Field,
    /// True when the field is simply empty.
    pub missing: bool,
    pub message: String,
}

impl Details {
    pub fn get(&self, f: Field) -> &str {
        match f {
            Field::EffectiveDate => &self.effective_date,
            Field::Party(p, part) => {
                let p = &self.parties[p];
                match part {
                    Part::Name => &p.name,
                    Part::Kind => &p.kind,
                    Part::Address => &p.address,
                    Part::Email => &p.email,
                    Part::Signatory => &p.signatory,
                    Part::Designation => &p.designation,
                    Part::SignedOn => &p.signed_on,
                }
            }
        }
    }

    pub fn set(&mut self, f: Field, value: String) {
        let slot = match f {
            Field::EffectiveDate => &mut self.effective_date,
            Field::Party(p, part) => {
                let p = &mut self.parties[p];
                match part {
                    Part::Name => &mut p.name,
                    Part::Kind => &mut p.kind,
                    Part::Address => &mut p.address,
                    Part::Email => &mut p.email,
                    Part::Signatory => &mut p.signatory,
                    Part::Designation => &mut p.designation,
                    Part::SignedOn => &mut p.signed_on,
                }
            }
        };
        *slot = value;
    }

    /// Tidies every value: stray spaces, invisible characters, line breaks.
    pub fn cleaned(&self) -> Details {
        let mut out = Details::default();
        for f in Field::all() {
            out.set(f, clean(self.get(f), f == Field::Party(0, Part::Address) || f == Field::Party(1, Part::Address)));
        }
        out
    }

    pub fn is_blank(&self) -> bool {
        let c = self.cleaned();
        Field::all().all(|f| c.get(f).is_empty())
    }

    pub fn is_individual(&self, party: usize) -> bool {
        clean(&self.parties[party].kind, false).eq_ignore_ascii_case("individual")
    }

    /// Whether a field may stay empty once the form has been started.
    pub fn is_optional(&self, f: Field, signed: [bool; 2]) -> bool {
        match f {
            // Someone signing for themselves has no separate signatory or job title.
            Field::Party(p, Part::Signatory | Part::Designation) => self.is_individual(p),
            // A date of signing belongs to a signature. Without one, both are left to be done by hand.
            Field::Party(p, Part::SignedOn) => !signed[p],
            _ => false,
        }
    }

    /// Everything that stands between these details and a final PDF.
    pub fn problems(&self, signed: [bool; 2]) -> Vec<Problem> {
        let d = self.cleaned();
        let mut out = Vec::new();
        for f in Field::all() {
            let v = d.get(f);
            let mut fail = |missing, message: String| out.push(Problem { field: f, missing, message });
            if v.is_empty() {
                if !self.is_optional(f, signed) {
                    let what = match f {
                        Field::Party(_, Part::SignedOn) => "Needed because a signature is added".to_string(),
                        _ => "Please fill this in".to_string(),
                    };
                    fail(true, what);
                }
                continue;
            }
            if let Some(c) = unsupported(v) {
                fail(false, format!("“{c}” cannot be printed. Please write this in Latin letters (A to Z, accents are fine)"));
                continue;
            }
            if v.chars().count() > f.max_len() {
                fail(false, format!("Too long. Please keep it within {} characters", f.max_len()));
                continue;
            }
            if f.is_date() {
                match Date::parse(v) {
                    Ok(_) => {}
                    Err(DateError::Ambiguous) => {
                        fail(false, format!("“{v}” could mean two dates. Please write the month in words, like 10 April 2026"))
                    }
                    Err(DateError::Unreadable) => {
                        fail(false, "Not a valid date from 2000 to 2100. Please write it like 10 April 2026".into())
                    }
                }
                continue;
            }
            let Field::Party(p, part) = f else { continue };
            let letters = v.chars().filter(|c| c.is_alphabetic()).count();
            let filler = letters == 0 || is_filler(v);
            match part {
                Part::Name | Part::Signatory if v.chars().count() < 2 || v.chars().all(|c| !c.is_alphanumeric()) || is_filler(v) => {
                    fail(false, "Please enter the full name".into())
                }
                Part::Signatory if letters == 0 => fail(false, "Please enter the full name".into()),
                Part::Address if v.chars().count() < 8 || filler => fail(false, "Please enter the full postal address".into()),
                Part::Email if !valid_email(v) => {
                    fail(false, "Please enter one valid email address, like name@example.com".into())
                }
                Part::Kind | Part::Designation if v.chars().count() < 2 || filler => {
                    fail(false, "Please enter this in words".into())
                }
                Part::Name if p == 1 && v.to_lowercase() == d.parties[0].name.to_lowercase() => {
                    fail(false, "Both parties have the same name. Please enter the other party here".into())
                }
                _ => {}
            }
        }
        out
    }

    /// The values as they are printed. `None` while anything is missing or wrong.
    pub fn finished(&self, signed: [bool; 2]) -> Option<Details> {
        if !self.problems(signed).is_empty() {
            return None;
        }
        let mut d = self.cleaned();
        for f in Field::all().filter(|f| f.is_date()) {
            if let Ok(date) = Date::parse(d.get(f)) {
                d.set(f, date.words());
            }
        }
        for p in 0..2 {
            if self.is_individual(p) {
                let party = &mut d.parties[p];
                party.kind = "Individual".into();
                if party.signatory.is_empty() {
                    party.signatory = party.name.clone();
                }
                if party.designation.is_empty() {
                    party.designation = "Individual".into();
                }
            }
            // A pasted address with many short lines would push the page about.
            let address = &mut d.parties[p].address;
            if address.lines().count() > 6 {
                *address = address.lines().map(|l| l.trim_end_matches(',')).collect::<Vec<_>>().join(", ");
            }
        }
        Some(d)
    }
}

fn is_filler(v: &str) -> bool {
    matches!(
        v.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()),
        "" | "na" | "n/a" | "n.a" | "nil" | "none" | "tbd" | "xxx" | "xx"
    )
}

fn valid_email(v: &str) -> bool {
    let Some((local, domain)) = v.rsplit_once('@') else { return false };
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local.chars().all(|c| c.is_alphanumeric() || "!#$%&'*+/=?^_`{|}~.-".contains(c));
    let labels: Vec<&str> = domain.split('.').collect();
    local_ok
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
        && labels.last().is_some_and(|l| l.chars().count() >= 2 && !l.chars().all(|c| c.is_ascii_digit()))
}

/// Normalises text typed or pasted from anywhere.
pub fn clean(text: &str, keep_lines: bool) -> String {
    let mut s = String::with_capacity(text.len());
    for c in text.replace("\r\n", "\n").chars() {
        match c {
            '\r' | '\n' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => s.push(if keep_lines { '\n' } else { ' ' }),
            // Invisible marks that come along with pasted text.
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' => {}
            c if c.is_whitespace() => s.push(' '),
            c if c.is_control() => {}
            // Joined letters (ﬁ) and wide forms (Ａ) as plain letters.
            '\u{fb00}'..='\u{fb06}' | '\u{ff00}'..='\u{ffef}' => s.extend(c.to_string().nfkc()),
            c => s.push(c),
        }
    }
    let s: String = s.nfc().collect();
    s.lines()
        .map(|l| l.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The first character that the PDF font cannot print properly, if any.
///
/// Scripts that need letter shaping or right-to-left layout are refused even
/// where the font happens to hold some of their letters.
pub fn unsupported(text: &str) -> Option<char> {
    text.chars().find(|&c| {
        let allowed = c == '\n'
            || matches!(c as u32,
                0x20..=0x7e | 0xa0..=0x24f | 0x370..=0x3ff | 0x400..=0x482 | 0x48a..=0x52f | 0x1e00..=0x1fff
                | 0x2010..=0x2027 | 0x2030..=0x205e | 0x20a0..=0x20cf | 0x2100..=0x214f);
        !(allowed && (c == '\n' || crate::fonts::has_glyph(c)))
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample() -> Details {
        let party = |name: &str, kind: &str, address: &str, email: &str, who: &str, role: &str| Party {
            name: name.into(),
            kind: kind.into(),
            address: address.into(),
            email: email.into(),
            signatory: who.into(),
            designation: role.into(),
            signed_on: String::new(),
        };
        Details {
            effective_date: "2026-04-10".into(),
            parties: [
                party("Example Widgets", "Company", "1 Sample Street\nExampleville 10001", "legal@example.com", "Asha Sample", "Director"),
                party("Łódź Prototypes", "Partnership", "22 Test Avenue, Placeholder City", "ip@example.org", "Zoë Specimen", "Partner"),
            ],
        }
    }

    fn at(d: &Details, f: Field) -> Option<Problem> {
        d.problems([false; 2]).into_iter().find(|p| p.field == f)
    }

    const NAME: Field = Field::Party(0, Part::Name);

    #[test]
    fn blank_and_whitespace_only_count_as_not_started() {
        let mut d = Details::default();
        assert!(d.is_blank());
        d.set(NAME, "  \n\t \u{200b}\u{a0}".into());
        assert!(d.is_blank());
        d.set(NAME, "x".into());
        assert!(!d.is_blank());
    }

    #[test]
    fn once_started_every_detail_of_both_parties_is_needed() {
        let mut d = Details::default();
        d.set(NAME, "Example Widgets".into());
        // Date + 6 per party, less the one filled in.
        assert_eq!(d.problems([false; 2]).iter().filter(|p| p.missing).count(), 1 + 6 + 6 - 1);
        assert!(d.finished([false; 2]).is_none());
        let mut one = sample();
        one.parties[1] = Party::default();
        assert_eq!(one.problems([false; 2]).len(), 6);
    }

    #[test]
    fn complete_details_are_accepted_and_dates_are_put_in_words() {
        let d = sample().finished([false; 2]).unwrap();
        assert_eq!(d.effective_date, "10 April 2026");
        assert_eq!(d.parties[0].address, "1 Sample Street\nExampleville 10001");
    }

    #[test]
    fn a_signature_needs_a_date() {
        let mut d = sample();
        assert!(d.problems([false, false]).is_empty());
        let p = d.problems([true, false]);
        assert_eq!((p.len(), p[0].field), (1, Field::Party(0, Part::SignedOn)));
        d.parties[0].signed_on = "2026-04-11".into();
        assert_eq!(d.finished([true, false]).unwrap().parties[0].signed_on, "11 April 2026");
    }

    #[test]
    fn an_individual_signs_for_themselves() {
        let mut d = sample();
        d.parties[0] = Party { kind: "individual".into(), signatory: "".into(), designation: "".into(), ..d.parties[0].clone() };
        d.parties[0].name = "Asha Sample".into();
        let f = d.finished([false; 2]).unwrap();
        assert_eq!((f.parties[0].signatory.as_str(), f.parties[0].designation.as_str()), ("Asha Sample", "Individual"));
    }

    #[test]
    fn emails() {
        for ok in ["a@b.co", "first.last+nda@mail.example.com", "o'brien@example.ie", "zoë@example.org", "x@bücher.example"] {
            assert!(valid_email(ok), "{ok}");
        }
        for bad in ["", "a", "a@b", "@b.com", "a@", "a b@c.com", "a@b..com", "a@-b.com", "a@b.com, c@d.com", "a@b.com;c@d.com", "a..b@c.com", "a@@b.com", "a@1.2.3.4", "a@b.c", "<a@b.com>"] {
            assert!(!valid_email(bad), "{bad}");
        }
    }

    #[test]
    fn names_in_other_languages() {
        for ok in ["Łukasz Żółć", "Nguyễn Thị Ánh", "Şirket Ğ İ ı", "São João Ltda.", "Αθήνα", "Москва", "O’Neill & Söhne", "€ £ ¥", "Jose\u{301}"] {
            assert_eq!(unsupported(&clean(ok, false)), None, "{ok}");
        }
        for bad in ["₹", "राम", "山田太郎", "محمد", "שלום", "தமிழ்", "한국", "ไทย", "😀", "x\u{331}\u{302}"] {
            assert!(unsupported(&clean(bad, false)).is_some(), "{bad}");
            let mut d = sample();
            d.set(NAME, bad.into());
            assert!(at(&d, NAME).unwrap().message.contains("Latin letters"));
        }
    }

    #[test]
    fn odd_values_are_caught() {
        for (f, v) in [
            (NAME, "A"), (NAME, "---"), (NAME, "n/a"),
            (Field::Party(0, Part::Address), "12"), (Field::Party(0, Part::Address), "123456789"),
            (Field::Party(0, Part::Kind), "?"), (Field::Party(0, Part::Signatory), "1234"),
            (Field::EffectiveDate, "04/05/2026"), (Field::EffectiveDate, "soon"),
        ] {
            let mut d = sample();
            d.set(f, v.into());
            assert!(at(&d, f).is_some_and(|p| !p.missing), "{v}");
        }
        let mut d = sample();
        d.set(NAME, "a".repeat(161));
        assert!(at(&d, NAME).unwrap().message.starts_with("Too long"));
        d.set(NAME, "ŁÓDŹ prototypes".into());
        assert!(at(&d, Field::Party(1, Part::Name)).unwrap().message.contains("same name"));
        d.set(NAME, "3M 24/7".into());
        assert!(at(&d, NAME).is_none());
    }

    #[test]
    fn pasted_text_is_tidied() {
        assert_eq!(clean("  Acme\r\n  Ltd\t\u{200b}(UK) ", false), "Acme Ltd (UK)");
        assert_eq!(clean("1 Road\r\n\r\n  Town \r Z", true), "1 Road\nTown\nZ");
        assert_eq!(clean("of\u{fb01}ce Ａcme", false), "office Acme");
    }
}
