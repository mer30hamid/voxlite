//! UI translations. Each language is a JSON file in locales/ with the
//! same keys; missing keys fall back to Persian. To add a language,
//! copy locales/en.json, translate the values, and add it to LANGUAGES.
use std::collections::HashMap;
use std::sync::OnceLock;

pub const LANGUAGES: &[(&str, &str)] = &[("fa", "فارسی"), ("en", "English")];

fn table(lang: &str) -> &'static HashMap<String, String> {
    static FA: OnceLock<HashMap<String, String>> = OnceLock::new();
    static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
    let (cell, text) = match lang {
        "en" => (&EN, include_str!("../locales/en.json")),
        _ => (&FA, include_str!("../locales/fa.json")),
    };
    cell.get_or_init(|| serde_json::from_str(text).unwrap_or_default())
}

pub fn t(lang: &str, key: &str) -> String {
    table(lang)
        .get(key)
        .or_else(|| table("fa").get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}
