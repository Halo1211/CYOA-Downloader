//! F-053 GUI language (Python `_language` "id"/"en" + `_tr` pairs).
//! Strings without an Indonesian pair are shown unchanged, like Python.

use std::sync::atomic::{AtomicBool, Ordering};

#[path = "i18n_table.rs"]
mod table;

#[cfg(not(test))]
static INDONESIAN: AtomicBool = AtomicBool::new(false);

// Tests run in parallel: a test switching the language must not change the
// text another test's thread sees.
#[cfg(test)]
thread_local! {
    static INDONESIAN: AtomicBool = const { AtomicBool::new(false) };
}

pub fn set_language(lang: &str) {
    let id = lang.trim().eq_ignore_ascii_case("id");
    #[cfg(not(test))]
    INDONESIAN.store(id, Ordering::Relaxed);
    #[cfg(test)]
    INDONESIAN.with(|f| f.store(id, Ordering::Relaxed));
}

pub fn is_indonesian() -> bool {
    #[cfg(not(test))]
    return INDONESIAN.load(Ordering::Relaxed);
    #[cfg(test)]
    INDONESIAN.with(|f| f.load(Ordering::Relaxed))
}

#[path = "i18n_extra.rs"]
mod extra;

fn lookup(en: &str) -> Option<&'static str> {
    static MAP: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static str>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| {
        // Hand-maintained pairs win over the generated Python table.
        table::EN_ID
            .iter()
            .chain(extra::EN_ID_EXTRA.iter())
            .copied()
            .collect()
    })
    .get(en)
    .copied()
}

/// The English or Indonesian variant of a message built at runtime.
pub fn pick<T>(en: T, id: T) -> T {
    if is_indonesian() { id } else { en }
}

/// Translate an English GUI string (identity in English mode).
pub fn tr(en: &'static str) -> &'static str {
    trd(en)
}

/// [`tr`] for text that is not a literal (table rows, helper arguments).
pub fn trd(en: &str) -> &str {
    if !is_indonesian() {
        return en;
    }
    lookup(en).unwrap_or(en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_and_fallback() {
        set_language("id");
        assert_eq!(tr("Settings"), "Pengaturan");
        assert_eq!(tr("no such text"), "no such text");
        set_language("en");
        assert_eq!(tr("Settings"), "Settings");
    }
}
