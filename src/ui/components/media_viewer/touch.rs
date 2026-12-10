use std::rc::Rc;
use std::time::{Duration, Instant};

use freya::prelude::*;

use super::gesture::{Gesture, Point, Release};
use super::hooks::ViewerNav;

/// The touch handler of the viewer: swipe between images, swipe down to
/// close, zoom, a tap toggles the controls.
pub(super) fn touch_handler(
    gesture: State<Gesture>,
    anim_gen: State<u64>,
    chrome: State<bool>,
    clock: Rc<Instant>,
    nav: ViewerNav,
    idx: usize,
) -> impl Fn(Event<TouchEventData>) + Clone + 'static {
    let (has_prev, has_next) = (idx > 0, idx + 1 < nav.len());
    move |e: Event<TouchEventData>| {
        let at = Point::new(e.global_location.x as f32, e.global_location.y as f32);
        let time = clock.elapsed().as_secs_f64() * 1000.;
        let mut gesture = gesture;
        match e.phase {
            TouchPhase::Started => {
                // A finger takes over from any settling animation.
                let mut anim_gen = anim_gen;
                *anim_gen.write() += 1;
                gesture.write().down(e.finger_id, at, time);
            }
            TouchPhase::Moved => {
                gesture.write().moved(e.finger_id, at, has_prev, has_next);
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let release = gesture
                    .write()
                    .up(e.finger_id, at, time, has_prev, has_next);
                if gesture.peek().is_active() {
                    return;
                }
                let width = gesture.peek().viewport.x;
                let height = gesture.peek().viewport.y;
                match release {
                    Release::Next => {
                        let nav = nav.clone();
                        settle(gesture, anim_gen, -width, 0., move || nav.next(idx));
                    }
                    Release::Prev => {
                        let nav = nav.clone();
                        settle(gesture, anim_gen, width, 0., move || nav.prev(idx));
                    }
                    Release::Close => {
                        let to = height * gesture.peek().dy.signum();
                        let nav = nav.clone();
                        settle(gesture, anim_gen, 0., to, move || nav.close());
                    }
                    Release::Tap => {
                        let tap = gesture.peek().tap_count();
                        let mut chrome = chrome;
                        spawn(async move {
                            timer(Duration::from_millis(Gesture::DOUBLE_TAP_MS as u64)).await;
                            if gesture.peek().tap_is_current(tap) {
                                chrome.toggle();
                            }
                        });
                    }
                    Release::Zoomed => {}
                    Release::None => settle(gesture, anim_gen, 0., 0., || {}),
                }
            }
        }
    }
}

/// Eases the paging / dismiss offsets to `(to_dx, to_dy)`, then runs `done`
/// (and puts the offsets back at rest). A new touch cancels it.
fn settle(
    mut gesture: State<Gesture>,
    mut anim_gen: State<u64>,
    to_dx: f32,
    to_dy: f32,
    done: impl FnOnce() + 'static,
) {
    const MS: f32 = 220.;
    let generation = *anim_gen.peek() + 1;
    anim_gen.set(generation);
    let (from_dx, from_dy) = {
        let g = gesture.peek();
        (g.dx, g.dy)
    };
    spawn(async move {
        let start = Instant::now();
        loop {
            if *anim_gen.peek() != generation {
                return;
            }
            let t = (start.elapsed().as_secs_f32() * 1000. / MS).min(1.);
            // Ease out (cubic).
            let k = 1. - (1. - t).powi(3);
            {
                let mut g = gesture.write();
                g.dx = from_dx + (to_dx - from_dx) * k;
                g.dy = from_dy + (to_dy - from_dy) * k;
            }
            if t >= 1. {
                break;
            }
            timer(Duration::from_millis(16)).await;
        }
        done();
        let mut g = gesture.write();
        g.dx = 0.;
        g.dy = 0.;
    });
}
