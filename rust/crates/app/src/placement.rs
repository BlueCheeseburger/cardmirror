//! Window placement: Move / Snap Window and Arrange Windows, the pure part
//! (`apps/desktop/src/window-placement.ts`, `arrange-windows.ts`,
//! `src/editor/window-placement-commands.ts`). Rectangles are in the work
//! area's own coordinates; `windows.rs` applies them to the OS windows.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    LeftHalf,
    RightHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    LeftThird,
    MiddleThird,
    RightThird,
    LeftTwoThirds,
    RightTwoThirds,
    TopLeftSixth,
    TopMiddleSixth,
    TopRightSixth,
    BottomLeftSixth,
    BottomMiddleSixth,
    BottomRightSixth,
}

/// Every placement, in the desktop's order (matching tries them in it).
pub const PLACEMENTS: [Placement; 17] = [
    Placement::LeftHalf,
    Placement::RightHalf,
    Placement::TopLeft,
    Placement::TopRight,
    Placement::BottomLeft,
    Placement::BottomRight,
    Placement::LeftThird,
    Placement::MiddleThird,
    Placement::RightThird,
    Placement::LeftTwoThirds,
    Placement::RightTwoThirds,
    Placement::TopLeftSixth,
    Placement::TopMiddleSixth,
    Placement::TopRightSixth,
    Placement::BottomLeftSixth,
    Placement::BottomMiddleSixth,
    Placement::BottomRightSixth,
];

impl Placement {
    /// The cells it covers on a 6 x 2 grid: (col0, col1, row0, row1).
    fn cells(self) -> (u8, u8, u8, u8) {
        use Placement::*;
        match self {
            LeftHalf => (0, 3, 0, 2),
            RightHalf => (3, 6, 0, 2),
            TopLeft => (0, 3, 0, 1),
            TopRight => (3, 6, 0, 1),
            BottomLeft => (0, 3, 1, 2),
            BottomRight => (3, 6, 1, 2),
            LeftThird => (0, 2, 0, 2),
            MiddleThird => (2, 4, 0, 2),
            RightThird => (4, 6, 0, 2),
            LeftTwoThirds => (0, 4, 0, 2),
            RightTwoThirds => (2, 6, 0, 2),
            TopLeftSixth => (0, 2, 0, 1),
            TopMiddleSixth => (2, 4, 0, 1),
            TopRightSixth => (4, 6, 0, 1),
            BottomLeftSixth => (0, 2, 1, 2),
            BottomMiddleSixth => (2, 4, 1, 2),
            BottomRightSixth => (4, 6, 1, 2),
        }
    }
}

/// The rectangle of `p` in `area` (the grid lines are rounded, so neighbours
/// meet exactly).
pub fn placement_rect(area: Rect, p: Placement) -> Rect {
    let (c0, c1, r0, r1) = p.cells();
    let col = |i: u8| area.x + (area.w * i as f32 / 6.0).round();
    let row = |j: u8| area.y + (area.h * j as f32 / 2.0).round();
    Rect::new(col(c0), row(r0), col(c1) - col(c0), row(r1) - row(r0))
}

pub const MATCH_TOLERANCE_PX: f32 = 8.0;

pub fn rects_match(a: Rect, b: Rect, tol: f32) -> bool {
    (a.x - b.x).abs() <= tol && (a.y - b.y).abs() <= tol && (a.w - b.w).abs() <= tol && (a.h - b.h).abs() <= tol
}

/// Which placement `bounds` already is, within the tolerance.
pub fn match_placement(bounds: Rect, area: Rect, tol: f32) -> Option<Placement> {
    PLACEMENTS.into_iter().find(|p| rects_match(bounds, placement_rect(area, *p), tol))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Where a window sits, for Move Window (`MoveState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveState {
    Free,
    Maximized,
    LeftHalf,
    RightHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Maximized wins; halves and corners are their own states; thirds, two
/// thirds and sixths count as free (they are Snap-only).
pub fn move_state_for(p: Option<Placement>, maximized: bool) -> MoveState {
    if maximized {
        return MoveState::Maximized;
    }
    match p {
        Some(Placement::LeftHalf) => MoveState::LeftHalf,
        Some(Placement::RightHalf) => MoveState::RightHalf,
        Some(Placement::TopLeft) => MoveState::TopLeft,
        Some(Placement::TopRight) => MoveState::TopRight,
        Some(Placement::BottomLeft) => MoveState::BottomLeft,
        Some(Placement::BottomRight) => MoveState::BottomRight,
        _ => MoveState::Free,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Place(Placement),
    Maximize,
    Restore,
    Minimize,
}

/// The Win+Arrow-style table (`MOVE_TABLE`): what Move Window does from a
/// state; `None` is the designed no-op.
pub fn next_move(state: MoveState, dir: Dir) -> Option<Outcome> {
    use Dir::*;
    use MoveState as S;
    use Outcome::*;
    use Placement as P;
    match (state, dir) {
        (S::Free, Left) => Some(Place(P::LeftHalf)),
        (S::Free, Right) => Some(Place(P::RightHalf)),
        (S::Free, Up) => Some(Maximize),
        (S::Free, Down) => Some(Minimize),
        (S::Maximized, Left) => Some(Place(P::LeftHalf)),
        (S::Maximized, Right) => Some(Place(P::RightHalf)),
        (S::Maximized, Up) => None,
        (S::Maximized, Down) => Some(Restore),
        (S::LeftHalf, Left) => None,
        (S::LeftHalf, Right) => Some(Restore),
        (S::LeftHalf, Up) => Some(Place(P::TopLeft)),
        (S::LeftHalf, Down) => Some(Place(P::BottomLeft)),
        (S::RightHalf, Left) => Some(Restore),
        (S::RightHalf, Right) => None,
        (S::RightHalf, Up) => Some(Place(P::TopRight)),
        (S::RightHalf, Down) => Some(Place(P::BottomRight)),
        (S::TopLeft, Left) => None,
        (S::TopLeft, Right) => Some(Place(P::TopRight)),
        (S::TopLeft, Up) => Some(Maximize),
        (S::TopLeft, Down) => Some(Place(P::LeftHalf)),
        (S::BottomLeft, Left) => None,
        (S::BottomLeft, Right) => Some(Place(P::BottomRight)),
        (S::BottomLeft, Up) => Some(Place(P::LeftHalf)),
        (S::BottomLeft, Down) => Some(Minimize),
        (S::TopRight, Left) => Some(Place(P::TopLeft)),
        (S::TopRight, Right) => None,
        (S::TopRight, Up) => Some(Maximize),
        (S::TopRight, Down) => Some(Place(P::RightHalf)),
        (S::BottomRight, Left) => Some(Place(P::BottomLeft)),
        (S::BottomRight, Right) => None,
        (S::BottomRight, Up) => Some(Place(P::RightHalf)),
        (S::BottomRight, Down) => Some(Minimize),
    }
}

/// Restore with nothing remembered: 60% x 80%, centred in the work area.
pub fn fallback_restore_rect(area: Rect) -> Rect {
    let w = (area.w * 0.6).round();
    let h = (area.h * 0.8).round();
    Rect::new(area.x + ((area.w - w) / 2.0).round(), area.y + ((area.h - h) / 2.0).round(), w, h)
}

/// Whether at least `min_px` of `rect` (both ways) lies inside `area`.
pub fn rect_visible_in(rect: Rect, area: Rect, min_px: f32) -> bool {
    let left = rect.x.max(area.x);
    let top = rect.y.max(area.y);
    let right = rect.right().min(area.right());
    let bottom = rect.bottom().min(area.bottom());
    right - left >= min_px && bottom - top >= min_px
}

/// What a Move / Snap command asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Place(Placement),
    Maximize,
    Restore,
    Move(Dir),
}

/// Arrange Windows: the side the speech doc takes and its share of the width.
pub const MIN_SPEECH_PCT: u32 = 10;
pub const MAX_SPEECH_PCT: u32 = 90;
pub const DEFAULT_SPEECH_PCT: u32 = 50;

pub fn clamp_speech_pct(n: u32) -> u32 {
    n.clamp(MIN_SPEECH_PCT, MAX_SPEECH_PCT)
}

/// The saved share, or the default when it was never set (0).
pub fn speech_pct_or_default(saved: u32) -> u32 {
    if saved == 0 { DEFAULT_SPEECH_PCT } else { clamp_speech_pct(saved) }
}

/// `arrangementRects`: (speech doc's window, every other window); all of the
/// latter share one rectangle, stacked, full height.
pub fn arrangement_rects(area: Rect, speech_on_right: bool, speech_pct: u32) -> (Rect, Rect) {
    let speech_w = (area.w * clamp_speech_pct(speech_pct) as f32 / 100.0).round();
    let docs_w = area.w - speech_w;
    let (speech_x, docs_x) = if speech_on_right { (area.x + docs_w, area.x) } else { (area.x, area.x + speech_w) };
    (Rect::new(speech_x, area.y, speech_w, area.h), Rect::new(docs_x, area.y, docs_w, area.h))
}

/// The Move / Snap commands: (id, label, search words, request), in the
/// desktop's order. Generated from `window-placement-commands.ts`.
pub const COMMANDS: &[(&str, &str, &str, Request)] = &[
    ("moveWindowLeft", "Move Window Left", "snap left window left win left tile left move left", Request::Move(Dir::Left)),
    ("moveWindowRight", "Move Window Right", "snap right window right win right tile right move right", Request::Move(Dir::Right)),
    ("moveWindowUp", "Move Window Up", "snap up window up win up tile up move up", Request::Move(Dir::Up)),
    ("moveWindowDown", "Move Window Down", "snap down window down win down tile down move down", Request::Move(Dir::Down)),
    ("windowLeftHalf", "Window: Left Half", "snap window left half half left tile window", Request::Place(Placement::LeftHalf)),
    ("windowRightHalf", "Window: Right Half", "snap window right half half right tile window", Request::Place(Placement::RightHalf)),
    ("windowTopLeft", "Window: Top Left Corner", "snap window top left corner quarter upper left", Request::Place(Placement::TopLeft)),
    ("windowTopRight", "Window: Top Right Corner", "snap window top right corner quarter upper right", Request::Place(Placement::TopRight)),
    ("windowBottomLeft", "Window: Bottom Left Corner", "snap window bottom left corner quarter lower left", Request::Place(Placement::BottomLeft)),
    ("windowBottomRight", "Window: Bottom Right Corner", "snap window bottom right corner quarter lower right", Request::Place(Placement::BottomRight)),
    ("windowLeftThird", "Window: Left Third", "snap window left third third thirds", Request::Place(Placement::LeftThird)),
    ("windowMiddleThird", "Window: Middle Third", "snap window middle third center third centre third third thirds", Request::Place(Placement::MiddleThird)),
    ("windowRightThird", "Window: Right Third", "snap window right third third thirds", Request::Place(Placement::RightThird)),
    ("windowLeftTwoThirds", "Window: Left Two Thirds", "snap window left two thirds two thirds thirds", Request::Place(Placement::LeftTwoThirds)),
    ("windowRightTwoThirds", "Window: Right Two Thirds", "snap window right two thirds two thirds thirds", Request::Place(Placement::RightTwoThirds)),
    ("windowTopLeftSixth", "Window: Top Left Sixth", "snap window top left sixth sixth sixths", Request::Place(Placement::TopLeftSixth)),
    ("windowTopMiddleSixth", "Window: Top Middle Sixth", "snap window top middle sixth top center sixth sixth sixths", Request::Place(Placement::TopMiddleSixth)),
    ("windowTopRightSixth", "Window: Top Right Sixth", "snap window top right sixth sixth sixths", Request::Place(Placement::TopRightSixth)),
    ("windowBottomLeftSixth", "Window: Bottom Left Sixth", "snap window bottom left sixth sixth sixths", Request::Place(Placement::BottomLeftSixth)),
    ("windowBottomMiddleSixth", "Window: Bottom Middle Sixth", "snap window bottom middle sixth bottom center sixth sixth sixths", Request::Place(Placement::BottomMiddleSixth)),
    ("windowBottomRightSixth", "Window: Bottom Right Sixth", "snap window bottom right sixth sixth sixths", Request::Place(Placement::BottomRightSixth)),
    ("maximizeWindow", "Maximize Window", "maximize maximise full size zoom window fill screen", Request::Maximize),
    ("restoreWindow", "Restore Window Size", "restore unmaximize unsnap un-snap previous size free window", Request::Restore),
];

/// The request a Move / Snap command id stands for.
pub fn request_for(id: &str) -> Option<Request> {
    COMMANDS.iter().find(|c| c.0 == id).map(|c| c.3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dir::*;

    // The desktop test's second-monitor work area (a menu bar shrinks it).
    const AREA: Rect = Rect { x: 1920.0, y: 25.0, w: 1601.0, h: 955.0 };

    #[test]
    fn halves_split_the_width_and_run_full_height() {
        let l = placement_rect(AREA, Placement::LeftHalf);
        let r = placement_rect(AREA, Placement::RightHalf);
        assert_eq!(l.x, AREA.x);
        assert_eq!(l.h, AREA.h);
        assert_eq!(l.right(), r.x);
        assert_eq!(r.right(), AREA.right());
        assert!((l.w - r.w).abs() <= 1.0);
    }

    #[test]
    fn corners_quarter_the_area_and_meet_at_the_centre_lines() {
        let tl = placement_rect(AREA, Placement::TopLeft);
        let br = placement_rect(AREA, Placement::BottomRight);
        assert_eq!((tl.x, tl.y), (AREA.x, AREA.y));
        assert_eq!((tl.right(), tl.bottom()), (br.x, br.y));
        assert_eq!((br.right(), br.bottom()), (AREA.right(), AREA.bottom()));
    }

    #[test]
    fn thirds_tile_the_width_and_two_thirds_share_their_grid_lines() {
        let [a, b, c] = [Placement::LeftThird, Placement::MiddleThird, Placement::RightThird].map(|p| placement_rect(AREA, p));
        assert_eq!(a.x, AREA.x);
        assert_eq!((a.right(), b.right(), c.right()), (b.x, c.x, AREA.right()));
        assert_eq!(a.w + b.w + c.w, AREA.w);
        let lt = placement_rect(AREA, Placement::LeftTwoThirds);
        let rt = placement_rect(AREA, Placement::RightTwoThirds);
        assert_eq!((lt.right(), rt.x), (c.x, b.x));
        assert_eq!((lt.w + c.w, a.w + rt.w), (AREA.w, AREA.w));
    }

    #[test]
    fn sixths_tile_the_area_in_a_3_by_2_grid() {
        let top = [Placement::TopLeftSixth, Placement::TopMiddleSixth, Placement::TopRightSixth].map(|p| placement_rect(AREA, p));
        let bot = [Placement::BottomLeftSixth, Placement::BottomMiddleSixth, Placement::BottomRightSixth].map(|p| placement_rect(AREA, p));
        assert_eq!(top.iter().map(|r| r.w).sum::<f32>(), AREA.w);
        for i in 0..3 {
            assert_eq!((top[i].x, top[i].w), (bot[i].x, bot[i].w));
            assert_eq!(top[i].bottom(), bot[i].y);
            assert_eq!(top[i].h + bot[i].h, AREA.h);
        }
        assert_eq!(top[0].x, placement_rect(AREA, Placement::LeftThird).x);
        assert_eq!((top[2].right(), bot[0].bottom()), (AREA.right(), AREA.bottom()));
    }

    #[test]
    fn every_placement_stays_inside_the_work_area() {
        for p in PLACEMENTS {
            let r = placement_rect(AREA, p);
            assert!(r.x >= AREA.x && r.y >= AREA.y && r.right() <= AREA.right() && r.bottom() <= AREA.bottom() && r.w > 0.0 && r.h > 0.0, "{p:?}");
        }
    }

    #[test]
    fn matching_recognizes_each_placement_and_nothing_else() {
        for p in PLACEMENTS {
            let r = placement_rect(AREA, p);
            assert_eq!(match_placement(r, AREA, MATCH_TOLERANCE_PX), Some(p));
            // A few pixels off still matches.
            assert_eq!(match_placement(Rect { x: r.x + 5.0, w: r.w - 7.0, ..r }, AREA, MATCH_TOLERANCE_PX), Some(p));
        }
        assert_eq!(match_placement(Rect::new(AREA.x + 300.0, AREA.y + 120.0, 900.0, 700.0), AREA, MATCH_TOLERANCE_PX), None);
        let l = placement_rect(AREA, Placement::LeftHalf);
        assert_eq!(match_placement(Rect { w: l.w - 40.0, ..l }, AREA, MATCH_TOLERANCE_PX), None);
    }

    #[test]
    fn move_states() {
        assert_eq!(move_state_for(Some(Placement::LeftHalf), true), MoveState::Maximized);
        assert_eq!(move_state_for(None, true), MoveState::Maximized);
        assert_eq!(move_state_for(Some(Placement::TopRight), false), MoveState::TopRight);
        for p in PLACEMENTS {
            let third_or_sixth = !matches!(p, Placement::LeftHalf | Placement::RightHalf | Placement::TopLeft | Placement::TopRight | Placement::BottomLeft | Placement::BottomRight);
            assert_eq!(move_state_for(Some(p), false) == MoveState::Free, third_or_sixth, "{p:?}");
        }
        assert_eq!(move_state_for(None, false), MoveState::Free);
    }

    #[test]
    fn the_move_table_matches_the_desktop_cell_for_cell() {
        use MoveState as S;
        use Outcome::*;
        use Placement as P;
        let t = |s, d| next_move(s, d);
        // free
        assert_eq!([t(S::Free, Left), t(S::Free, Right), t(S::Free, Up), t(S::Free, Down)], [Some(Place(P::LeftHalf)), Some(Place(P::RightHalf)), Some(Maximize), Some(Minimize)]);
        assert_eq!([t(S::Maximized, Left), t(S::Maximized, Right), t(S::Maximized, Up), t(S::Maximized, Down)], [Some(Place(P::LeftHalf)), Some(Place(P::RightHalf)), None, Some(Restore)]);
        assert_eq!([t(S::LeftHalf, Left), t(S::LeftHalf, Right), t(S::LeftHalf, Up), t(S::LeftHalf, Down)], [None, Some(Restore), Some(Place(P::TopLeft)), Some(Place(P::BottomLeft))]);
        assert_eq!([t(S::RightHalf, Left), t(S::RightHalf, Right), t(S::RightHalf, Up), t(S::RightHalf, Down)], [Some(Restore), None, Some(Place(P::TopRight)), Some(Place(P::BottomRight))]);
        assert_eq!([t(S::TopLeft, Left), t(S::TopLeft, Right), t(S::TopLeft, Up), t(S::TopLeft, Down)], [None, Some(Place(P::TopRight)), Some(Maximize), Some(Place(P::LeftHalf))]);
        assert_eq!([t(S::BottomLeft, Left), t(S::BottomLeft, Right), t(S::BottomLeft, Up), t(S::BottomLeft, Down)], [None, Some(Place(P::BottomRight)), Some(Place(P::LeftHalf)), Some(Minimize)]);
        assert_eq!([t(S::TopRight, Left), t(S::TopRight, Right), t(S::TopRight, Up), t(S::TopRight, Down)], [Some(Place(P::TopLeft)), None, Some(Maximize), Some(Place(P::RightHalf))]);
        assert_eq!([t(S::BottomRight, Left), t(S::BottomRight, Right), t(S::BottomRight, Up), t(S::BottomRight, Down)], [Some(Place(P::BottomLeft)), None, Some(Place(P::RightHalf)), Some(Minimize)]);
    }

    #[test]
    fn moving_never_yields_a_third_or_a_sixth() {
        use MoveState::*;
        for s in [Free, Maximized, LeftHalf, RightHalf, TopLeft, TopRight, BottomLeft, BottomRight] {
            for d in [Left, Right, Up, Down] {
                if let Some(Outcome::Place(p)) = next_move(s, d) {
                    assert!(matches!(p, Placement::LeftHalf | Placement::RightHalf | Placement::TopLeft | Placement::TopRight | Placement::BottomLeft | Placement::BottomRight), "{s:?} {d:?} -> {p:?}");
                }
            }
        }
    }

    #[test]
    fn restore_helpers() {
        let r = fallback_restore_rect(AREA);
        assert_eq!((r.w, r.h), ((AREA.w * 0.6).round(), (AREA.h * 0.8).round()));
        assert!(((r.x - AREA.x) - (AREA.right() - r.right())).abs() <= 1.0);
        assert!(((r.y - AREA.y) - (AREA.bottom() - r.bottom())).abs() <= 1.0);
        let saved = Rect::new(AREA.x + 100.0, AREA.y + 100.0, 800.0, 600.0);
        assert!(rect_visible_in(saved, AREA, 100.0));
        assert!(!rect_visible_in(Rect { x: AREA.right() - 20.0, ..saved }, AREA, 100.0));
        assert!(!rect_visible_in(Rect { x: AREA.x - 5000.0, ..saved }, AREA, 100.0));
    }

    #[test]
    fn arrange_gives_the_speech_doc_its_share_and_the_rest_to_the_other_side() {
        let a = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let (speech, docs) = arrangement_rects(a, false, 60);
        assert_eq!((speech, docs), (Rect::new(0.0, 0.0, 600.0, 800.0), Rect::new(600.0, 0.0, 400.0, 800.0)));
        let (speech, docs) = arrangement_rects(a, true, 60);
        assert_eq!((speech, docs), (Rect::new(400.0, 0.0, 600.0, 800.0), Rect::new(0.0, 0.0, 400.0, 800.0)));
        // The share is clamped to 10-90 and the two sides always tile the width.
        let (s, d) = arrangement_rects(Rect::new(1920.0, 25.0, 1601.0, 955.0), false, 5);
        assert_eq!(s.w, (1601.0f32 * 0.10).round());
        assert_eq!(s.w + d.w, 1601.0);
        assert_eq!(d.x, s.right());
        assert_eq!(arrangement_rects(a, false, 200).0.w, 900.0);
    }

    #[test]
    fn the_command_table_has_all_23_with_unique_ids() {
        assert_eq!(COMMANDS.len(), 23);
        let mut ids: Vec<&str> = COMMANDS.iter().map(|c| c.0).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 23);
        assert_eq!(request_for("moveWindowDown"), Some(Request::Move(Down)));
        assert_eq!(request_for("windowBottomMiddleSixth"), Some(Request::Place(Placement::BottomMiddleSixth)));
        assert_eq!(request_for("maximizeWindow"), Some(Request::Maximize));
        assert_eq!(request_for("restoreWindow"), Some(Request::Restore));
        assert_eq!(request_for("nope"), None);
        // Four moves first, then the placements, then the two window-state verbs.
        assert!(matches!(COMMANDS[0].3, Request::Move(Left)) && matches!(COMMANDS[22].3, Request::Restore));
    }
}
