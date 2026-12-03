//! Asset paths built at runtime from a template and data-file names, e.g.
//! `img.src = \`image/${resolveImage(face)}.webp\`` with `face: "A_smile"`
//! somewhere in the story data. Static scanning sees neither half as a URL;
//! pairing the template's variable names with string values stored under the
//! same keys recovers the files.

use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

const EXTS: &str = "webp|png|jpe?g|gif|avif|svg|mp3|ogg|wav|m4a|mp4|webm";
/// Upper bound on generated paths, so a huge data file cannot flood the scan.
const MAX_PATHS: usize = 20_000;
const MAX_VALUES: usize = 200_000;

static TEMPLATE_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(
        r"([A-Za-z0-9_\-./]*/)\$\{{([^}}`]{{1,80}})\}}\.({EXTS})\b"
    ))
    .ok()
});
static CONCAT_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"(?:([A-Za-z_$][\w$]*)\s*\+\s*)?["']([A-Za-z0-9_\-./]*/)["']\s*\+\s*([A-Za-z_$][\w$.]*(?:\([^()]{{0,60}}\))?)\s*\+\s*["']([A-Za-z0-9_\-]*)\.({EXTS})["']"#
    )).ok()
});
static CONST_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*["']([A-Za-z0-9_\-./]*)["']"#).ok()
});
/// `"AS-PO-001": {` - records keyed by their id.
static KEY_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"["']([A-Za-z0-9_\-]{1,80})["']\s*:\s*\{"#).ok());
static IDENT_RE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"[A-Za-z_$][\w$]*").ok());
static PAIR_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"["']?\b([A-Za-z_$][\w$]*)["']?\s*:\s*["'`]([A-Za-z0-9_\-/ ]{1,120})["'`]"#).ok()
});

fn add_names(names: &mut BTreeSet<String>, expr: &str) {
    let mut call = false;
    for m in IDENT_RE.iter().flat_map(|r| r.find_iter(expr)) {
        // `resolveImage(face)`: the function name is not a data key.
        if expr[m.end()..].trim_start().starts_with('(') {
            call = true;
            continue;
        }
        let name = m.as_str();
        if !matches!(name, "this" | "window" | "document") {
            names.insert(name.to_string());
        }
    }
    // A resolver may pick `{ src, condition }` entries from a list.
    if call {
        names.insert("src".into());
    }
}

#[derive(Default)]
pub struct TemplateImageIndex {
    /// (path prefix, stem suffix + extension) -> variable names used in the template.
    templates: BTreeMap<(String, String), BTreeSet<String>>,
    /// `imageSrc + "card/" + ...`: (variable, rest of prefix, suffix) -> names.
    var_templates: BTreeMap<(String, String, String), BTreeSet<String>>,
    consts: BTreeMap<String, String>,
    /// key -> string values stored under it in data files.
    values: BTreeMap<String, BTreeSet<String>>,
    value_count: usize,
}

impl TemplateImageIndex {
    pub fn add_source(&mut self, text: &str) {
        if text.contains("${") {
            for c in TEMPLATE_RE.iter().flat_map(|r| r.captures_iter(text)) {
                let names = self
                    .templates
                    .entry((c[1].to_string(), format!(".{}", c[3].to_ascii_lowercase())))
                    .or_default();
                add_names(names, &c[2]);
            }
        }
        if text.contains('+') {
            for c in CONCAT_RE.iter().flat_map(|r| r.captures_iter(text)) {
                if c[2].contains("//") {
                    continue;
                }
                let suffix = format!("{}.{}", &c[4], c[5].to_ascii_lowercase());
                let names = match c.get(1) {
                    Some(v) => self
                        .var_templates
                        .entry((v.as_str().to_string(), c[2].to_string(), suffix))
                        .or_default(),
                    None => self
                        .templates
                        .entry((c[2].to_string(), suffix))
                        .or_default(),
                };
                add_names(names, &c[3]);
            }
        }
        for c in CONST_RE.iter().flat_map(|r| r.captures_iter(text)) {
            self.consts
                .entry(c[1].to_string())
                .or_insert_with(|| c[2].to_string());
        }
        if self.value_count >= MAX_VALUES {
            return;
        }
        let keyed = KEY_RE
            .iter()
            .flat_map(|r| r.captures_iter(text))
            .map(|c| ("id".to_string(), c[1].to_string()));
        let pairs = PAIR_RE
            .iter()
            .flat_map(|r| r.captures_iter(text))
            .map(|c| (c[1].to_string(), c[2].trim().to_string()));
        for (k, v) in pairs.chain(keyed) {
            if v.is_empty() || v.starts_with('/') || v.contains("//") {
                continue;
            }
            if self.values.entry(k).or_default().insert(v) {
                self.value_count += 1;
                if self.value_count >= MAX_VALUES {
                    return;
                }
            }
        }
    }

    /// Paths relative to the page, or origin-absolute (`/images/a.webp`)
    /// when the template starts at the site root; empty unless a template
    /// and matching values exist.
    pub fn paths(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut all: Vec<(String, &String, &BTreeSet<String>)> = self
            .templates
            .iter()
            .map(|((p, sfx), n)| (p.clone(), sfx, n))
            .collect();
        for ((var, rest, sfx), n) in &self.var_templates {
            // Only a variable holding a plain relative path is followed.
            if let Some(v) = self.consts.get(var).filter(|v| !v.contains(':')) {
                all.push((format!("{v}{rest}"), sfx, n));
            }
        }
        for (prefix, sfx, names) in all {
            // `${state}.webp` at the site root pairs every short string
            // (`"corrupted"`, `"-corrupted"`) with the extension: a template
            // without a folder or file prefix is too loose to guess from.
            if prefix
                .trim_start_matches("./")
                .trim_start_matches('/')
                .is_empty()
            {
                continue;
            }
            for name in names {
                for v in self.values.get(name).into_iter().flatten() {
                    // A value that already names a file is not a stem.
                    if v.rsplit('/').next().is_some_and(|s| s.contains('.')) {
                        continue;
                    }
                    // A glued suffix (`"-corrupted"`) is part of a name, not one.
                    if v.starts_with(['-', '_', ' ']) {
                        continue;
                    }
                    let p = format!("{}{v}{sfx}", prefix.trim_start_matches("./"));
                    // `/images/` names the origin root, not the page folder.
                    let p = if p.starts_with('/') {
                        format!("/{}", p.trim_start_matches('/'))
                    } else {
                        p
                    };
                    out.insert(p);
                    if out.len() >= MAX_PATHS {
                        return out;
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn root_template_stays_origin_absolute() {
        let mut idx = TemplateImageIndex::default();
        idx.add_source(r#"img.src = `/images/${face}.webp`; var a = { face: "A" };"#);
        assert!(idx.paths().contains("/images/A.webp"), "{:?}", idx.paths());
    }

    use super::*;

    #[test]
    fn template_and_data_values_pair_up() {
        let mut idx = TemplateImageIndex::default();
        idx.add_source(r#"const play = () => { img.src = `image/${resolveImage(face)}.webp`; };"#);
        idx.add_source(r#"pages = [{ text: "hi", face: "A_smile" }, { image: [{ src: "B_cry", condition: "x" }] }];"#);
        let p = idx.paths();
        assert!(p.contains("image/A_smile.webp"), "{p:?}");
        assert!(p.contains("image/B_cry.webp"), "{p:?}");
        assert!(!p.iter().any(|x| x.contains("hi")), "{p:?}");
    }

    #[test]
    fn concatenation_template() {
        let mut idx = TemplateImageIndex::default();
        idx.add_source(r#"el.src = "img/cards/" + card.id + ".png"; var c = { id: "c01" };"#);
        assert!(idx.paths().contains("img/cards/c01.png"));
    }

    #[test]
    fn variable_prefix_and_keyed_records() {
        let mut idx = TemplateImageIndex::default();
        idx.add_source(
            r#"const imageSrc = "image/"; image.src = imageSrc+"card/"+card.id+"-real.webp";"#,
        );
        idx.add_source(r#"const cards = { "AS-PO-001": { name: "x" } };"#);
        assert!(
            idx.paths().contains("image/card/AS-PO-001-real.webp"),
            "{:?}",
            idx.paths()
        );
    }

    #[test]
    fn nothing_without_template() {
        let mut idx = TemplateImageIndex::default();
        idx.add_source(r#"var a = { face: "A_smile" };"#);
        assert!(idx.paths().is_empty());
    }
}
