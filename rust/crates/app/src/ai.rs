//! The AI client's network half (`llm.ts`): one blocking call with the
//! request timeout, the one automatic retry for a transient status, the
//! retry without `temperature` when a model refuses it, and streaming. What
//! gets built and how replies and errors read is in `core::llm`.

use std::io::{BufRead, Read};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use cardmirror_core::llm::*;

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().try_proxy_from_env(true).timeout_connect(Duration::from_secs(20)).timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS)).build()
}

fn net_error(provider: Provider, e: impl std::fmt::Display) -> LlmError {
    LlmError::new(format!("Network error contacting {}: {e}", provider.name()), None, Kind::Network)
}

/// One model call. `on_text` gets everything received so far each time more
/// arrives (the reply is the same as without it).
pub fn call_blocking(cfg: &AiConfig, req: &Request, temperature: Option<f64>, on_text: Option<&dyn Fn(&str)>) -> Result<Reply, LlmError> {
    let provider = cfg.provider;
    let model = req.model.clone().unwrap_or_else(|| cfg.resolve_model());
    let mut temperature = temperature;
    let mut transient_retries = 1;
    let agent = agent();
    loop {
        let http = build_http(cfg, req, temperature, on_text.is_some())?;
        let mut r = agent.post(&http.url);
        for (k, v) in &http.headers {
            r = r.set(k, v);
        }
        match r.send_json(http.body) {
            Ok(resp) => {
                let status = resp.status();
                let body = match on_text {
                    Some(cb) => read_stream(provider, resp, cb)?,
                    None => resp.into_string().map_err(|e| net_error(provider, e))?,
                };
                return parse_reply(provider, &body, status);
            }
            Err(ureq::Error::Status(code, resp)) => {
                let retry_after = resp.header("retry-after").map(str::to_string);
                let body = resp.into_string().unwrap_or_default();
                let detail = serde_json::from_str::<serde_json::Value>(&body).ok().and_then(|v| v["error"]["message"].as_str().map(str::to_string)).unwrap_or_default();
                if temperature.is_some() && rejects_sampling(code, &detail) {
                    temperature = None;
                    continue;
                }
                if transient_retries > 0 {
                    if let Some(ms) = transient_retry_delay_ms(code, retry_after.as_deref()) {
                        transient_retries -= 1;
                        std::thread::sleep(Duration::from_millis(ms));
                        continue;
                    }
                }
                return Err(http_error(provider, code, &body, &model));
            }
            Err(e) => return Err(net_error(provider, e)),
        }
    }
}

fn read_stream(provider: Provider, resp: ureq::Response, on_text: &dyn Fn(&str)) -> Result<String, LlmError> {
    let mut folder = StreamFolder::new(provider);
    let mut reader = std::io::BufReader::new(resp.into_reader());
    let mut block = String::new();
    let mut line = String::new();
    let mut handle = |block: &str, folder: &mut StreamFolder| -> Result<(), LlmError> {
        if let Some(d) = sse_data(block) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&d) {
                if folder.feed(&v)? {
                    on_text(folder.text());
                }
            }
        }
        Ok(())
    };
    loop {
        line.clear();
        let n = reader.read_line(&mut line).map_err(|e| LlmError::new(format!("The connection to {} dropped mid-reply: {e}", provider.name()), None, Kind::Network))?;
        if n == 0 {
            break;
        }
        if line.trim_end_matches(['\r', '\n']).is_empty() {
            handle(&block, &mut folder)?;
            block.clear();
        } else {
            block.push_str(line.trim_end_matches(['\r', '\n']));
            block.push('\n');
        }
    }
    if !block.trim().is_empty() {
        handle(&block, &mut folder)?;
    }
    let _ = reader.read(&mut []);
    Ok(folder.body())
}

/// What a background call reports back: a partial text, or the final result.
pub enum AiEvent {
    Partial(u64, String),
    Done(u64, Result<Reply, LlmError>),
}

/// Runs calls on threads and hands their events to the UI thread.
pub struct AiHub {
    tx: Sender<AiEvent>,
    pub rx: Receiver<AiEvent>,
    next: u64,
}

impl Default for AiHub {
    fn default() -> Self {
        let (tx, rx) = channel();
        AiHub { tx, rx, next: 0 }
    }
}

impl AiHub {
    /// Start a call; its events carry the returned id.
    pub fn call(&mut self, cfg: AiConfig, req: Request, temperature: Option<f64>, stream: bool, ctx: &eframe::egui::Context) -> u64 {
        self.next += 1;
        let id = self.next;
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let res = if stream {
                let (t2, c2) = (tx.clone(), c.clone());
                let cb = move |s: &str| {
                    let _ = t2.send(AiEvent::Partial(id, s.to_string()));
                    c2.request_repaint();
                };
                call_blocking(&cfg, &req, temperature, Some(&cb))
            } else {
                call_blocking(&cfg, &req, temperature, None)
            };
            let _ = tx.send(AiEvent::Done(id, res));
            c.request_repaint();
        });
        id
    }
}

impl AiHub {
    /// The same for something done on this computer.
    pub fn run(&mut self, work: impl FnOnce() -> Result<Reply, LlmError> + Send + 'static, ctx: &eframe::egui::Context) -> u64 {
        self.next += 1;
        let id = self.next;
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(AiEvent::Done(id, work()));
            c.request_repaint();
        });
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the network: a made-up key must come back as an auth error, which
    /// proves the request reaches the provider and the answer is classified.
    #[test]
    #[ignore]
    fn a_bad_key_reads_as_an_auth_error() {
        let cfg = AiConfig { enabled: true, anthropic_key: "sk-ant-not-a-real-key".into(), ..Default::default() };
        let req = Request { messages: vec![Message::user("hi")], max_tokens: Some(16), ..Default::default() };
        let e = call_blocking(&cfg, &req, None, None).unwrap_err();
        eprintln!("{e}");
        assert_eq!(e.kind, Kind::Auth, "{e}");
    }
}
