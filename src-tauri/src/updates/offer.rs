//! Display fields only. Package identity and the read key stay in native state.

const NOTES_LIMIT: usize = 2_000;

#[derive(Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Offer {
    current: String,
    pub(super) offered: String,
    notes: Option<String>,
    notes_truncated: bool,
    restart: &'static str,
    pub(super) wait_reason: Option<&'static str>,
}

impl Offer {
    pub(super) fn new(current: &str, offered: &str, body: Option<&str>) -> Self {
        let (notes, notes_truncated) = plain_notes(body.unwrap_or_default());
        Self {
            current: current.into(),
            offered: offered.into(),
            notes,
            notes_truncated,
            // The Windows updater exits and asks our passive NSIS installer to relaunch the app.
            restart: "app",
            wait_reason: None,
        }
    }
}

// Keep markup literal for textContent. Count only retained Unicode scalars, including normalized newlines.
fn plain_notes(body: &str) -> (Option<String>, bool) {
    let mut chars = body.chars().peekable();
    let mut text = String::new();
    let mut count = 0;
    while let Some(c) = chars.next() {
        let c = match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                '\n'
            }
            '\n' | '\u{85}' | '\u{2028}' | '\u{2029}' => '\n',
            '\t' => ' ',
            '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}' => continue,
            c if c.is_control() => continue,
            c => c,
        };
        if text.is_empty() && c.is_whitespace() {
            continue;
        }
        if count == NOTES_LIMIT {
            return (Some(text), true);
        }
        text.push(c);
        count += 1;
    }
    ((!text.is_empty()).then_some(text), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn offer_serializes_only_display_fields_even_without_notes() {
        for body in [
            None,
            Some(""),
            Some(" \t\r\n\0\u{061c}\u{200e}\u{2069}\u{feff}"),
        ] {
            let offer = Offer::new("0.15.0", "0.15.1", body);
            assert_eq!(
                json!(offer),
                json!({
                    "current": "0.15.0", "offered": "0.15.1", "notes": null,
                    "notesTruncated": false, "restart": "app", "waitReason": null
                })
            );
        }
    }

    #[test]
    fn notes_preserve_literal_markup_and_replacement_characters_without_bidi_controls() {
        let replacement = String::from_utf16_lossy(&[0xd800]);
        let raw = format!(
            "Текст\r\n<b>Пример</b>\r\u{202e}А\u{202c}\u{200f}\0\u{7f}\u{2066}Б\u{2069}\t{replacement}"
        );
        let offer = Offer::new("0.15.0", "0.15.1", Some(&raw));
        assert_eq!(offer.notes.as_deref(), Some("Текст\n<b>Пример</b>\nАБ �"));
        assert!(!offer.notes_truncated);
    }

    #[test]
    fn truncation_requires_an_extra_visible_character_after_normalization() {
        let exact = format!("{}🚀", "я".repeat(1_999));
        let mut raw = format!("{exact}\u{202d}\0");
        assert_eq!(plain_notes(&raw), (Some(exact.clone()), false));
        raw.push_str(&"ё".repeat(100_000));
        assert_eq!(plain_notes(&raw), (Some(exact), true));
    }
}
