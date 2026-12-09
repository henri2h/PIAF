use std::time::Duration;

use freya::animation::*;
use freya::prelude::*;

use crate::utils::haptics::{self, Haptic};

/// Travel before a touch picks its direction. The scroll view decides with
/// the same rule (`claim_drag`: 8px, the list's unless `|dx| > 2|dy|`), so a
/// drag is always either the list's or the row's, never neither.
const SWIPE_SLOP: f64 = 8.0;
/// A swipe leans this many times more sideways than along the list (within
/// ~27° of horizontal): a thumb scrolling at an angle must not swipe a row.
const SWIPE_RATIO: f64 = 2.0;
const SNAP_BACK_MS: u64 = 420;
/// Past a side's furthest travel the row keeps following the finger, this
/// much slower (a rubber band), instead of stopping dead under it.
const OVERDRAG: f64 = 0.25;

/// The row's offset for a finger `dx` from where the swipe started.
fn follow(dx: f64, bounds: SwipeBounds) -> f32 {
    let max = if dx >= 0. {
        bounds.max_right
    } else {
        bounds.max_left
    };
    if max <= 0. {
        return 0.;
    }
    let travel = dx.abs();
    let eased = if travel <= max {
        travel
    } else {
        max + (travel - max) * OVERDRAG
    };
    (eased * dx.signum()) as f32
}

/// Underdamped spring from 0 to 1: a slight overshoot past rest, then settles.
fn spring(t: f32, _: Ease) -> f32 {
    1. - (-7. * t).exp() * (9. * t).cos()
}

/// Limits of a swipe: how far each side can go and where it commits.
#[derive(Clone, Copy)]
pub struct SwipeBounds {
    /// Furthest leftwards travel (0 disables that side).
    pub max_left: f64,
    /// Furthest rightwards travel (0 disables that side).
    pub max_right: f64,
    /// Travel past which releasing triggers the action.
    pub commit: f32,
}

/// Horizontal swipe on a touch row: follows the finger, ticks when it passes
/// the commit point, and springs back on release. Wire `start` / `end` /
/// `cancel` to the row's touch events, `moved` to its global pointer moves
/// (touch moves stop once the finger drifts off the row), and draw it at
/// `offset()`.
#[derive(Clone, Copy, PartialEq)]
pub struct Swipe {
    start: State<Option<(f64, f64)>>,
    /// The scroll view's `touch_generation` at `start`. Once it changes the
    /// list owns the touch and its release never reaches the row: `start` is
    /// stale, and moves of a later touch must not swipe this row.
    generation: State<Option<u64>>,
    swiping: State<bool>,
    /// Finger offset while swiping.
    offset: State<f32>,
    /// `(release count, offset at release)`: each release springs from there to 0.
    release: State<(u64, f32)>,
    /// Whether the finger is past the commit point (for the haptic tick).
    armed: State<bool>,
    snap_offset: f32,
}

pub fn use_swipe() -> Swipe {
    let release = use_state(|| (0u64, 0.0f32));
    let released = *release.read();
    let snap = use_animation_with_dependencies(&released, |conf, &(_, from)| {
        conf.on_creation(OnCreation::Finish);
        conf.on_change(OnChange::Rerun);
        AnimNum::new(from, 0.)
            .time(SNAP_BACK_MS)
            .function(Function::Fn(spring))
    });
    let snap_offset = snap.get().value();
    Swipe {
        start: use_state(|| None),
        generation: use_state(|| None),
        swiping: use_state(|| false),
        offset: use_state(|| 0.),
        release,
        armed: use_state(|| false),
        snap_offset,
    }
}

impl Swipe {
    /// Offset to draw the row at.
    pub fn offset(&self) -> f32 {
        if *self.swiping.read() {
            *self.offset.read()
        } else {
            self.snap_offset
        }
    }

    pub fn is_swiping(&self) -> bool {
        *self.swiping.peek()
    }

    /// Whether a touch on this row is in progress.
    pub fn is_touching(&self) -> bool {
        self.start.peek().is_some()
    }

    /// `generation`: the scroll view's `touch_generation`, if in one.
    pub fn start(&self, location: CursorPoint, generation: Option<u64>) {
        let (mut start, mut touch) = (self.start, self.generation);
        start.set(Some((location.x, location.y)));
        touch.set(generation);
    }

    /// Feeds a pointer move. Returns whether the touch moved at all, so callers
    /// can cancel a pending long press.
    pub fn moved(
        &self,
        location: CursorPoint,
        bounds: SwipeBounds,
        generation: Option<u64>,
    ) -> bool {
        let Some((sx, sy)) = *self.start.peek() else {
            return false;
        };
        // The list never claims a touch already swiping, so this is a stale one.
        if !*self.swiping.peek() && *self.generation.peek() != generation {
            self.reset();
            return false;
        }
        let (dx, dy) = (location.x - sx, location.y - sy);
        let (mut swiping, mut offset, mut armed) = (self.swiping, self.offset, self.armed);

        if !*swiping.peek() {
            let allowed = (dx > 0. && bounds.max_right > 0.) || (dx < 0. && bounds.max_left > 0.);
            if allowed && dx.abs().max(dy.abs()) > SWIPE_SLOP && dx.abs() > dy.abs() * SWIPE_RATIO {
                swiping.set(true);
                // Follows the finger from here, without jumping by the slop.
                let mut start = self.start;
                start.set(Some((location.x, sy)));
            } else {
                return dx != 0. || dy != 0.;
            }
        }

        let dx = location.x - self.start.peek().map_or(location.x, |(x, _)| x);
        let value = follow(dx, bounds);
        offset.set(value);
        let past = value.abs() > bounds.commit;
        if past != *armed.peek() {
            armed.set(past);
            if past {
                haptics::play(Haptic::Tick);
            }
        }
        true
    }

    /// Ends the touch. Returns the released offset when it was a swipe past
    /// the commit point.
    pub fn end(&self, bounds: SwipeBounds) -> Option<f32> {
        let was_swiping = self.is_swiping();
        let released = *self.offset.peek();
        self.reset();
        (was_swiping && released.abs() > bounds.commit).then_some(released)
    }

    /// Call when [`Self::moved`] starts a swipe. A touch that landed while
    /// the scroll view was flinging has its lift swallowed (no `touchend` nor
    /// global pointer up reach the row), but the lift still changes the
    /// scroll's `touch_generation`: `finish` then ends the swipe.
    pub fn watch_lost_lift(&self, scroll: ScrollController, finish: impl FnOnce() + 'static) {
        let this = *self;
        let generation = scroll.touch_generation();
        // Bumped by every swipe's end: a later swipe isn't this one's.
        let swipe_count = self.release.peek().0;
        spawn(async move {
            loop {
                timer(Duration::from_millis(32)).await;
                if !this.is_swiping() || this.release.peek().0 != swipe_count {
                    return;
                }
                if scroll.touch_generation() != generation {
                    finish();
                    return;
                }
            }
        });
    }

    pub fn cancel(&self) {
        self.reset();
    }

    /// Springs back from wherever the row is.
    fn reset(&self) {
        let (mut start, mut generation, mut swiping, mut offset, mut release, mut armed) = (
            self.start,
            self.generation,
            self.swiping,
            self.offset,
            self.release,
            self.armed,
        );
        if *swiping.peek() {
            let count = release.peek().0 + 1;
            release.set((count, *offset.peek()));
        }
        swiping.set(false);
        offset.set(0.);
        armed.set(false);
        start.set(None);
        generation.set(None);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use freya::prelude::*;
    use freya_testing::prelude::{TestingRunner, launch_test};

    use super::{SwipeBounds, use_swipe};

    const BOUNDS: SwipeBounds = SwipeBounds {
        max_left: 120.,
        max_right: 120.,
        commit: 88.,
    };

    thread_local! {
        static OFFSET: Cell<f32> = const { Cell::new(0.) };
        static COMMITTED: Cell<Option<f32>> = const { Cell::new(None) };
    }

    fn app() -> impl IntoElement {
        let swipe = use_swipe();
        OFFSET.with(|o| o.set(swipe.offset()));
        rect()
            .width(Size::px(300.))
            .height(Size::px(60.))
            .on_touch_start(move |e: Event<TouchEventData>| swipe.start(e.global_location, None))
            .on_global_pointer_move(move |e: Event<PointerEventData>| {
                swipe.moved(e.global_location(), BOUNDS, None);
            })
            .on_touch_end(move |_: Event<TouchEventData>| {
                COMMITTED.with(|c| c.set(swipe.end(BOUNDS)))
            })
    }

    /// A drag leaning clearly horizontal past the scroll view's slop is the
    /// row's, and the row starts from where it was.
    #[test]
    fn diagonal_drag_swipes_without_jumping() {
        let mut test = launch_test(app);
        test.sync_and_update();
        test.press_touch((100., 30.));
        // Past the slop, but at 35°: a thumb starting a scroll.
        test.move_touch((110., 37.));
        test.sync_and_update();
        assert_eq!(OFFSET.with(Cell::get), 0.);
        test.move_touch((140., 45.));
        test.sync_and_update();
        assert_eq!(OFFSET.with(Cell::get), 0.);
        test.move_touch((170., 48.));
        test.sync_and_update();
        assert_eq!(OFFSET.with(Cell::get), 30.);
        test.move_touch((230., 50.));
        test.release_touch((230., 50.));
        test.sync_and_update();
        assert_eq!(COMMITTED.with(Cell::get), Some(90.));
    }

    /// A swipe drifting off the row keeps following the finger, both ways.
    #[test]
    fn swipe_follows_the_finger_off_the_row() {
        let mut test = launch_test(app);
        test.sync_and_update();
        test.press_touch((100., 30.));
        test.move_touch((140., 35.));
        test.move_touch((180., 120.));
        test.sync_and_update();
        assert_eq!(OFFSET.with(Cell::get), 40.);
        test.move_touch((60., 150.));
        test.sync_and_update();
        assert_eq!(OFFSET.with(Cell::get), -80.);
        test.release_touch((60., 150.));
        test.sync_and_update();
        assert_eq!(COMMITTED.with(Cell::get), None);
    }

    /// A row in a scroll view, finishing its swipe like the message rows.
    fn scrolled_app() -> impl IntoElement {
        let swipe = use_swipe();
        let scroll = use_scroll_controller(ScrollConfig::default);
        OFFSET.with(|o| o.set(swipe.offset()));
        let finish = move || COMMITTED.with(|c| c.set(swipe.end(BOUNDS)));
        // Tall, so the touch lands on it wherever the fling left the list.
        let row = rect()
            .width(Size::px(300.))
            .height(Size::px(4000.))
            .offset_x(swipe.offset())
            .on_touch_start(move |e: Event<TouchEventData>| {
                swipe.start(e.global_location, Some(scroll.touch_generation()))
            })
            .on_global_pointer_move(move |e: Event<PointerEventData>| {
                let was_swiping = swipe.is_swiping();
                swipe.moved(e.global_location(), BOUNDS, Some(scroll.touch_generation()));
                if !was_swiping && swipe.is_swiping() {
                    swipe.watch_lost_lift(scroll, finish);
                }
            })
            .on_touch_end(move |_: Event<TouchEventData>| finish())
            .on_global_pointer_up(move |_: Event<PointerEventData>| {
                if swipe.is_touching() {
                    finish();
                }
            });
        ScrollView::new_controlled(scroll)
            .width(Size::px(300.))
            .height(Size::px(400.))
            .child(row)
    }

    /// A swipe started while the list still flings: the list swallows its
    /// lift, and the row must not stay half swiped.
    #[test]
    fn swipe_during_a_fling_springs_back() {
        // Touch drags fling on Android only.
        let (mut test, _) = TestingRunner::new(
            scrolled_app,
            Size2D::new(500., 500.),
            |runner| runner.provide_root_context(|| TargetPlatform::Android),
            1.0,
        );
        test.sync_and_update();
        // A quick upward flick sets the list flinging.
        test.press_touch((150., 380.));
        for y in [360., 320., 260., 200.] {
            test.move_touch((150., y));
        }
        test.release_touch((150., 200.));
        test.poll_n(Duration::from_millis(16), 2);
        // Swipe the row while the list still moves.
        test.press_touch((100., 30.));
        test.move_touch((140., 32.));
        test.move_touch((170., 33.));
        test.sync_and_update();
        assert!(OFFSET.with(Cell::get) > 20., "swiping");
        COMMITTED.with(|c| c.set(Some(-1.)));
        test.release_touch((170., 33.));
        test.poll(Duration::from_millis(16), Duration::from_millis(700));
        assert_eq!(COMMITTED.with(Cell::get), None, "ended, not committed");
        assert!(OFFSET.with(Cell::get).abs() < 0.5, "back at rest");
    }

    /// A drag leaning vertical is the list's scroll, not a swipe.
    #[test]
    fn vertical_drag_is_no_swipe() {
        let mut test = launch_test(app);
        test.sync_and_update();
        test.press_touch((100., 10.));
        test.move_touch((108., 20.));
        test.move_touch((200., 30.));
        test.sync_and_update();
        assert_eq!(OFFSET.with(Cell::get), 0.);
        test.release_touch((200., 30.));
        test.sync_and_update();
        assert_eq!(COMMITTED.with(Cell::get), None);
    }
}
