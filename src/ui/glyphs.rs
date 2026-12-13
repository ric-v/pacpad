//! The mascot's glyphs and the small animation helpers shared by every
//! screen that draws it: the chomper, ghosts, pellets, and a dot-eating
//! loader.
//!
//! Two run-wide switches live here, set once at startup the same way
//! `theme::init` sets the palette:
//! - ASCII mode swaps the Canadian Syllabics glyphs (`ᗧ ᗤ ᗣ`) for
//!   plain ASCII, for terminal fonts that render them as boxes.
//! - Reduced motion freezes every animation on its resting frame.
//!
//! Both default to off, which is what every test sees.

use std::sync::atomic::{AtomicBool, Ordering};

static ASCII: AtomicBool = AtomicBool::new(false);
static STILL: AtomicBool = AtomicBool::new(false);

/// Switches every glyph below to its ASCII stand-in for this run.
pub fn set_ascii(on: bool) {
    ASCII.store(on, Ordering::Relaxed);
}

/// Freezes animations on their resting frame for this run.
pub fn set_reduced_motion(on: bool) {
    STILL.store(on, Ordering::Relaxed);
}

pub fn ascii() -> bool {
    ASCII.load(Ordering::Relaxed)
}

pub fn motion() -> bool {
    !STILL.load(Ordering::Relaxed)
}

/// The chomper facing right, mouth open or closed. With reduced
/// motion it always shows the open mouth, so nothing on screen
/// flickers.
pub fn chomper(open: bool) -> &'static str {
    chomper_dir(true, open)
}

/// The chomper facing right (`ᗧ`) or left (`ᗤ`) when open, and a
/// solid circle (`●`) when closed so it chomps in its travel
/// direction instead of flipping left-right every tick.
pub fn chomper_dir(right: bool, open: bool) -> &'static str {
    let open = open || !motion();
    match (ascii(), right, open) {
        (false, true, true) => "ᗧ",
        (false, false, true) => "ᗤ",
        (false, _, false) => "●",
        (true, true, true) => "C",
        (true, true, false) => "c",
        (true, false, true) => ")",
        (true, false, false) => "o",
    }
}

/// A ghost: orphans, errors, and the splash's visitor.
pub fn ghost() -> &'static str {
    if ascii() {
        "&"
    } else {
        "ᗣ"
    }
}

/// A small pellet: something not yet eaten, or an unchecked box.
pub fn pellet() -> &'static str {
    if ascii() {
        "."
    } else {
        "·"
    }
}

pub fn pellet_char() -> char {
    if ascii() {
        '.'
    } else {
        '·'
    }
}

/// A power pellet: a checked box, or a package boundary on a progress row.
pub fn power_pellet() -> &'static str {
    if ascii() {
        "o"
    } else {
        "●"
    }
}

/// Whether the mouth is open at `tick` when it chomps once every
/// `every` ticks -- slow for idle markers, every tick for busy ones.
pub fn mouth_open(tick: u64, every: u64) -> bool {
    !motion() || (tick / every.max(1)).is_multiple_of(2)
}

/// A dot-eating loader `width` cells wide: the chomper walks left to
/// right eating pellets, then the row refills. Always exactly `width`
/// characters, so it never jiggles the text beside it.
pub fn loader(tick: u64, width: usize) -> String {
    let width = width.max(2);
    let pos = if motion() { (tick as usize) % width } else { 0 };
    let mut out = String::new();
    for x in 0..width {
        if x < pos {
            out.push(' ');
        } else if x == pos {
            out.push_str(chomper(mouth_open(tick, 1)));
        } else {
            out.push(pellet_char());
        }
    }
    out
}

/// A back-and-forth ("ping-pong") walk across `[0, track)`, one column
/// per tick, for indeterminate progress. Reduced motion parks it at 0.
pub fn ping_pong(tick: u64, track: u16) -> u16 {
    if track <= 1 || !motion() {
        return 0;
    }
    let span = (track - 1) as u64;
    let period = span * 2;
    let phase = tick % period;
    (if phase <= span { phase } else { period - phase }) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_is_always_exactly_its_width() {
        for t in 0..20 {
            assert_eq!(loader(t, 5).chars().count(), 5, "tick {t}");
        }
    }

    #[test]
    fn loader_eats_the_dots_behind_the_chomper() {
        let s = loader(2, 5);
        let chars: Vec<char> = s.chars().collect();
        assert_eq!(chars[0], ' ');
        assert_eq!(chars[1], ' ');
        assert!(chars[3] == '·' && chars[4] == '·', "{s}");
    }

    #[test]
    fn ping_pong_stays_on_its_track() {
        for t in 0..100 {
            assert!(ping_pong(t, 7) < 7);
        }
        assert_eq!(ping_pong(0, 7), 0);
        assert_eq!(ping_pong(6, 7), 6);
        assert_eq!(ping_pong(7, 7), 5);
    }

    #[test]
    fn slow_mouth_toggles_every_n_ticks() {
        assert!(mouth_open(0, 4));
        assert!(mouth_open(3, 4));
        assert!(!mouth_open(4, 4));
        assert!(mouth_open(8, 4));
    }

    #[test]
    fn chomper_opens_in_travel_direction_and_closes_to_circle() {
        assert_eq!(chomper(true), "ᗧ");
        assert_eq!(chomper(false), "●");
        assert_eq!(chomper_dir(true, true), "ᗧ");
        assert_eq!(chomper_dir(true, false), "●");
        assert_eq!(chomper_dir(false, true), "ᗤ");
        assert_eq!(chomper_dir(false, false), "●");
    }
}
