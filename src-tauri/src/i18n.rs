//! Lightweight global language state for Rust backend messages, Tray menu, and HTML reports.

use std::sync::atomic::{AtomicBool, Ordering};

static IS_ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_language(lang: &str) -> bool {
    let en = lang.trim().eq_ignore_ascii_case("en");
    IS_ENGLISH.store(en, Ordering::Relaxed);
    en
}

#[inline]
pub fn is_en() -> bool {
    IS_ENGLISH.load(Ordering::Relaxed)
}

#[inline]
pub fn tr<'a>(id: &'a str, en: &'a str) -> &'a str {
    if is_en() {
        en
    } else {
        id
    }
}
