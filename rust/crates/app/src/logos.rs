//! Logos search from the app's side (`logos-search.ts` + the palette's `g`
//! source): the two HTTP calls, the 450 ms pause before a query goes out
//! (each one is a multi-second round trip to someone else's server), and
//! latest-wins results. The shapes and the card builder are in `core::logos`.

use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use cardmirror_core::logos::{build_card_paras, parse_card, parse_results, LogosResult, LOGOS_API};
use cardmirror_core::Para;

const DEBOUNCE: Duration = Duration::from_millis(450);

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().try_proxy_from_env(true).timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(30)).build()
}

fn search(q: &str) -> Result<Vec<LogosResult>, String> {
    let url = format!("{LOGOS_API}/query?search={}&cursor=0", url_encode(q));
    let body = agent().get(&url).call().map_err(|e| match e {
        ureq::Error::Status(c, _) => format!("Logos search failed (HTTP {c})"),
        e => e.to_string(),
    })?;
    Ok(parse_results(&body.into_string().map_err(|e| e.to_string())?))
}

fn fetch_card(id: &str) -> Result<cardmirror_core::logos::LogosCard, String> {
    let url = format!("{LOGOS_API}/card?id={}", url_encode(id));
    let body = agent().get(&url).call().map_err(|e| match e {
        ureq::Error::Status(c, _) => format!("Couldn't load the card from Logos (HTTP {c})"),
        e => e.to_string(),
    })?;
    parse_card(&body.into_string().map_err(|e| e.to_string())?)
}

fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

#[derive(Default)]
pub struct State {
    /// Counts answers, so a search knows when to run again.
    pub rev: u64,
    /// The query `rows` answers.
    asked: String,
    rows: Vec<LogosResult>,
    /// The last query that failed, and why (so a redraw doesn't start it again).
    error: Option<(String, String)>,
    /// Waiting out the pause, or in flight.
    pending: Option<String>,
    due: Option<Instant>,
    rx: Option<Receiver<(String, Result<Vec<LogosResult>, String>)>>,
    fetching: Option<Receiver<Result<Vec<Para>, String>>>,
    /// A card being fetched for the right-click preview (its title, for the window).
    previewing: Option<(String, String, Receiver<Result<Vec<Para>, String>>)>,
}

pub enum Answer<'a> {
    Rows(&'a [LogosResult]),
    Searching,
    Failed(&'a str),
}

impl State {
    /// Called every frame with the query the bar wants Logos to answer (None:
    /// not a Logos search right now).
    pub fn want(&mut self, q: Option<&str>, ctx: &eframe::egui::Context) {
        // Collect an answer that arrived.
        if let Some(rx) = &self.rx {
            while let Ok((query, res)) = rx.try_recv() {
                if self.pending.as_deref() == Some(query.as_str()) {
                    self.rev += 1;
                    self.pending = None;
                    match res {
                        Ok(rows) => {
                            self.asked = query;
                            self.rows = rows;
                            self.error = None;
                        }
                        Err(e) => self.error = Some((query, e)),
                    }
                }
            }
        }
        let Some(q) = q.map(str::trim).filter(|q| !q.is_empty()) else {
            self.pending = None;
            self.due = None;
            return;
        };
        if self.asked == q || self.error.as_ref().is_some_and(|(e, _)| e == q) || (self.pending.as_deref() == Some(q) && self.due.is_none()) {
            return;
        }
        if self.pending.as_deref() != Some(q) {
            self.pending = Some(q.to_string());
            self.rev += 1;
            self.due = Some(Instant::now() + DEBOUNCE);
        }
        match self.due {
            Some(d) if Instant::now() >= d => {
                self.due = None;
                let (tx, rx) = channel();
                self.rx = Some(rx);
                let (query, c) = (q.to_string(), ctx.clone());
                std::thread::spawn(move || {
                    let r = search(&query);
                    let _ = tx.send((query, r));
                    c.request_repaint();
                });
            }
            Some(d) => ctx.request_repaint_after(d.saturating_duration_since(Instant::now())),
            None => {}
        }
    }

    /// Forget a failed search, so it is tried again.
    pub fn retry(&mut self) {
        self.error = None;
        self.rev += 1;
    }

    pub fn answer(&self, q: &str) -> Answer<'_> {
        let q = q.trim();
        if self.asked == q {
            Answer::Rows(&self.rows)
        } else if let Some((e, m)) = self.error.as_ref().filter(|(e, _)| e == q) {
            let _ = e;
            Answer::Failed(m)
        } else {
            Answer::Searching
        }
    }

    /// Fetch the card in full (on a thread) and build its paragraphs.
    pub fn start_fetch(&mut self, id: &str, highlight: &str, ctx: &eframe::egui::Context) {
        let (tx, rx) = channel();
        self.fetching = Some(rx);
        let (id, hl, c) = (id.to_string(), highlight.to_string(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(fetch_card(&id).map(|card| build_card_paras(&card, &hl)));
            c.request_repaint();
        });
    }

    pub fn start_preview(&mut self, id: &str, title: &str, sub: &str, highlight: &str, ctx: &eframe::egui::Context) {
        let (tx, rx) = channel();
        self.previewing = Some((title.to_string(), sub.to_string(), rx));
        let (id, hl, c) = (id.to_string(), highlight.to_string(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(fetch_card(&id).map(|card| build_card_paras(&card, &hl)));
            c.request_repaint();
        });
    }

    pub fn take_preview(&mut self) -> Option<(String, String, Result<Vec<Para>, String>)> {
        let r = self.previewing.as_ref()?.2.try_recv().ok()?;
        let (title, sub, _) = self.previewing.take()?;
        Some((title, sub, r))
    }

    pub fn fetching(&self) -> bool {
        self.fetching.is_some()
    }

    pub fn take_fetched(&mut self) -> Option<Result<Vec<Para>, String>> {
        let r = self.fetching.as_ref()?.try_recv().ok()?;
        self.fetching = None;
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queries_are_percent_encoded() {
        assert_eq!(url_encode("a b&c/ü"), "a%20b%26c%2F%C3%BC");
    }
}
