//! LLM client logic (`src/editor/ai/llm.ts` and `tiers.ts`), minus the
//! network: how each provider's request is built, how its reply and its
//! errors are read, and the tolerant JSON readers the AI features share.
//! The app does the HTTP and the one automatic retry.

use serde_json::{json, Value};

pub const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
pub const OPENROUTER_URL: &str = "https://openrouter.ai/api/v1/chat/completions";
pub const GEMINI_URL: &str = "https://generativelanguage.googleapis.com/v1beta/models/";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

pub const DEFAULT_MODEL: &str = "claude-sonnet-4-6";
pub const DEFAULT_GEMINI_MODEL: &str = "gemini-2.5-flash";
pub const ANTHROPIC_LITE_MODEL: &str = "claude-haiku-4-5";
pub const GEMINI_LITE_MODEL: &str = "gemini-2.5-flash-lite";
pub const GEMINI_BALANCED_MODEL: &str = "gemini-2.5-flash";
pub const MIN_MAX_TOKENS: u32 = 1024;
pub const REQUEST_TIMEOUT_SECS: u64 = 300;

pub const AI_DISABLED_MESSAGE: &str = "AI features are disabled \u{2014} enable them in Settings.";
pub const AI_NO_KEY_MESSAGE: &str = "Set an API key in Settings to use AI features.";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Provider {
    #[default]
    Anthropic,
    OpenRouter,
    Gemini,
}

impl Provider {
    pub fn parse(s: &str) -> Provider {
        match s {
            "openrouter" => Provider::OpenRouter,
            "gemini" => Provider::Gemini,
            _ => Provider::Anthropic,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic",
            Provider::OpenRouter => "OpenRouter",
            Provider::Gemini => "Gemini",
        }
    }
}

/// The settings the client reads (`aiProvider`, the keys, the model
/// overrides, `aiMaxTokens`, `aiFeaturesEnabled`).
#[derive(Clone, Debug, Default)]
pub struct AiConfig {
    pub enabled: bool,
    pub provider: Provider,
    pub anthropic_key: String,
    pub openrouter_key: String,
    pub gemini_key: String,
    pub openrouter_model: String,
    pub gemini_model: String,
    pub model_override: String,
    pub max_tokens: u32,
}

fn plausible_model(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphanumeric() && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

impl AiConfig {
    pub fn active_key(&self) -> &str {
        match self.provider {
            Provider::OpenRouter => self.openrouter_key.trim(),
            Provider::Gemini => self.gemini_key.trim(),
            Provider::Anthropic => self.anthropic_key.trim(),
        }
    }
    pub fn configured(&self) -> bool {
        self.enabled && !self.active_key().is_empty()
    }
    /// Why AI can't run right now, or None (`aiGateToast`).
    pub fn blocked(&self) -> Option<&'static str> {
        if !self.enabled {
            Some(AI_DISABLED_MESSAGE)
        } else if self.active_key().is_empty() {
            Some(AI_NO_KEY_MESSAGE)
        } else {
            None
        }
    }
    pub fn default_max_tokens(&self) -> u32 {
        self.max_tokens.max(MIN_MAX_TOKENS)
    }
    pub fn resolve_model(&self) -> String {
        match self.provider {
            Provider::OpenRouter => self.openrouter_model.trim().to_string(),
            Provider::Gemini => {
                let o = self.gemini_model.trim();
                if plausible_model(o) { o.into() } else { DEFAULT_GEMINI_MODEL.into() }
            }
            Provider::Anthropic => {
                let o = self.model_override.trim();
                if plausible_model(o) { o.into() } else { DEFAULT_MODEL.into() }
            }
        }
    }
    /// `modelForTier`: "lite" for cheap grading, "balanced" for the rest.
    pub fn model_for_tier(&self, lite: bool) -> String {
        match self.provider {
            Provider::OpenRouter => self.resolve_model(),
            Provider::Gemini => {
                if lite {
                    return GEMINI_LITE_MODEL.into();
                }
                let m = self.resolve_model();
                if m.to_lowercase().contains("flash-lite") { GEMINI_BALANCED_MODEL.into() } else { m }
            }
            Provider::Anthropic => {
                if lite {
                    return ANTHROPIC_LITE_MODEL.into();
                }
                self.resolve_model()
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum Block {
    Text(String),
    /// A base64 image (`media_type`, data without the `data:` prefix).
    Image { media_type: String, data: String },
}

#[derive(Clone, Debug)]
pub struct Message {
    pub assistant: bool,
    pub content: Vec<Block>,
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Message { assistant: false, content: vec![Block::Text(text.into())] }
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Message { assistant: true, content: vec![Block::Text(text.into())] }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub model: Option<String>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    pub system: Option<String>,
    pub messages: Vec<Message>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub text: String,
    /// `Some("max_tokens")` when the token limit cut the reply off.
    pub stop_reason: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    NoKey,
    Auth,
    RateLimit,
    Server,
    Network,
    Parse,
    Model,
    Refusal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LlmError {
    pub message: String,
    pub status: Option<u16>,
    pub kind: Kind,
}

impl LlmError {
    pub fn new(message: impl Into<String>, status: Option<u16>, kind: Kind) -> Self {
        LlmError { message: message.into(), status, kind }
    }
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// A built HTTP request: URL, headers and JSON body.
pub struct Http {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

fn blocks_anthropic(c: &[Block]) -> Value {
    if let [Block::Text(t)] = c {
        return json!(t);
    }
    Value::Array(
        c.iter()
            .map(|b| match b {
                Block::Text(t) => json!({"type":"text","text":t}),
                Block::Image { media_type, data } => json!({"type":"image","source":{"type":"base64","media_type":media_type,"data":data}}),
            })
            .collect(),
    )
}

pub fn openrouter_messages(req: &Request) -> Vec<Value> {
    let mut v = Vec::new();
    if let Some(s) = req.system.as_ref().filter(|s| !s.is_empty()) {
        v.push(json!({"role":"system","content":s}));
    }
    for m in &req.messages {
        let content = if let [Block::Text(t)] = m.content.as_slice() {
            json!(t)
        } else {
            Value::Array(
                m.content
                    .iter()
                    .map(|b| match b {
                        Block::Text(t) => json!({"type":"text","text":t}),
                        Block::Image { media_type, data } => json!({"type":"image_url","image_url":{"url":format!("data:{media_type};base64,{data}")}}),
                    })
                    .collect(),
            )
        };
        v.push(json!({"role": if m.assistant {"assistant"} else {"user"}, "content": content}));
    }
    v
}

pub fn gemini_contents(req: &Request) -> Vec<Value> {
    req.messages
        .iter()
        .map(|m| {
            let parts: Vec<Value> = m
                .content
                .iter()
                .map(|b| match b {
                    Block::Text(t) => json!({"text":t}),
                    Block::Image { media_type, data } => json!({"inlineData":{"mimeType":media_type,"data":data}}),
                })
                .collect();
            json!({"role": if m.assistant {"model"} else {"user"}, "parts": parts})
        })
        .collect()
}

fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Build the provider's HTTP request. `temperature` is passed separately so
/// the caller can retry without it.
pub fn build_http(cfg: &AiConfig, req: &Request, temperature: Option<f64>, stream: bool) -> Result<Http, LlmError> {
    let key = cfg.active_key();
    if key.is_empty() {
        return Err(LlmError::new("API key is not set - open Settings to add one.", None, Kind::NoKey));
    }
    let model = req.model.clone().unwrap_or_else(|| cfg.resolve_model());
    let max = req.max_tokens.unwrap_or_else(|| cfg.default_max_tokens());
    Ok(match cfg.provider {
        Provider::Anthropic => {
            let mut body = json!({"model":model,"max_tokens":max,"messages": req.messages.iter().map(|m| json!({"role": if m.assistant {"assistant"} else {"user"}, "content": blocks_anthropic(&m.content)})).collect::<Vec<_>>()});
            if let Some(t) = temperature { body["temperature"] = json!(t); }
            if let Some(s) = req.system.as_ref().filter(|s| !s.is_empty()) { body["system"] = json!(s); }
            if stream { body["stream"] = json!(true); }
            Http {
                url: ANTHROPIC_URL.into(),
                headers: vec![("content-type".into(), "application/json".into()), ("x-api-key".into(), key.into()), ("anthropic-version".into(), ANTHROPIC_VERSION.into())],
                body,
            }
        }
        Provider::OpenRouter => {
            if model.is_empty() {
                return Err(LlmError::new("No OpenRouter model is set - add one under Settings -> Comments & AI -> OpenRouter model (e.g. anthropic/claude-sonnet-4.6).", None, Kind::Model));
            }
            let mut body = json!({"model":model,"max_tokens":max,"messages":openrouter_messages(req)});
            if let Some(t) = temperature { body["temperature"] = json!(t); }
            if stream { body["stream"] = json!(true); }
            Http {
                url: OPENROUTER_URL.into(),
                headers: vec![("content-type".into(), "application/json".into()), ("authorization".into(), format!("Bearer {key}"))],
                body,
            }
        }
        Provider::Gemini => {
            let mut gc = json!({"maxOutputTokens":max});
            if let Some(t) = temperature { gc["temperature"] = json!(t); }
            let mut body = json!({"contents":gemini_contents(req),"generationConfig":gc});
            if let Some(s) = req.system.as_ref().filter(|s| !s.is_empty()) { body["systemInstruction"] = json!({"parts":[{"text":s}]}); }
            Http {
                url: if stream { format!("{GEMINI_URL}{}:streamGenerateContent?alt=sse", url_encode(&model)) } else { format!("{GEMINI_URL}{}:generateContent", url_encode(&model)) },
                headers: vec![("content-type".into(), "application/json".into()), ("x-goog-api-key".into(), key.into())],
                body,
            }
        }
    })
}

/// The retry pause for a transient status, or None (429 with a long
/// Retry-After isn't absorbed silently).
pub fn transient_retry_delay_ms(status: u16, retry_after: Option<&str>) -> Option<u64> {
    if status == 429 {
        if let Some(s) = retry_after.and_then(|r| r.trim().parse::<f64>().ok()).filter(|s| s.is_finite() && *s > 0.0) {
            return if s <= 8.0 { Some((s * 1000.0) as u64) } else { None };
        }
        return Some(2000);
    }
    if status == 408 || status >= 500 { Some(1500) } else { None }
}

/// A 400 that rejects a sampling parameter (retry without temperature).
pub fn rejects_sampling(status: u16, detail: &str) -> bool {
    status == 400 && sampling_param(detail)
}

fn sampling_param(s: &str) -> bool {
    let l = s.to_lowercase();
    ["temperature", "top_p", "top_k"].iter().any(|w| l.contains(w))
}

fn word_model(s: &str) -> bool {
    let l = s.to_lowercase();
    l.match_indices("model").any(|(i, _)| {
        let before = l[..i].chars().next_back().map_or(true, |c| !c.is_alphanumeric() && c != '_');
        let after = l[i + 5..].chars().next().map_or(true, |c| !c.is_alphanumeric() && c != '_');
        before && after
    })
}

/// Turn a failed HTTP response into the same friendly error the desktop app
/// shows. `retry_headers` aren't needed here; the body is the raw text.
pub fn http_error(provider: Provider, status: u16, body: &str, model: &str) -> LlmError {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let err = &v["error"];
    let detail = err["message"].as_str().unwrap_or("").to_string();
    let tail = if detail.is_empty() { String::new() } else { format!(": {detail}") };
    let kind_default = if status == 401 { Kind::Auth } else if status == 429 { Kind::RateLimit } else { Kind::Server };
    match provider {
        Provider::Anthropic => {
            let ty = err["type"].as_str().unwrap_or("");
            let model_err = !sampling_param(&detail) && (ty == "not_found_error" || status == 404 || ((400..500).contains(&status) && word_model(&detail)));
            if model_err {
                return LlmError::new(format!("The AI model \"{model}\" was rejected by Anthropic \u{2014} it may have been retired. Update CardMirror to the latest version, or, if you'd rather not update the whole app, set a newer model under Settings \u{2192} Comments & AI \u{2192} AI model."), Some(status), Kind::Model);
            }
            if status == 529 || ty == "overloaded_error" {
                return LlmError::new("Anthropic is temporarily overloaded \u{2014} wait a moment and try again.", Some(status), Kind::Server);
            }
            if status == 403 {
                return LlmError::new(format!("Anthropic rejected the request as not permitted for this API key (403){tail}"), Some(status), Kind::Auth);
            }
            LlmError::new(format!("Anthropic API returned {status}{tail}"), Some(status), kind_default)
        }
        Provider::OpenRouter => {
            let reasons: Vec<String> = err["metadata"]["reasons"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let who_name = err["metadata"]["provider_name"].as_str().unwrap_or("");
            if status == 402 {
                return LlmError::new(format!("Your OpenRouter account is out of credits (402){tail}. Add credits at openrouter.ai and try again."), Some(status), Kind::Server);
            }
            if status == 403 {
                let who = if who_name.is_empty() { "the model provider's moderation".to_string() } else { format!("{who_name}'s moderation") };
                let why = if reasons.is_empty() { String::new() } else { format!(" Flagged for: {}.", reasons.join(", ")) };
                return LlmError::new(format!("The request was declined by {who}.{why} This can misfire on sensitive research topics \u{2014} try rephrasing, trimming the selection, or a different model."), Some(status), Kind::Refusal);
            }
            if !sampling_param(&detail) && (status == 404 || ((400..500).contains(&status) && word_model(&detail))) {
                return LlmError::new(format!("The AI model \"{model}\" was rejected by OpenRouter - check the model id under Settings -> Comments & AI -> OpenRouter model."), Some(status), Kind::Model);
            }
            LlmError::new(format!("OpenRouter API returned {status}{tail}"), Some(status), kind_default)
        }
        Provider::Gemini => {
            let st = err["status"].as_str().unwrap_or("");
            if status == 400 && detail.to_lowercase().contains("api key") {
                return LlmError::new("Gemini rejected the request: invalid API key.", Some(status), Kind::Auth);
            }
            if !sampling_param(&detail) && (status == 404 || st == "NOT_FOUND" || ((400..500).contains(&status) && word_model(&detail))) {
                return LlmError::new(format!("The AI model \"{model}\" was rejected by Gemini \u{2014} it may not exist or may have been retired. Set a valid model id under Settings \u{2192} Comments & AI \u{2192} Gemini model."), Some(status), Kind::Model);
            }
            if status == 429 || st == "RESOURCE_EXHAUSTED" {
                return LlmError::new("Gemini rate-limited this request \u{2014} wait a moment and try again.", Some(status), Kind::RateLimit);
            }
            if status == 401 || status == 403 || st == "PERMISSION_DENIED" || st == "UNAUTHENTICATED" {
                return LlmError::new(format!("Gemini rejected the request as not permitted for this API key{tail}"), Some(status), Kind::Auth);
            }
            if status == 503 || st == "UNAVAILABLE" {
                return LlmError::new("Gemini is temporarily unavailable \u{2014} wait a moment and try again.", Some(status), Kind::Server);
            }
            LlmError::new(format!("Gemini API returned {status}{tail}"), Some(status), if status == 429 { Kind::RateLimit } else { Kind::Server })
        }
    }
}

const SENSITIVE: &str = "These can misfire on sensitive research topics \u{2014} try rephrasing, or trimming the selection to just what the task needs.";
const BUDGET: &str = "The model used its whole token budget on reasoning and returned no text. Raise \"Max output tokens\" under Settings -> Comments & AI (reasoning models need a higher value), or pick a ";

/// Read a successful response body into a `Reply` (or the in-band failures
/// each provider can deliver with a 200).
pub fn parse_reply(provider: Provider, body: &str, status: u16) -> Result<Reply, LlmError> {
    let v: Value = serde_json::from_str(body).map_err(|e| LlmError::new(format!("Failed to parse {} response: {e}", provider.name()), Some(status), Kind::Parse))?;
    match provider {
        Provider::Anthropic => {
            let stop = v["stop_reason"].as_str().map(String::from);
            if stop.as_deref() == Some("refusal") {
                return Err(LlmError::new(format!("Claude declined this request (safety filters). {SENSITIVE}"), Some(status), Kind::Refusal));
            }
            let text: String = v["content"].as_array().map(|a| a.iter().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect()).unwrap_or_default();
            if text.is_empty() {
                return Err(LlmError::new("Anthropic returned an empty response.", Some(status), Kind::Parse));
            }
            Ok(Reply { text, stop_reason: stop })
        }
        Provider::OpenRouter => {
            if let Some(m) = v["error"]["message"].as_str().filter(|m| !m.is_empty()) {
                return Err(LlmError::new(format!("OpenRouter reported an error: {m}"), None, Kind::Server));
            }
            let c = &v["choices"][0];
            let text = c["message"]["content"].as_str().unwrap_or("").to_string();
            let fr = c["finish_reason"].as_str();
            if fr == Some("error") {
                let why = c["error"]["message"].as_str().map(|w| format!(" ({w})")).unwrap_or_default();
                return Err(LlmError::new(format!("The model provider failed while generating the reply{why} \u{2014} try again."), None, Kind::Server));
            }
            if fr == Some("content_filter") {
                return Err(LlmError::new("The reply was cut off by the model provider's content filter. This can misfire on sensitive research topics \u{2014} try rephrasing, trimming the selection, or a different model.", None, Kind::Refusal));
            }
            if text.is_empty() {
                if fr == Some("length") {
                    return Err(LlmError::new(format!("{BUDGET}non-reasoning model."), None, Kind::Parse));
                }
                return Err(LlmError::new("OpenRouter returned an empty response.", None, Kind::Parse));
            }
            Ok(Reply { text, stop_reason: fr.map(|f| if f == "length" { "max_tokens".to_string() } else { f.to_string() }) })
        }
        Provider::Gemini => {
            if let Some(b) = v["promptFeedback"]["blockReason"].as_str() {
                return Err(LlmError::new(format!("Gemini declined this request ({b}). {SENSITIVE}"), None, Kind::Refusal));
            }
            let c = &v["candidates"][0];
            let fr = c["finishReason"].as_str();
            if matches!(fr, Some("SAFETY" | "RECITATION" | "PROHIBITED_CONTENT")) {
                return Err(LlmError::new(format!("Gemini declined this request (safety filters). {SENSITIVE}"), None, Kind::Refusal));
            }
            let text: String = c["content"]["parts"].as_array().map(|a| a.iter().filter_map(|p| p["text"].as_str()).collect()).unwrap_or_default();
            if text.is_empty() {
                if fr == Some("MAX_TOKENS") {
                    return Err(LlmError::new(format!("{BUDGET}different model."), None, Kind::Parse));
                }
                return Err(LlmError::new("Gemini returned an empty response.", None, Kind::Parse));
            }
            Ok(Reply { text, stop_reason: fr.map(|f| if f == "MAX_TOKENS" { "max_tokens".to_string() } else { f.to_string() }) })
        }
    }
}

/// The first JSON value in a model reply, tolerating code fences and prose.
pub fn parse_json_loose(text: &str) -> Option<Value> {
    let stripped = text.replace("```json", "").replace("```JSON", "").replace("```", "");
    let s = stripped.trim();
    if let Ok(v) = serde_json::from_str::<Value>(s) {
        return Some(v);
    }
    for (o, c) in [('{', '}'), ('[', ']')] {
        if let (Some(a), Some(b)) = (s.find(o), s.rfind(c)) {
            if b > a {
                if let Ok(v) = serde_json::from_str::<Value>(&s[a..=b]) {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// The list under `key` (`{"key":[..]}` or a bare array); a reply cut off by
/// the token limit yields every complete object before the cut.
pub fn parse_json_list(text: &str, key: &str) -> Vec<Value> {
    match parse_json_loose(text) {
        Some(Value::Array(a)) => return a,
        Some(Value::Object(o)) => return o.get(key).and_then(|v| v.as_array().cloned()).unwrap_or_default(),
        _ => {}
    }
    let pat = regex::Regex::new(&format!(r#""{}"\s*:\s*\["#, regex::escape(key))).unwrap();
    let start = match pat.find(text) {
        Some(m) => m.end() - 1,
        None => match text.find('[') {
            Some(i) => i,
            None => return Vec::new(),
        },
    };
    let bytes = text.as_bytes();
    let (mut depth, mut obj, mut in_str, mut esc) = (0i32, None::<usize>, false, false);
    let mut out = Vec::new();
    for i in start + 1..bytes.len() {
        let ch = bytes[i];
        if in_str {
            if esc { esc = false } else if ch == b'\\' { esc = true } else if ch == b'"' { in_str = false }
            continue;
        }
        match ch {
            b'"' => in_str = true,
            b'{' => {
                if depth == 0 { obj = Some(i) }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(s) = obj.take() {
                        if let Ok(v) = serde_json::from_str::<Value>(&text[s..=i]) {
                            out.push(v);
                        }
                    }
                }
            }
            b']' if depth == 0 => break,
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(p: Provider) -> AiConfig {
        AiConfig { enabled: true, provider: p, anthropic_key: " k1 ".into(), openrouter_key: "k2".into(), gemini_key: "k3".into(), openrouter_model: "anthropic/claude-sonnet-4.6".into(), max_tokens: 100, ..Default::default() }
    }

    #[test]
    fn models_and_tiers() {
        let a = cfg(Provider::Anthropic);
        assert_eq!(a.resolve_model(), DEFAULT_MODEL);
        assert_eq!(a.model_for_tier(true), ANTHROPIC_LITE_MODEL);
        assert_eq!(a.active_key(), "k1");
        assert_eq!(a.default_max_tokens(), 1024);
        let mut g = cfg(Provider::Gemini);
        g.gemini_model = "gemini-2.5-flash-lite".into();
        assert_eq!(g.model_for_tier(false), GEMINI_BALANCED_MODEL);
        assert_eq!(g.model_for_tier(true), GEMINI_LITE_MODEL);
        g.gemini_model = "bad id".into();
        assert_eq!(g.resolve_model(), DEFAULT_GEMINI_MODEL);
        assert_eq!(cfg(Provider::OpenRouter).model_for_tier(true), "anthropic/claude-sonnet-4.6");
        let mut off = cfg(Provider::Anthropic);
        off.enabled = false;
        assert_eq!(off.blocked(), Some(AI_DISABLED_MESSAGE));
        off.enabled = true;
        off.anthropic_key.clear();
        assert_eq!(off.blocked(), Some(AI_NO_KEY_MESSAGE));
    }

    #[test]
    fn requests_have_each_providers_shape() {
        let req = Request { system: Some("sys".into()), messages: vec![Message::user("hi"), Message::assistant("yo"), Message { assistant: false, content: vec![Block::Image { media_type: "image/png".into(), data: "AAA".into() }, Block::Text("what".into())] }], ..Default::default() };
        let h = build_http(&cfg(Provider::Anthropic), &req, Some(0.0), false).unwrap();
        assert_eq!(h.url, ANTHROPIC_URL);
        assert_eq!(h.body["system"], "sys");
        assert_eq!(h.body["temperature"], 0.0);
        assert_eq!(h.body["messages"][0]["content"], "hi");
        assert_eq!(h.body["messages"][2]["content"][0]["source"]["data"], "AAA");
        assert!(h.headers.iter().any(|(k, v)| k == "x-api-key" && v == "k1"));
        let h = build_http(&cfg(Provider::OpenRouter), &req, None, false).unwrap();
        assert_eq!(h.body["messages"][0]["role"], "system");
        assert_eq!(h.body["messages"][3]["content"][0]["image_url"]["url"], "data:image/png;base64,AAA");
        assert!(h.body.get("temperature").is_none());
        let h = build_http(&cfg(Provider::Gemini), &req, None, false).unwrap();
        assert!(h.url.ends_with("gemini-2.5-flash:generateContent"));
        assert_eq!(h.body["contents"][1]["role"], "model");
        assert_eq!(h.body["systemInstruction"]["parts"][0]["text"], "sys");
        let mut none = cfg(Provider::Anthropic);
        none.anthropic_key.clear();
        assert_eq!(build_http(&none, &req, None, false).err().unwrap().kind, Kind::NoKey);
        let mut or = cfg(Provider::OpenRouter);
        or.openrouter_model.clear();
        assert_eq!(build_http(&or, &req, None, false).err().unwrap().kind, Kind::Model);
    }

    #[test]
    fn replies_and_errors_read_like_the_desktop_app() {
        let r = parse_reply(Provider::Anthropic, r#"{"content":[{"type":"text","text":"a"},{"type":"text","text":"b"}],"stop_reason":"max_tokens"}"#, 200).unwrap();
        assert_eq!((r.text.as_str(), r.stop_reason.as_deref()), ("ab", Some("max_tokens")));
        assert_eq!(parse_reply(Provider::Anthropic, r#"{"content":[],"stop_reason":"refusal"}"#, 200).unwrap_err().kind, Kind::Refusal);
        assert_eq!(parse_reply(Provider::Anthropic, r#"{"content":[]}"#, 200).unwrap_err().kind, Kind::Parse);
        let r = parse_reply(Provider::OpenRouter, r#"{"choices":[{"message":{"content":"x"},"finish_reason":"length"}]}"#, 200).unwrap();
        assert_eq!(r.stop_reason.as_deref(), Some("max_tokens"));
        assert_eq!(parse_reply(Provider::OpenRouter, r#"{"error":{"message":"boom"}}"#, 200).unwrap_err().kind, Kind::Server);
        assert_eq!(parse_reply(Provider::OpenRouter, r#"{"choices":[{"message":{"content":""},"finish_reason":"content_filter"}]}"#, 200).unwrap_err().kind, Kind::Refusal);
        let r = parse_reply(Provider::Gemini, r#"{"candidates":[{"content":{"parts":[{"text":"g"}]},"finishReason":"MAX_TOKENS"}]}"#, 200).unwrap();
        assert_eq!(r.stop_reason.as_deref(), Some("max_tokens"));
        assert_eq!(parse_reply(Provider::Gemini, r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#, 200).unwrap_err().kind, Kind::Refusal);

        let e = http_error(Provider::Anthropic, 404, r#"{"error":{"type":"not_found_error","message":"x"}}"#, "claude-old");
        assert_eq!(e.kind, Kind::Model);
        assert!(e.message.contains("claude-old"));
        assert_eq!(http_error(Provider::Anthropic, 529, "{}", "m").kind, Kind::Server);
        assert_eq!(http_error(Provider::Anthropic, 401, "{}", "m").kind, Kind::Auth);
        // A sampling-parameter 400 mentioning "model" is not a retired model.
        assert_eq!(http_error(Provider::Anthropic, 400, r#"{"error":{"message":"temperature is not supported for this model"}}"#, "m").kind, Kind::Server);
        assert_eq!(http_error(Provider::OpenRouter, 402, "{}", "m").kind, Kind::Server);
        assert_eq!(http_error(Provider::OpenRouter, 403, r#"{"error":{"metadata":{"reasons":["x","y"],"provider_name":"P"}}}"#, "m").kind, Kind::Refusal);
        assert_eq!(http_error(Provider::Gemini, 400, r#"{"error":{"message":"API key not valid"}}"#, "m").kind, Kind::Auth);
        assert_eq!(http_error(Provider::Gemini, 429, "{}", "m").kind, Kind::RateLimit);
        assert!(rejects_sampling(400, "Top_P not allowed"));
        assert!(!rejects_sampling(500, "temperature"));
    }

    #[test]
    fn retry_delays() {
        assert_eq!(transient_retry_delay_ms(429, Some("3")), Some(3000));
        assert_eq!(transient_retry_delay_ms(429, Some("30")), None);
        assert_eq!(transient_retry_delay_ms(429, None), Some(2000));
        assert_eq!(transient_retry_delay_ms(503, None), Some(1500));
        assert_eq!(transient_retry_delay_ms(400, None), None);
    }

    #[test]
    fn loose_json_and_salvaged_lists() {
        assert_eq!(parse_json_loose("```json\n{\"a\":1}\n```").unwrap()["a"], 1);
        assert_eq!(parse_json_loose("Sure! {\"a\":2} hope that helps").unwrap()["a"], 2);
        assert!(parse_json_loose("nothing").is_none());
        assert_eq!(parse_json_list(r#"{"items":[{"a":1},{"a":2}]}"#, "items").len(), 2);
        assert_eq!(parse_json_list(r#"[{"a":1}]"#, "items").len(), 1);
        // Cut off mid-list: keep the complete objects, drop the partial one.
        let cut = r#"{"items":[{"a":"x}"},{"a":2},{"a":"unfini"#;
        let l = parse_json_list(cut, "items");
        assert_eq!(l.len(), 2);
        assert_eq!(l[0]["a"], "x}");
    }
}

/// A streamed reply, folded back into the non-streaming body (`readSse` and
/// the three `read*Stream` functions). Feed each event's parsed `data:`
/// payload; `text()` is what has arrived so far, `body()` the folded reply
/// for [`parse_reply`].
pub struct StreamFolder {
    provider: Provider,
    text: String,
    stop: Option<String>,
    prompt_feedback: Option<Value>,
    error: Option<Value>,
}

impl StreamFolder {
    pub fn new(provider: Provider) -> Self {
        StreamFolder { provider, text: String::new(), stop: None, prompt_feedback: None, error: None }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// One event. Ok(true) when more text arrived.
    pub fn feed(&mut self, ev: &Value) -> Result<bool, LlmError> {
        let before = self.text.len();
        match self.provider {
            Provider::Anthropic => match ev["type"].as_str() {
                Some("content_block_delta") if ev["delta"]["type"] == "text_delta" => self.text.push_str(ev["delta"]["text"].as_str().unwrap_or("")),
                Some("message_delta") => {
                    if let Some(s) = ev["delta"]["stop_reason"].as_str() {
                        self.stop = Some(s.into());
                    }
                }
                Some("error") => {
                    return Err(LlmError::new(format!("Anthropic stopped mid-reply: {}", ev["error"]["message"].as_str().unwrap_or("unknown error")), None, Kind::Server));
                }
                _ => {}
            },
            Provider::OpenRouter => {
                if !ev["error"].is_null() {
                    self.error = Some(ev["error"].clone());
                }
                let c = &ev["choices"][0];
                if let Some(t) = c["delta"]["content"].as_str() {
                    self.text.push_str(t);
                }
                if let Some(f) = c["finish_reason"].as_str() {
                    self.stop = Some(f.into());
                }
            }
            Provider::Gemini => {
                if !ev["promptFeedback"].is_null() {
                    self.prompt_feedback = Some(ev["promptFeedback"].clone());
                }
                let c = &ev["candidates"][0];
                if let Some(parts) = c["content"]["parts"].as_array() {
                    for p in parts.iter().filter(|p| p["thought"] != true) {
                        self.text.push_str(p["text"].as_str().unwrap_or(""));
                    }
                }
                if let Some(f) = c["finishReason"].as_str() {
                    self.stop = Some(f.into());
                }
            }
        }
        Ok(self.text.len() > before)
    }

    /// The folded reply body, in the provider's non-streaming shape.
    pub fn body(&self) -> String {
        match self.provider {
            Provider::Anthropic => json!({"content":[{"type":"text","text":self.text}],"stop_reason":self.stop}).to_string(),
            Provider::OpenRouter => {
                if let (Some(e), true) = (&self.error, self.text.is_empty()) {
                    return json!({"error": e}).to_string();
                }
                json!({"choices":[{"message":{"content":self.text},"finish_reason":self.stop}]}).to_string()
            }
            Provider::Gemini => {
                let mut v = json!({"candidates":[{"content":{"parts":[{"text":self.text}]},"finishReason":self.stop}]});
                if let Some(p) = &self.prompt_feedback {
                    v["promptFeedback"] = p.clone();
                }
                v.to_string()
            }
        }
    }
}

/// The `data:` payload of one SSE event block (lines joined), or None for
/// `[DONE]` and an empty block.
pub fn sse_data(block: &str) -> Option<String> {
    let data: Vec<&str> = block.lines().filter(|l| l.starts_with("data:")).map(|l| l[5..].strip_prefix(' ').unwrap_or(&l[5..])).collect();
    let d = data.join("\n");
    (!d.is_empty() && d != "[DONE]").then_some(d)
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    #[test]
    fn streamed_replies_fold_into_the_normal_shape() {
        let mut f = StreamFolder::new(Provider::Anthropic);
        for ev in [r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hel"}}"#, r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"lo"}}"#, r#"{"type":"message_delta","delta":{"stop_reason":"max_tokens"}}"#] {
            f.feed(&serde_json::from_str(ev).unwrap()).unwrap();
        }
        assert_eq!(f.text(), "Hello");
        let r = parse_reply(Provider::Anthropic, &f.body(), 200).unwrap();
        assert_eq!((r.text.as_str(), r.stop_reason.as_deref()), ("Hello", Some("max_tokens")));
        let mut f = StreamFolder::new(Provider::Anthropic);
        assert!(f.feed(&serde_json::from_str(r#"{"type":"error","error":{"message":"boom"}}"#).unwrap()).is_err());

        let mut f = StreamFolder::new(Provider::OpenRouter);
        f.feed(&serde_json::from_str(r#"{"choices":[{"delta":{"content":"a"}}]}"#).unwrap()).unwrap();
        f.feed(&serde_json::from_str(r#"{"choices":[{"delta":{"content":"b"},"finish_reason":"length"}]}"#).unwrap()).unwrap();
        assert_eq!(parse_reply(Provider::OpenRouter, &f.body(), 200).unwrap().stop_reason.as_deref(), Some("max_tokens"));

        let mut f = StreamFolder::new(Provider::Gemini);
        f.feed(&serde_json::from_str(r#"{"candidates":[{"content":{"parts":[{"text":"x","thought":true},{"text":"y"}]}}]}"#).unwrap()).unwrap();
        assert_eq!(f.text(), "y");
        assert_eq!(parse_reply(Provider::Gemini, &f.body(), 200).unwrap().text, "y");
    }

    #[test]
    fn sse_blocks_yield_their_data() {
        assert_eq!(sse_data("event: x\ndata: {\"a\":1}").as_deref(), Some("{\"a\":1}"));
        assert_eq!(sse_data("data: [DONE]"), None);
        assert_eq!(sse_data(": comment"), None);
        assert_eq!(sse_data("data: a\ndata: b").as_deref(), Some("a\nb"));
    }
}
