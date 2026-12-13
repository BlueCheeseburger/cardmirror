//! One color per person (`user-color.ts`). It comes from their pairing code,
//! so it is the same on every machine and changes only when they regenerate
//! the code; without a code, from the session's peer id. Never red. Every
//! color is `hsl(hue, 70%, 45%)`, so a hue is all there is to know.

const RED_FROM: u32 = 335;
const RED_TO: u32 = 28;
const SPAN: u32 = RED_FROM - RED_TO;

/// FNV-1a over UTF-16 units.
fn hash32(s: &str) -> u32 {
    s.encode_utf16().fold(0x811c_9dc5, |h, u| (h ^ u as u32).wrapping_mul(0x0100_0193))
}

/// The hue for a pairing code; None for an empty one.
pub fn hue_for_code(code: &str) -> Option<u32> {
    let c: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    (!c.is_empty()).then(|| RED_TO + hash32(&c) % SPAN)
}

/// The fallback, from a session peer id.
pub fn peer_hue(peer: &str) -> u32 {
    RED_TO + hash32(&format!("peer:{peer}")) % SPAN
}

/// The hue to draw for a partner: the one they sent when it is a plain
/// `hsl(h, s%, l%)` that isn't red, else their peer id's.
pub fn display_hue(sent: Option<&str>, peer: &str) -> u32 {
    let parse = |s: &str| -> Option<u32> {
        let mut parts = s.trim().strip_prefix("hsl(")?.strip_suffix(')')?.split(',').map(str::trim);
        let hue: f64 = parts.next()?.parse().ok()?;
        let pct = |p: Option<&str>| p.and_then(|p| p.strip_suffix('%')).is_some_and(|n| n.parse::<f64>().is_ok());
        (pct(parts.next()) && pct(parts.next()) && parts.next().is_none() && (0.0..=360.0).contains(&hue)).then_some(hue as u32)
    };
    sent.and_then(parse).filter(|h| (RED_TO..RED_FROM).contains(h)).unwrap_or_else(|| peer_hue(peer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_electron_app_and_is_never_red() {
        // From `colorForPairingCode` / `peerColor` in user-color.ts.
        assert_eq!(hue_for_code(" cmk1.ab cd "), hue_for_code("cmk1.abcd"));
        assert_eq!(hue_for_code("  "), None);
        assert_eq!(hash32("a"), 0xe40c_292c);
        for i in 0..500 {
            assert!((RED_TO..RED_FROM).contains(&peer_hue(&i.to_string())));
        }
        assert_eq!(display_hue(Some("hsl(210, 70%, 45%)"), "x"), 210);
        for bad in ["hsl(5, 70%, 45%)", "red", "hsl(210, 70%, 45%); x", "hsl(340,1%,1%)"] {
            assert_eq!(display_hue(Some(bad), "x"), peer_hue("x"), "{bad}");
        }
    }
}
