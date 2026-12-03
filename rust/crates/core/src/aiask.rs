//! Ask AI About Selection (`explain-context.ts`, `flashcard-gen.ts`): the
//! context a question carries, the coach prompt, `@AI` mentions, and the
//! flashcard Convert step.

use base64::Engine as _;
use serde_json::Value;

use crate::llm::{Block, Message};
use crate::model::{Doc, Kind, IMAGE_CHAR};
use crate::Pos;

/// Images sent to the model per request.
pub const MAX_EXPLAIN_IMAGES: usize = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExplainContext {
    pub selection: String,
    pub paragraphs: Vec<String>,
    pub tag: Option<String>,
    pub analytic: Option<String>,
    pub undertags: Vec<String>,
    pub cites: Vec<String>,
    /// (media type, base64) of vision-supported images inside the selection.
    pub images: Vec<(String, String)>,
}

const VISION: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

fn vision_images(doc: &Doc, from: Pos, to: Pos) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for p in doc.slice(from, to) {
        for r in &p.runs {
            if let Some(img) = &r.image {
                if VISION.contains(&img.content_type.as_str()) && !img.data.is_empty() {
                    out.push((img.content_type.clone(), base64::engine::general_purpose::STANDARD.encode(&img.data)));
                }
            }
        }
    }
    out
}

/// How many vision-supported images the selection holds (for "the AI will see the first 5 of N").
pub fn count_selection_images(doc: &Doc, from: Pos, to: Pos) -> usize {
    doc.slice(from, to).iter().flat_map(|p| p.runs.iter()).filter(|r| r.image.as_ref().map_or(false, |i| VISION.contains(&i.content_type.as_str()) && !i.data.is_empty())).count()
}

/// `buildExplainContext`: None for an empty selection.
pub fn build_context(doc: &Doc, from: Pos, to: Pos) -> Option<ExplainContext> {
    if from == to {
        return None;
    }
    let mut images = vision_images(doc, from, to);
    images.truncate(MAX_EXPLAIN_IMAGES);
    let selection = doc.text_in(from, to).replace(IMAGE_CHAR, "").trim().to_string();
    if selection.is_empty() && images.is_empty() {
        return None;
    }
    let mut paragraphs: Vec<String> = Vec::new();
    for i in from.para..=to.para.min(doc.paras.len().saturating_sub(1)) {
        let t = doc.paras[i].text().replace(IMAGE_CHAR, "").trim().to_string();
        if !t.is_empty() && !paragraphs.contains(&t) {
            paragraphs.push(t);
        }
    }
    // The card the selection starts in: back to its Tag or Analytic.
    let mut start = None;
    for i in (0..=from.para.min(doc.paras.len().saturating_sub(1))).rev() {
        match doc.paras[i].kind {
            Kind::Tag | Kind::Analytic => {
                start = Some(i);
                break;
            }
            Kind::Normal | Kind::Undertag | Kind::Raw => {}
            _ => break,
        }
    }
    let mut ctx = ExplainContext { selection, paragraphs, images, ..Default::default() };
    let Some(start) = start else { return Some(ctx) };
    let mut have_head = false;
    for p in &doc.paras[doc.card_range(start)] {
        let t = p.text().replace(IMAGE_CHAR, "").trim().to_string();
        match p.kind {
            Kind::Tag if !have_head => {
                have_head = true;
                ctx.tag = Some(t).filter(|t| !t.is_empty());
            }
            Kind::Analytic if !have_head => {
                have_head = true;
                ctx.analytic = Some(t).filter(|t| !t.is_empty());
            }
            Kind::Undertag if !t.is_empty() => ctx.undertags.push(t),
            Kind::Normal if p.has_cite() && !t.is_empty() => ctx.cites.push(t),
            _ => {}
        }
    }
    Some(ctx)
}

/// `formatExplainPrompt`.
pub fn format_prompt(question: &str, c: &ExplainContext) -> String {
    let mut parts: Vec<String> = vec![format!("Question: {}", question.trim()), String::new()];
    if !c.selection.is_empty() {
        parts.extend(["Selected text:".into(), "\"\"\"".into(), c.selection.clone(), "\"\"\"".into()]);
    } else if !c.images.is_empty() {
        parts.push(if c.images.len() == 1 { "The user selected an image (attached). Answer about it.".into() } else { format!("The user selected {} images (attached). Answer about them.", c.images.len()) });
    }
    if !c.paragraphs.is_empty() {
        parts.push(String::new());
        parts.push("Source paragraph(s):".into());
        for p in &c.paragraphs {
            parts.extend(["\"\"\"".into(), p.clone(), "\"\"\"".into()]);
        }
    }
    if c.tag.is_some() || c.analytic.is_some() || !c.undertags.is_empty() || !c.cites.is_empty() {
        parts.push(String::new());
        parts.push("Surrounding context (from the card this selection is part of):".into());
        if let Some(t) = &c.tag {
            parts.push(format!("Tag: {t}"));
        }
        if let Some(a) = &c.analytic {
            parts.push(format!("Analytic: {a}"));
        }
        parts.extend(c.undertags.iter().map(|u| format!("Undertag: {u}")));
        parts.extend(c.cites.iter().map(|u| format!("Cite: {u}")));
    }
    parts.join("\n")
}

/// `formatExplainFirstTurn`: images first, then the text.
pub fn first_turn(question: &str, c: &ExplainContext) -> Message {
    let text = format_prompt(question, c);
    let mut content: Vec<Block> = c.images.iter().map(|(m, d)| Block::Image { media_type: m.clone(), data: d.clone() }).collect();
    content.push(Block::Text(text));
    Message { assistant: false, content }
}

/// One turn of a thread as the model sees it.
pub struct Turn {
    pub ai: bool,
    pub text: String,
}

/// The multi-turn message list: AI turns are `assistant`, the first user
/// turn carries the context, later ones are plain, empty ones are skipped.
pub fn thread_messages(turns: &[Turn], c: &ExplainContext) -> Vec<Message> {
    let mut out = Vec::new();
    for (i, t) in turns.iter().enumerate() {
        if t.text.trim().is_empty() {
            continue;
        }
        if t.ai {
            out.push(Message::assistant(t.text.clone()));
        } else if !turns[..i].iter().any(|p| !p.ai && !p.text.trim().is_empty()) {
            out.push(first_turn(&t.text, c));
        } else {
            out.push(Message::user(t.text.clone()));
        }
    }
    out
}

pub const EXPLAIN_SYSTEM_PROMPT: &str = "You are a research coach embedded in a competitive-debate document editor. A user has selected a passage from a debate card and asked a question about it. Use the surrounding context (tag, analytic, cite) to interpret the selection.\n\nDefault to 3\u{2013}4 sentences of plain prose. Don't aim to answer the question directly \u{2014} prioritize giving the user enough background to situate the question within the relevant literature: what field handles this, who the central authors or schools of thought are, and which concepts / debates / theoretical frames matter. Recommend AUTHORS and CONCEPTS the user can look up; do NOT recommend specific texts (book titles, article titles, journal issues). The user will find the right sources themselves once they have the names and the vocabulary.\n\nFor follow-up replies in an ongoing thread, be much terser. Up to four sentences, but go shorter if the question can be answered in one or two. Don't repeat context the user has already seen.\n\nException \u{2014} translation requests: if the user asks you to translate the selection (or part of it) into another language, just return the translation. No background, no commentary, no scaffolding \u{2014} translation only.\n\nFormatting: you may use **bold** for the key authors or concepts and *italic* for emphasis or terms, sparingly. Nothing else: no underline, bullet lists, headings, links, code or other markdown. The comment surface shows any other formatting characters literally. Translations are plain text with no formatting.";

/// An `@AI` mention (case-insensitive, bounded by non-word characters).
pub fn has_ai_mention(text: &str) -> bool {
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    let alnum = |c: char| c.is_ascii_alphanumeric();
    (0..lower.len().saturating_sub(2)).any(|i| {
        lower[i] == '@' && lower[i + 1] == 'a' && lower[i + 2] == 'i' && (i == 0 || !alnum(lower[i - 1])) && lower.get(i + 3).map_or(true, |c| !alnum(*c))
    })
}

// ---------------------------------------------------------------- flashcards

#[derive(Clone, Debug, PartialEq)]
pub struct NewCard {
    pub cloze: bool,
    pub front: String,
    pub back: String,
}

pub const FLASHCARD_SYSTEM_PROMPT: &str = "You are a flashcard author embedded in a competitive-debate research editor. The user highlighted a passage in a debate card and then had a short Q&A conversation with an AI about it. Write exactly ONE spaced-repetition flashcard that reinforces what THIS user found worth understanding \u{2014} it will be reviewed in isolation, months later, with no access to the source.\n\nWHAT TO TARGET (most important): the user's highlight, their questions, and the card's tag are strong signals of what they personally care about \u{2014} stronger than whatever the source author emphasizes. Read their questions to infer the ANGLE they're after (a cause, a contrast, a mechanism, a definition, an implication, a surprising magnitude) and build the card around THAT. Don't test an incidental detail, the inner workings of a metaphor, or example trivia just because it's present. If they asked 'why', test the reason; if they asked how X differs from Y, test the contrast.\n\nFORMAT \u{2014} default to Q&A: prefer a question/answer pair. Use a cloze deletion ONLY when the passage's exact, evocative wording is itself the thing worth remembering (uncommon); then write one sentence with the single deletion wrapped in {{double braces}} and leave the answer empty. Cloze tends to reward shallow pattern-matching, so when in doubt, write Q&A.\n\nMAKE A PROMPT THAT STILL WORKS MONTHS LATER:\n- ATOMIC \u{2014} one thing only (the most important rule): the card must test a SINGLE fact or idea with a single thing to recall. Review here is graded as a binary Remembered/Forgot, so a compound card you only half-remember can't be scored and quietly corrupts its schedule. Do NOT join two asks with 'and'/'or', do NOT ask for a list or 'the three X', and do NOT pair a fact with its reason/significance in one card. If the passage holds several ideas worth keeping, pick the ONE the user's angle points to \u{2014} richness goes in SEPARATE cards (they can convert again), never in one fat card.\n- Self-contained: answerable without the source. Name the actor / framework / study / author the question depends on \u{2014} never lean on 'the passage', 'the author', or 'this approach' without naming it. If the question makes you ask 'which one?' or 'according to whom?', add the missing anchor.\n- Unambiguous: the question must admit ONE specific answer. Avoid 'a/an' phrasings, 'primary/main/key' rankings the source doesn't establish, and open 'why does this matter' framings that invite many valid answers.\n- Deep, not shallow: test the concept, causal link, or distinction \u{2014} not a count, name, date, or label unless that exact fact is the insight. No yes/no questions.\n- Concise: say it in as few words as possible; cut formal filler ('the fundamental distinction that delineates' -> 'the distinction between'). Keep necessary technical terms \u{2014} precision isn't wordiness.\nKeep the QUESTION tight (it's what cues recall); the answer is the one thing being recalled \u{2014} at most a brief clarifying clause, never extra facts piled on for completeness.\n\nOUTPUT: return ONLY a JSON object \u{2014} no prose, no code fence, no explanation \u{2014} in one of these shapes:\n{\"type\": \"qa\", \"front\": \"<question>\", \"back\": \"<answer>\"}\n{\"type\": \"cloze\", \"front\": \"<sentence with a {{deletion}}>\", \"back\": \"\"}";

/// `formatFlashcardPrompt`: the highlight and its card context, the user's
/// questions as the angle signal, the AI's replies as background.
pub fn format_flashcard_prompt(c: &ExplainContext, turns: &[Turn]) -> String {
    let mut p: Vec<String> = vec!["Highlighted passage (the user selected this):".into(), "\"\"\"".into(), c.selection.clone(), "\"\"\"".into()];
    if !c.paragraphs.is_empty() {
        p.push(String::new());
        p.push("Surrounding source text:".into());
        for x in &c.paragraphs {
            p.extend(["\"\"\"".into(), x.clone(), "\"\"\"".into()]);
        }
    }
    let mut ctx: Vec<String> = Vec::new();
    if let Some(t) = &c.tag {
        ctx.push(format!("Tag (the heading this card sits under \u{2014} a signal of the user's angle): {t}"));
    }
    if let Some(a) = &c.analytic {
        ctx.push(format!("Analytic: {a}"));
    }
    ctx.extend(c.undertags.iter().map(|u| format!("Undertag: {u}")));
    ctx.extend(c.cites.iter().map(|u| format!("Cite: {u}")));
    if !ctx.is_empty() {
        p.push(String::new());
        p.push("Card context:".into());
        p.extend(ctx);
    }
    let qs: Vec<&str> = turns.iter().filter(|t| !t.ai && !t.text.trim().is_empty()).map(|t| t.text.trim()).collect();
    let ans: Vec<&str> = turns.iter().filter(|t| t.ai && !t.text.trim().is_empty()).map(|t| t.text.trim()).collect();
    if !qs.is_empty() {
        p.push(String::new());
        p.push("The user's questions (their angle \u{2014} weight these heavily):".into());
        p.extend(qs.iter().map(|q| format!("- {q}")));
    }
    if !ans.is_empty() {
        p.push(String::new());
        p.push("The AI's replies (background only \u{2014} test the passage, not these words):".into());
        p.extend(ans.iter().map(|q| format!("- {q}")));
    }
    p.push(String::new());
    p.push("Write one flashcard targeting the user's angle. Return JSON only.".into());
    p.join("\n")
}

/// `parseFlashcardReply`: the outermost `{...}` of the reply.
pub fn parse_flashcard_reply(text: &str) -> Option<NewCard> {
    let (a, b) = (text.find('{')?, text.rfind('}')?);
    if b <= a {
        return None;
    }
    let v: Value = serde_json::from_str(&text[a..=b]).ok()?;
    let cloze = match v["type"].as_str()? {
        "cloze" => true,
        "qa" => false,
        _ => return None,
    };
    let front = v["front"].as_str().unwrap_or("").trim().to_string();
    let back = v["back"].as_str().unwrap_or("").trim().to_string();
    if front.is_empty() || (!cloze && back.is_empty()) {
        return None;
    }
    Some(NewCard { cloze, front, back })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Para;

    fn card() -> Doc {
        let mut tag = Para::text_para(Kind::Tag, "Deterrence fails");
        tag.id = Some("h1".into());
        let mut cite = Para::text_para(Kind::Normal, "Smith 24");
        cite.runs[0].marks.evidence = Some(crate::model::Evidence::Cite);
        Doc::new(vec![Para::text_para(Kind::Hat, "Hat"), tag, Para::text_para(Kind::Undertag, "Under"), cite, Para::text_para(Kind::Normal, "Body of the card says things.")])
    }

    #[test]
    fn context_finds_the_card_around_the_selection() {
        let d = card();
        let c = build_context(&d, Pos::new(4, 0), Pos::new(4, 7)).unwrap();
        assert_eq!(c.selection, "Body of");
        assert_eq!(c.tag.as_deref(), Some("Deterrence fails"));
        assert_eq!(c.undertags, vec!["Under"]);
        assert_eq!(c.cites, vec!["Smith 24"]);
        assert_eq!(c.paragraphs, vec!["Body of the card says things."]);
        // A selection under a heading with no card above has no card context.
        let c = build_context(&d, Pos::new(0, 0), Pos::new(0, 3)).unwrap();
        assert!(c.tag.is_none() && c.cites.is_empty());
        assert!(build_context(&d, Pos::new(4, 2), Pos::new(4, 2)).is_none());
    }

    #[test]
    fn prompts_and_mentions() {
        let d = card();
        let c = build_context(&d, Pos::new(4, 0), Pos::new(4, 7)).unwrap();
        let p = format_prompt(" why? ", &c);
        assert!(p.starts_with("Question: why?\n\nSelected text:\n\"\"\"\nBody of\n\"\"\""));
        assert!(p.contains("Tag: Deterrence fails") && p.contains("Cite: Smith 24"));
        let turns = vec![Turn { ai: false, text: "why".into() }, Turn { ai: true, text: "because".into() }, Turn { ai: false, text: "and?".into() }];
        let m = thread_messages(&turns, &c);
        assert_eq!(m.len(), 3);
        let txt = |m: &Message| m.content.iter().filter_map(|b| if let Block::Text(t) = b { Some(t.clone()) } else { None }).collect::<String>();
        assert!(txt(&m[0]).contains("Source paragraph(s):") && !m[0].assistant);
        assert!(m[1].assistant && txt(&m[2]) == "and?");
        assert!(has_ai_mention("hey @AI what is this") && has_ai_mention("@ai") && has_ai_mention("(@Ai)"));
        assert!(!has_ai_mention("mail@aim.com") && !has_ai_mention("@AIs") && !has_ai_mention("x@AI"));
    }

    #[test]
    fn flashcard_replies_parse_through_prose_and_fences() {
        let ok = parse_flashcard_reply("```json\n{\"type\":\"qa\",\"front\":\" Why? \",\"back\":\"Because\"}\n```").unwrap();
        assert_eq!((ok.cloze, ok.front.as_str(), ok.back.as_str()), (false, "Why?", "Because"));
        assert!(parse_flashcard_reply("{\"type\":\"cloze\",\"front\":\"A {{b}} c\",\"back\":\"\"}").unwrap().cloze);
        assert!(parse_flashcard_reply("{\"type\":\"qa\",\"front\":\"Q\",\"back\":\"\"}").is_none());
        assert!(parse_flashcard_reply("no json").is_none());
        let c = ExplainContext { selection: "sel".into(), tag: Some("T".into()), ..Default::default() };
        let p = format_flashcard_prompt(&c, &[Turn { ai: false, text: "how?".into() }, Turn { ai: true, text: "so".into() }]);
        assert!(p.contains("- how?") && p.contains("background only") && p.ends_with("Return JSON only."));
    }
}
