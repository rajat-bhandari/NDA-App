//! Writes one blank and one completed PDF with made-up parties:
//! `cargo run --example samples -- <folder> [signature picture]`

use nda_app::model::{Details, Party};
use nda_app::pdf::{self, Now, Signature};
use nda_app::signature::{Edit, Source};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().unwrap_or_else(|| "samples".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let now = Now { year: 2026, month: 12, day: 29, hour: 12, minute: 0, second: 0 };
    let party = |v: [&str; 7]| {
        let [name, kind, address, email, signatory, designation, signed_on] = v.map(String::from);
        Party { name, kind, address, email, signatory, designation, signed_on }
    };
    let details = Details {
        effective_date: "2026-04-10".into(),
        parties: [
            party(["Example Widgets", "Company", "1 Sample Street\nExampleville 10001", "legal@example.com", "Asha Sample", "Director", "2026-04-10"]),
            party(["Łódź Test Prototypes", "Partnership", "22 Test Avenue, Floor 3\nPlaceholder City PC4 5XY", "ip@example.org", "Zoë Specimen", "Partner", ""]),
        ],
    };
    let sign = args.next().map(|p| {
        let s = Source::open(&std::fs::read(p).unwrap()).unwrap();
        let mut e = Edit { remove_background: !s.transparent, ..Edit::default() };
        e.crop = s.trim(&e).unwrap_or(e.crop);
        let img = s.result(&e).unwrap();
        Signature { w: img.width(), h: img.height(), rgba: img.into_raw(), scale: e.scale }
    });
    let done = details.finished([sign.is_some(), false]).expect("complete");
    std::fs::write(dir.join("Sample blank form.pdf"), pdf::blank(now)).unwrap();
    std::fs::write(dir.join("Sample completed NDA.pdf"), pdf::finished(&done, [sign, None], now)).unwrap();
}
