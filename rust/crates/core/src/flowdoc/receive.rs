//! What ` (send to speech doc) picked up, as flow rows (`flow-receive.ts`).

use serde_json::Value;

use super::{cite::short_cite, Cell};

pub struct SendRun {
    /// The pocket these rows came under; None lands in the open tab.
    pub pocket: Option<String>,
    /// None is a blank spacer row.
    pub rows: Vec<Option<Cell>>,
}

/// `items`: what `plugin_extract::extract` returns. `titles`: write pocket,
/// hat and block titles as rows.
pub fn plan_send(items: &[Value], titles: bool) -> Vec<SendRun> {
    let mut runs = Vec::new();
    let mut run = SendRun { pocket: None, rows: Vec::new() };
    let (mut in_hat, mut in_block) = (false, false);
    // Is the run's last row a card still waiting for its cite?
    let mut waiting = false;
    let space = |run: &mut SendRun| {
        if run.rows.last().is_some_and(Option::is_some) {
            run.rows.push(None);
        }
    };
    for item in items {
        let text = item["text"].as_str().unwrap_or("").to_string();
        let src = item["source"].as_str().map(str::to_string);
        match item["kind"].as_str().unwrap_or("") {
            "pocket" => {
                if !run.rows.is_empty() || run.pocket.is_some() {
                    runs.push(run);
                }
                run = SendRun { pocket: Some(text.clone()), rows: Vec::new() };
                (in_hat, in_block, waiting) = (false, false, false);
                if titles {
                    run.rows.push(Some(Cell { text, bold: true, dunder: true, src, ..Default::default() }));
                }
            }
            "hat" => {
                (in_hat, in_block, waiting) = (true, false, false);
                if titles {
                    space(&mut run);
                    run.rows.push(Some(Cell { text, bold: true, dunder: true, src, ..Default::default() }));
                    space(&mut run);
                }
            }
            "block" => {
                (in_block, waiting) = (true, false);
                if titles {
                    run.rows.push(Some(Cell { text, bold: true, underline: true, indent: in_hat as u8, src, ..Default::default() }));
                }
            }
            "tag" | "analytic" => {
                run.rows.push(Some(Cell { text, indent: in_hat as u8 + in_block as u8, src, ..Default::default() }));
                waiting = true;
            }
            "cite" if waiting => {
                if let Some(Some(c)) = run.rows.last_mut().filter(|c| c.as_ref().is_some_and(|c| !c.text.contains(" — "))) {
                    let short = short_cite(&text);
                    if !short.is_empty() {
                        c.text.push_str(&format!(" — {short}"));
                    }
                }
            }
            // An undertag is the card's sub-label; the flow has the tag.
            _ => {}
        }
    }
    while run.rows.last().is_some_and(Option::is_none) {
        run.rows.pop();
    }
    runs.push(run);
    runs.retain(|r| !r.rows.is_empty() || r.pocket.is_some());
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn short_cites() {
        for (full, want) in [
            ("Toth ’16 [Federico; May; University of Bologna]", "Toth '16"),
            ("Ralph Nader 25, Former presidential candidate", "Nader '25"),
            ("Rather 26 — Dan Rather. February 5.", "Rather 26"),
            ("Cutler & Klarnet 26 (profs)", "Cutler & Klarnet '26"),
            ("David Cutler and Ezra Klarnet 2026, Harvard", "Cutler & Klarnet '2026"),
            ("Smith et al. 24, prof", "Smith et al. '24"),
            ("Jan van der Berg ‘2k, prof", "van der Berg '2k"),
            ("Dr. Jane Doe, PhD 7/1", "Doe"),
            ("<<FOR REFERENCE>>", ""),
            (", just quals here", ""),
            ("", ""),
        ] {
            assert_eq!(short_cite(full), want, "{full}");
        }
    }

    #[test]
    fn rows_under_hats_and_blocks() {
        let i = |k: &str, t: &str| json!({ "kind": k, "text": t, "source": "s" });
        let items = [i("tag", "Loose"), i("pocket", "Cap K"), i("hat", "Link"), i("block", "L—AI"), i("tag", "AI bad"), i("cite", "Smith 24, prof"), i("undertag", "x"), i("analytic", "Extend")];
        let runs = plan_send(&items, true);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[1].pocket.as_deref(), Some("Cap K"));
        let rows: Vec<_> = runs[1].rows.iter().map(|r| r.as_ref().map_or("-".to_string(), |c| format!("{}{}", c.indent, c.text))).collect();
        assert_eq!(rows, ["0Cap K", "-", "0Link", "-", "1L—AI", "2AI bad — Smith '24", "2Extend"]);
        let bare = plan_send(&items, false);
        assert_eq!(bare[1].rows.len(), 2);
    }
}
