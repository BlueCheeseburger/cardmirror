//! The Translator (`translate.ts`): the pure parts. Backends are MyMemory
//! (no key), the AI provider, and Google Cloud Translation.

use serde_json::Value;

/// The languages the pickers offer (ISO 639-1).
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"), ("es", "Spanish"), ("fr", "French"), ("de", "German"), ("it", "Italian"), ("pt", "Portuguese"),
    ("nl", "Dutch"), ("ru", "Russian"), ("uk", "Ukrainian"), ("pl", "Polish"), ("sv", "Swedish"), ("da", "Danish"),
    ("no", "Norwegian"), ("fi", "Finnish"), ("cs", "Czech"), ("el", "Greek"), ("tr", "Turkish"), ("ar", "Arabic"),
    ("he", "Hebrew"), ("fa", "Persian"), ("hi", "Hindi"), ("zh", "Chinese"), ("ja", "Japanese"), ("ko", "Korean"),
    ("vi", "Vietnamese"), ("th", "Thai"), ("id", "Indonesian"), ("ms", "Malay"), ("ro", "Romanian"), ("hu", "Hungarian"),
    ("bg", "Bulgarian"), ("hr", "Croatian"), ("sr", "Serbian"), ("sk", "Slovak"), ("sl", "Slovenian"), ("lt", "Lithuanian"),
    ("lv", "Latvian"), ("et", "Estonian"),
];

pub fn language_name(code: &str) -> String {
    LANGUAGES.iter().find(|(c, _)| *c == code).map(|(_, n)| n.to_string()).unwrap_or_else(|| code.to_string())
}

/// Every attribution the marker can carry (also what Shrink must leave alone).
pub const MARKER_NAMES: &[&str] = &["MYMEMORY", "GOOGLE TRANSLATE", "OPUS 4.8", "SONNET 4.6", "HAIKU 4.5", "OPENROUTER", "GEMINI"];

/// `modelMarkerName`: `claude-opus-4-8` -> `OPUS 4.8`.
pub fn model_marker_name(id: &str) -> String {
    let known = [("claude-opus-4-8", "OPUS 4.8"), ("claude-sonnet-4-6", "SONNET 4.6"), ("claude-haiku-4-5", "HAIKU 4.5"), ("claude-haiku-4-5-20251001", "HAIKU 4.5")];
    if let Some((_, n)) = known.iter().find(|(k, _)| *k == id) {
        return n.to_string();
    }
    if let Some(rest) = id.strip_prefix("claude-") {
        let mut it = rest.splitn(4, '-');
        if let (Some(fam @ ("opus" | "sonnet" | "haiku")), Some(a), Some(b)) = (it.next(), it.next(), it.next()) {
            if a.chars().all(|c| c.is_ascii_digit()) && !a.is_empty() && b.chars().take_while(|c| c.is_ascii_digit()).count() > 0 {
                let b: String = b.chars().take_while(|c| c.is_ascii_digit()).collect();
                return format!("{} {a}.{b}", fam.to_uppercase());
            }
        }
    }
    id.to_uppercase()
}

/// `buildTranslationMarker`: the warning delimiter the user picked.
pub fn build_marker(name: &str, delim: &str) -> String {
    format!("{delim}TRANSLATION BY {name}{}", crate::cites::close_for(delim))
}

pub fn ai_system_prompt(target_name: &str) -> String {
    format!("You are a professional translator. Your task is to translate the given text into fluent, natural-sounding {target_name} while preserving the original meaning and context. If the text is already in {target_name}, simply return it unchanged.\n\nImportant guidelines:\n- Maintain the original tone and style\n- Preserve formatting and special characters\n- Keep proper nouns unchanged\n- Return only the translated text without explanations")
}

/// Output ceiling for AI translations.
pub const AI_MAX_TOKENS: u32 = 16000;
/// MyMemory's per-request cap, kept under.
pub const MYMEMORY_CHUNK: usize = 480;

/// Split into pieces of at most `max` chars, preferring sentence and line
/// breaks; oversized pieces are hard-split. Whitespace stays in the pieces.
pub fn chunk_text(text: &str, max: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return vec![text.to_string()];
    }
    // Parts end after a sentence terminator or a newline.
    let mut parts: Vec<Vec<char>> = Vec::new();
    let mut cur = Vec::new();
    for &c in &chars {
        cur.push(c);
        if matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '\n') {
            parts.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    let mut out: Vec<String> = Vec::new();
    let mut buf: Vec<char> = Vec::new();
    for part in parts {
        if part.len() > max {
            if !buf.is_empty() {
                out.push(buf.drain(..).collect());
            }
            for c in part.chunks(max) {
                out.push(c.iter().collect());
            }
            continue;
        }
        if buf.len() + part.len() > max {
            out.push(std::mem::replace(&mut buf, part).into_iter().collect());
        } else {
            buf.extend(part);
        }
    }
    if !buf.is_empty() {
        out.push(buf.into_iter().collect());
    }
    out
}

/// Local source-language detection ("" when it can't tell). Returns an
/// ISO 639-1 code from the picker's list.
pub fn detect_source(text: &str) -> String {
    use whatlang::Lang::*;
    let Some(info) = whatlang::detect(text) else { return String::new() };
    if !info.is_reliable() {
        return String::new();
    }
    let code = match info.lang() {
        Eng => "en", Spa => "es", Fra => "fr", Deu => "de", Ita => "it", Por => "pt", Nld => "nl", Rus => "ru", Ukr => "uk",
        Pol => "pl", Swe => "sv", Dan => "da", Nob => "no", Fin => "fi", Ces => "cs", Ell => "el", Tur => "tr", Ara => "ar",
        Heb => "he", Pes => "fa", Hin => "hi", Cmn => "zh", Jpn => "ja", Kor => "ko", Vie => "vi", Tha => "th", Ind => "id",
        Ron => "ro", Hun => "hu", Bul => "bg", Hrv => "hr", Srp => "sr", Slk => "sk", Slv => "sl", Lit => "lt", Lav => "lv",
        Est => "et",
        _ => "",
    };
    code.to_string()
}

/// One MyMemory reply: the translated text, or the message to show.
pub fn parse_mymemory(v: &Value) -> Result<String, String> {
    let status = match &v["responseStatus"] {
        Value::Number(n) => n.as_i64().unwrap_or(0),
        Value::String(s) => s.parse().unwrap_or(0),
        _ => 0,
    };
    if status != 200 {
        return Err(v["responseDetails"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| format!("MyMemory error ({status}).")));
    }
    Ok(v["responseData"]["translatedText"].as_str().unwrap_or("").to_string())
}

pub fn parse_google(v: &Value) -> Result<String, String> {
    if let Some(m) = v["error"].as_object() {
        return Err(m.get("message").and_then(|m| m.as_str()).filter(|s| !s.is_empty()).unwrap_or("Google Translation error.").to_string());
    }
    v["data"]["translations"][0]["translatedText"].as_str().map(str::to_string).ok_or_else(|| "Google returned no translation.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chunks_prefer_sentences_and_rejoin_exactly() {
        let t = "One sentence here. Another one follows! A third? Yes.\nNew line stays.";
        let c = chunk_text(t, 25);
        assert!(c.iter().all(|p| p.chars().count() <= 25));
        assert_eq!(c.concat(), t);
        assert!(c[0].ends_with('.'));
        let long = "x".repeat(70);
        assert_eq!(chunk_text(&long, 30).iter().map(|c| c.len()).collect::<Vec<_>>(), vec![30, 30, 10]);
        assert_eq!(chunk_text("short", 480), vec!["short"]);
    }

    #[test]
    fn marker_and_model_names() {
        assert_eq!(model_marker_name("claude-opus-4-8"), "OPUS 4.8");
        assert_eq!(model_marker_name("claude-sonnet-4-6-20260101"), "SONNET 4.6");
        assert_eq!(model_marker_name("gpt-x"), "GPT-X");
        assert_eq!(build_marker("MYMEMORY", "["), "[TRANSLATION BY MYMEMORY]");
        assert_eq!(build_marker("GEMINI", "{{"), "{{TRANSLATION BY GEMINI}}");
        assert_eq!(language_name("de"), "German");
        assert_eq!(language_name("xx"), "xx");
    }

    #[test]
    fn backend_replies_parse() {
        assert_eq!(parse_mymemory(&json!({"responseStatus": 200, "responseData": {"translatedText": "hola"}})).unwrap(), "hola");
        assert_eq!(parse_mymemory(&json!({"responseStatus": "429", "responseDetails": "quota"})).unwrap_err(), "quota");
        assert!(parse_mymemory(&json!({"responseStatus": 403})).unwrap_err().contains("403"));
        assert_eq!(parse_google(&json!({"data": {"translations": [{"translatedText": "hi"}]}})).unwrap(), "hi");
        assert_eq!(parse_google(&json!({"error": {"message": "bad key"}})).unwrap_err(), "bad key");
        assert!(parse_google(&json!({})).is_err());
    }

    #[test]
    fn detects_a_clear_language() {
        assert_eq!(detect_source("El gobierno anunció nuevas medidas económicas para combatir la inflación en el país."), "es");
        assert_eq!(detect_source("ok"), "");
    }
}
