//! Blog-account entitlement, the pure decision core (`pairing-entitlement.ts`).
//!
//! The entitlement is a relay-minted bearer bound to this machine's routing
//! code. Everything here is side-effect free: the rules the relay contract
//! depends on (validity slack, the renewal window, the `/connect` response
//! taxonomy) so they test without a network.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EntitlementState {
    pub entitlement: String,
    /// Epoch ms.
    #[serde(rename = "expiresAt")]
    pub expires_at: u64,
    /// The member email the relay reported ("" unknown).
    pub email: String,
}

/// Validate a parsed `pairing-entitlement.json`.
pub fn parse_stored(v: &Value) -> Option<EntitlementState> {
    Some(EntitlementState { entitlement: v.get("entitlement")?.as_str()?.to_string(), expires_at: v.get("expiresAt")?.as_f64()? as u64, email: v.get("email").and_then(|e| e.as_str()).unwrap_or("").to_string() })
}

/// The entitlement usable as a bearer now (60 s slack so it never expires mid-request).
pub fn entitlement_if_valid(state: Option<&EntitlementState>, now: u64) -> Option<&EntitlementState> {
    state.filter(|s| s.expires_at > now + 60_000)
}

/// Whether a code-less renewal is due: inside the final 24 h (or past expiry,
/// which the relay honors for a 30-day grace), or when the stored state
/// predates the email echo.
pub fn renewal_due(state: &EntitlementState, now: u64) -> bool {
    !(!state.email.is_empty() && state.expires_at.saturating_sub(now) > 24 * 3600 * 1000 && state.expires_at > now)
}

/// One of the member's active seats, as the relay lists them in a seat-limit 409.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SeatCandidate {
    pub routing_code: String,
    pub bound_at: String,
    pub last_seen_at: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ConnectOutcome {
    pub ok: bool,
    pub error: Option<String>,
    pub expires_at: Option<u64>,
    pub email: Option<String>,
    pub limit: Option<u64>,
    /// The seat the relay would unlink (routing code, bound at).
    pub would_evict: Option<(String, String)>,
    /// Present when the relay supports the seat picker; empty = legacy oldest-machine confirm.
    pub candidates: Vec<SeatCandidate>,
    pub retry_code: Option<String>,
}

/// How long to leave code-less renewal alone after an outcome (ms): refusals
/// only a person can fix wait 6 h, transient ones 15 min, success and
/// eviction nothing. A pasted connect code always bypasses the wait.
pub fn renewal_retry_delay_ms(o: &ConnectOutcome) -> u64 {
    if o.ok {
        return 0;
    }
    match o.error.as_deref() {
        Some("subscription" | "badCode" | "unsupported") => 6 * 3600 * 1000,
        Some("evicted") => 0,
        _ => 15 * 60 * 1000,
    }
}

pub struct Interpretation {
    pub outcome: ConnectOutcome,
    /// `Some(Some(s))` binds or renews, `Some(None)` clears (eviction), `None` leaves it.
    pub next: Option<Option<EntitlementState>>,
    pub evicted: bool,
}

/// Membership-lapse flag after an outcome: a 403 marks it lapsed, any
/// success or an eviction clears it, everything else says nothing about it.
pub fn next_lapsed(prev: bool, o: &ConnectOutcome, evicted: bool) -> bool {
    if o.ok || evicted {
        return false;
    }
    if o.error.as_deref() == Some("subscription") {
        return true;
    }
    prev
}

fn fail(error: &str) -> Interpretation {
    Interpretation { outcome: ConnectOutcome { error: Some(error.into()), ..Default::default() }, next: None, evicted: false }
}

/// Map a `/relay/connect` response onto the outcome and the state change.
/// 200 binds or renews (keeping the last email when the lookup blanked it),
/// 409 is the seat-limit confirm or a visible eviction, 401 a bad code, 403 a
/// lapsed membership, 404 a relay without accounts.
pub fn interpret_connect(status: u16, body: &Value, prev: Option<&EntitlementState>) -> Interpretation {
    if (200..300).contains(&status) {
        if let (Some(ent), Some(exp)) = (body["entitlement"].as_str(), body["expiresAt"].as_f64()) {
            let email = body["email"].as_str().filter(|e| !e.is_empty()).map(str::to_string).or_else(|| prev.map(|p| p.email.clone())).unwrap_or_default();
            let next = EntitlementState { entitlement: ent.to_string(), expires_at: exp as u64, email: email.clone() };
            return Interpretation { outcome: ConnectOutcome { ok: true, expires_at: Some(next.expires_at), email: Some(email), ..Default::default() }, next: Some(Some(next)), evicted: false };
        }
    }
    let d = &body["detail"];
    if status == 409 && d["error"] == "seatLimit" {
        let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let candidates = d["candidates"].as_array().map(|a| a.iter().map(|c| SeatCandidate { routing_code: s(c, "routingCode"), bound_at: s(c, "boundAt"), last_seen_at: s(c, "lastSeenAt"), label: s(c, "label") }).collect()).unwrap_or_default();
        let would = d.get("wouldEvict").filter(|w| w.is_object()).map(|w| (s(w, "routingCode"), s(w, "boundAt")));
        return Interpretation { outcome: ConnectOutcome { error: Some("seatLimit".into()), limit: d["limit"].as_u64(), would_evict: would, candidates, retry_code: d["retryCode"].as_str().map(str::to_string), ..Default::default() }, next: None, evicted: false };
    }
    if status == 409 && d["error"] == "youWereEvicted" {
        return Interpretation { outcome: ConnectOutcome { error: Some("evicted".into()), ..Default::default() }, next: Some(None), evicted: true };
    }
    match status {
        401 => fail("badCode"),
        403 => fail("subscription"),
        404 => fail("unsupported"),
        n => fail(&format!("http {n}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn st(exp: u64, email: &str) -> EntitlementState {
        EntitlementState { entitlement: "tok".into(), expires_at: exp, email: email.into() }
    }

    #[test]
    fn validity_and_renewal_windows() {
        let now = 1_000_000_000;
        assert!(entitlement_if_valid(Some(&st(now + 61_000, "a")), now).is_some());
        assert!(entitlement_if_valid(Some(&st(now + 59_000, "a")), now).is_none());
        let day = 24 * 3600 * 1000;
        assert!(!renewal_due(&st(now + 2 * day, "a@b.c"), now));
        assert!(renewal_due(&st(now + day / 2, "a@b.c"), now));
        assert!(renewal_due(&st(now - 5, "a@b.c"), now));
        // A state from before the email echo renews at once so the status line fills in.
        assert!(renewal_due(&st(now + 9 * day, ""), now));
    }

    #[test]
    fn a_good_response_binds_and_keeps_the_last_email() {
        let prev = st(1, "old@x.y");
        let i = interpret_connect(200, &json!({"entitlement": "new", "expiresAt": 5000.0}), Some(&prev));
        assert!(i.outcome.ok);
        assert_eq!(i.next, Some(Some(EntitlementState { entitlement: "new".into(), expires_at: 5000, email: "old@x.y".into() })));
        let j = interpret_connect(200, &json!({"entitlement": "n", "expiresAt": 1, "email": "me@x.y"}), None);
        assert_eq!(j.outcome.email.as_deref(), Some("me@x.y"));
    }

    #[test]
    fn errors_map_to_the_relays_contract() {
        let seat = json!({"detail": {"error": "seatLimit", "limit": 2, "retryCode": "RC", "wouldEvict": {"routingCode": "r1", "boundAt": "t"}, "candidates": [{"routingCode": "r1", "boundAt": "t", "label": "Mac"}]}});
        let i = interpret_connect(409, &seat, None);
        assert_eq!(i.outcome.error.as_deref(), Some("seatLimit"));
        assert_eq!((i.outcome.limit, i.outcome.candidates.len(), i.outcome.retry_code.as_deref()), (Some(2), 1, Some("RC")));
        assert_eq!(i.outcome.candidates[0].label, "Mac");
        assert!(i.next.is_none());
        let e = interpret_connect(409, &json!({"detail": {"error": "youWereEvicted"}}), Some(&st(1, "a")));
        assert!(e.evicted);
        assert_eq!(e.next, Some(None));
        for (code, want) in [(401, "badCode"), (403, "subscription"), (404, "unsupported"), (500, "http 500")] {
            assert_eq!(interpret_connect(code, &json!({}), None).outcome.error.as_deref(), Some(want));
        }
    }

    #[test]
    fn backoff_and_lapse_flag() {
        let out = |e: &str| ConnectOutcome { error: Some(e.into()), ..Default::default() };
        assert_eq!(renewal_retry_delay_ms(&out("subscription")), 6 * 3600 * 1000);
        assert_eq!(renewal_retry_delay_ms(&out("network")), 15 * 60 * 1000);
        assert_eq!(renewal_retry_delay_ms(&out("evicted")), 0);
        assert_eq!(renewal_retry_delay_ms(&ConnectOutcome { ok: true, ..Default::default() }), 0);
        assert!(next_lapsed(false, &out("subscription"), false));
        assert!(next_lapsed(true, &out("network"), false));
        assert!(!next_lapsed(true, &ConnectOutcome { ok: true, ..Default::default() }, false));
        assert!(!next_lapsed(true, &out("evicted"), true));
    }
}
