//! Render the application's real pagination and page drawing into FLTK's
//! native file-backed PDF surface. Compiled only by check-print.py.
#[allow(dead_code)]
#[path = "../src/fonts.rs"]
mod fonts;
#[allow(dead_code)]
#[path = "../src/print.rs"]
mod print;

use std::path::PathBuf;

fn main() {
    let _app = fltk::app::App::default();
    fonts::initialize();
    fonts::apply_code_font(None, false);
    let path = PathBuf::from(std::env::args_os().nth(1).unwrap());
    let direct = PathBuf::from(std::env::args_os().nth(2).unwrap());
    let mut source = String::from("AirEdit   /   Print verification\n\n");
    for line in [
        "Café   e\u{301}   Göteborg   München",
        "東京   한국어   臺北",
        "नमस्ते   କି   தமிழ்   क्ष",
        "עברית   العربية   English",
        "👩🏽‍💻  🇮🇳",
        "field\tcode\tprice",
    ] {
        source.push_str(line);
        source.push('\n');
    }
    source.push_str(&format!("{}\n{}\n", "W".repeat(180), "東京".repeat(43)));
    for n in 1..=68 {
        source.push_str(&format!(
            "Entry-{n:02}    Shipment dispatched      EUR   427.50\n"
        ));
    }
    source.push_str("End of document");
    assert_eq!(print::surface::render(&path, &source, 4).unwrap(), 2);
    let name = fltk::app::get_font(fltk::enums::Font::Courier);
    let job = std::thread::spawn(move || print::core_text::render(&direct, &source, 4, &name));
    assert_eq!(job.join().unwrap().unwrap(), 2);
}
