//! Column count of the image grid: the user's choice (pinch, Ctrl + wheel),
//! kept for the session, clamped so cells stay readable.

use std::sync::atomic::{AtomicUsize, Ordering};

const MIN_COLS: usize = 2;
const MAX_COLS: usize = 8;
/// Narrowest cell a column count may give, in pixels.
const MIN_CELL_PX: f32 = 80.;
/// A pinch steps the columns each time the fingers' distance changes by this factor.
const PINCH_STEP: f32 = 1.3;

/// 0: no choice yet, the width decides.
static PREF: AtomicUsize = AtomicUsize::new(0);

pub(super) fn pref() -> Option<usize> {
    Some(PREF.load(Ordering::Relaxed)).filter(|&p| p > 0)
}

pub(super) fn set_pref(cols: usize) {
    PREF.store(cols, Ordering::Relaxed);
}

/// Most columns `width` allows.
pub(super) fn max_cols(width: f32) -> usize {
    ((width / MIN_CELL_PX).floor() as usize).clamp(MIN_COLS, MAX_COLS)
}

pub(super) fn clamp_cols(width: f32, cols: usize) -> usize {
    cols.clamp(MIN_COLS, max_cols(width))
}

/// One step from `cols`: zooming in makes cells bigger (fewer columns).
pub(super) fn step_cols(width: f32, cols: usize, zoom_in: bool) -> usize {
    let next = if zoom_in {
        cols.saturating_sub(1)
    } else {
        cols + 1
    };
    clamp_cols(width, next)
}

/// Two-finger pinch: reports a step each time the distance between the
/// fingers has changed by `PINCH_STEP` since the last one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Pinch {
    fingers: Vec<(u64, (f32, f32))>,
    base: Option<f32>,
}

impl Pinch {
    fn distance(&self) -> Option<f32> {
        match self.fingers.as_slice() {
            [(_, a), (_, b), ..] => Some((a.0 - b.0).hypot(a.1 - b.1).max(1.)),
            _ => None,
        }
    }

    pub fn down(&mut self, id: u64, at: (f32, f32)) {
        self.fingers.retain(|(f, _)| *f != id);
        self.fingers.push((id, at));
        self.base = self.distance();
    }

    pub fn up(&mut self, id: u64) {
        self.fingers.retain(|(f, _)| *f != id);
        self.base = self.distance();
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_pinching(&self) -> bool {
        self.fingers.len() >= 2
    }

    pub fn is_empty(&self) -> bool {
        self.fingers.is_empty()
    }

    /// `Some(zoom_in)` when the fingers moved far enough for a step.
    pub fn moved(&mut self, id: u64, at: (f32, f32)) -> Option<bool> {
        self.fingers.iter_mut().find(|(f, _)| *f == id)?.1 = at;
        let (dist, base) = (self.distance()?, self.base?);
        let ratio = dist / base;
        let zoom_in = if ratio >= PINCH_STEP {
            true
        } else if ratio <= 1. / PINCH_STEP {
            false
        } else {
            return None;
        };
        self.base = Some(dist);
        Some(zoom_in)
    }
}
