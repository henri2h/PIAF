//! Freya hooks and executor bridges.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use freya::prelude::*;
use futures::StreamExt;
use tokio::sync::watch;

use super::const_values::AppColors;

/// Calls `on_change` on the UI executor with each new value of a tokio watch channel.
///
/// `changed()` is awaited in a tokio task: polled from Freya's smol executor,
/// tokio's coop budget re-wakes the task on every poll and spins at 100% CPU.
/// Bound to the calling component: when it unmounts, Freya drops the UI task,
/// which drops `_stop` and ends the tokio task right away.
pub fn bridge_watch<T: Clone + Send + Sync + 'static>(
    rx: &watch::Receiver<T>,
    mut on_change: impl FnMut(T) + 'static,
) {
    let mut rx = rx.clone();
    rx.mark_unchanged();
    let (tx, mut values) = futures::channel::mpsc::unbounded::<T>();
    let (_stop, mut stopped) = futures::channel::oneshot::channel::<()>();
    tokio::task::spawn(async move {
        loop {
            tokio::select! {
                changed = rx.changed() => {
                    if changed.is_err() { break; }
                    let value = rx.borrow_and_update().clone();
                    if tx.unbounded_send(value).is_err() { break; }
                }
                _ = &mut stopped => break,
            }
        }
    });
    spawn(async move {
        let _stop = _stop;
        while let Some(value) = values.next().await {
            on_change(value);
        }
    });
}

/// Mirrors a tokio watch channel into reactive state.
pub fn use_watch<T: Clone + Send + Sync + 'static>(rx: &watch::Receiver<T>) -> State<T> {
    let mut state = use_state(|| rx.borrow().clone());
    use_hook(|| bridge_watch(rx, move |value| state.set(value)));
    state
}

/// Counts changes of a watch channel, for "something changed" signals like sync.
/// Useful as a memo key.
pub fn use_watch_tick<T: Clone + Send + Sync + 'static>(rx: &watch::Receiver<T>) -> State<u64> {
    let mut tick = use_state(|| 0u64);
    use_hook(|| bridge_watch(rx, move |_| *tick.write() += 1));
    tick
}

/// Runs `future` on tokio right away; await the result from a Freya `spawn`.
/// Bridges through a `futures` oneshot: awaiting a tokio one on Freya's smol
/// executor freezes the UI. `None` if the task panicked.
pub fn on_tokio<T, F>(future: F) -> impl std::future::Future<Output = Option<T>>
where
    T: Send + 'static,
    F: std::future::Future<Output = T> + Send + 'static,
{
    let (tx, rx) = futures::channel::oneshot::channel();
    tokio::spawn(async move {
        let _ = tx.send(future.await);
    });
    async move { rx.await.ok() }
}

/// Derives `AppColors` from the current freya theme. Use inside Component::render().
pub fn use_app_colors() -> AppColors {
    let theme = use_theme();
    AppColors::from_colors(&theme.read().colors)
}

thread_local! {
    static SCROLL_POSITIONS: std::cell::RefCell<std::collections::HashMap<String, f64>> =
        Default::default();
}

type Bounds = Option<(ScrollSize, ScrollSize)>;

/// Positions closer than this are the same (offsets are fractional).
const SAME_POSITION_PX: f64 = 0.5;

/// A scroll controller that starts where its list was last left; see
/// [`use_remembered_scroll`].
#[derive(Clone)]
pub struct RememberedScroll {
    pub scroll: ScrollController,
    /// The offset it started at.
    pub initial_y: f64,
    /// The position still to reach, while the content is too short for it.
    pending: Rc<Cell<Option<f64>>>,
    /// The layout and position after the last time it was applied.
    applied_to: Rc<Cell<Option<(Bounds, f64)>>>,
}

impl RememberedScroll {
    /// Holds the current position through the list's next layouts: call it
    /// before the list unmounts for a while (an overlay replacing it), as
    /// it comes back laid out shorter at first and would be clamped.
    pub fn keep_position(&self) {
        let (_, y): (f64, f64) = self.scroll.into();
        self.pending.set((y != 0.).then_some(y));
        self.applied_to.set(None);
    }
}

/// A scroll controller that starts where the list under `key` was last left
/// (pages remount on navigation: back from a room in narrow mode). `key` may
/// change while mounted (a filter): the position is saved under the current
/// one.
///
/// A list whose content comes back in pages (loaded as it nears its end)
/// can't reach the position at once: it is applied again as the content
/// grows, until reached or the user scrolls.
pub fn use_remembered_scroll(key: &str) -> RememberedScroll {
    let current_key = use_hook(|| Rc::new(RefCell::new(String::new())));
    if *current_key.borrow() != key {
        current_key.replace(key.to_string());
    }
    let initial_y =
        use_hook(|| SCROLL_POSITIONS.with(|p| p.borrow().get(key).copied().unwrap_or(0.)));
    let mut scroll = use_hook(|| ScrollController::new(0., initial_y));
    let pending = use_hook(|| Rc::new(Cell::new((initial_y != 0.).then_some(initial_y))));
    let applied_to: Rc<Cell<Option<(Bounds, f64)>>> = use_hook(|| Rc::new(Cell::new(None)));
    let remembered = RememberedScroll {
        scroll,
        initial_y,
        pending: pending.clone(),
        applied_to: applied_to.clone(),
    };
    use_side_effect(move || {
        // Subscribes to the position and to each layout.
        let (_, y): (f64, f64) = scroll.into();
        let bounds = *scroll.bounds.read();
        if let Some(target) = pending.get() {
            // The same layout, moved since: the user scrolled.
            let moved = bounds.is_some()
                && applied_to.get().is_some_and(|(applied, at)| {
                    applied == bounds && (at - y).abs() > SAME_POSITION_PX
                });
            // Only once the content can hold it: the position is clamped
            // after the layout that shrank it is published.
            let reached = (y - target).abs() <= SAME_POSITION_PX
                && bounds.is_some_and(|(content, viewport)| {
                    content.height - viewport.height >= target - 1.
                });
            if reached || moved || scroll.is_dragging() {
                pending.set(None);
            } else {
                if bounds.is_some() {
                    scroll.scroll_to_y(target);
                    let (_, now): (f64, f64) = scroll.into();
                    applied_to.set(Some((bounds, now)));
                }
                return;
            }
        }
        let key = current_key.borrow().clone();
        SCROLL_POSITIONS.with(|p| p.borrow_mut().insert(key, y));
    });
    remembered
}

/// Calls `load` while the end of a scrolled list is within `ahead` px of
/// the view and `ready()` (not already loading, more to load). `viewport`
/// and `content` give the heights; read from state, they re-run it too.
pub fn use_load_near_end(
    scroll: ScrollController,
    viewport: impl Fn() -> f32 + 'static,
    content: impl Fn() -> f32 + 'static,
    ahead: f32,
    ready: impl Fn() -> bool + 'static,
    load: impl Fn() + 'static,
) {
    use_side_effect(move || {
        let (_, y): (f64, f64) = scroll.into();
        let viewport = viewport();
        if viewport > 0. && ready() && y as f32 + viewport >= content() - ahead {
            load();
        }
    });
}
