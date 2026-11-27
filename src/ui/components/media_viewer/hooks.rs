use std::rc::Rc;

use freya::prelude::*;
use freya_query::prelude::QueryCapability;

use super::gesture::Gesture;
use super::{MediaViewerItem, ViewerSource};
use crate::utils::queries::{FetchMediaContent, media_source_key};

/// Load more when the selection is within this many items of the start.
const PREFETCH_AHEAD: usize = 2;

/// Full-resolution bytes of the selected item, `None` while they load.
///
/// The bytes are cleared (and the gesture reset) inline during the render that
/// sees a new selection: an effect would run after it and draw one frame of
/// the old image.
pub(super) fn use_current_bytes(
    items: &Rc<[MediaViewerItem]>,
    selected_key: State<Option<String>>,
    mut gesture: State<Gesture>,
) -> State<Option<Vec<u8>>> {
    let mut current_bytes: State<Option<Vec<u8>>> = use_state(|| None);
    let mut last_fetched_key: State<Option<String>> = use_state(|| None);

    let current_key = selected_key.read().clone();
    let prev_key = last_fetched_key.read().clone();
    if current_key != prev_key {
        *current_bytes.write() = None;
        *last_fetched_key.write() = current_key.clone();
        gesture.write().reset();
    }

    let items = items.clone();
    use_side_effect_with_deps(&current_key, move |key| {
        let Some(k) = key.as_deref() else { return };
        let Some(item) = items.iter().find(|i| i.key == k) else {
            return;
        };
        match &item.source {
            ViewerSource::Bytes(b) => *current_bytes.write() = Some(b.clone()),
            ViewerSource::Remote(s) => {
                let fetch_key = media_source_key(s);
                let expected_key = item.key.clone();
                spawn(async move {
                    if let Ok(b) = FetchMediaContent.run(&fetch_key).await {
                        // A slower earlier fetch must not overwrite a later one.
                        let still_current =
                            selected_key.read().as_deref() == Some(expected_key.as_str());
                        if still_current {
                            *current_bytes.write() = Some(b);
                        }
                    }
                });
            }
        }
    });
    current_bytes
}

/// Paging between the items, closing, and loading older ones at the start.
#[derive(Clone)]
pub(super) struct ViewerNav {
    items: Rc<[MediaViewerItem]>,
    selected_key: State<Option<String>>,
    /// The user pressed next at the end and waits for older items to load.
    pub want_next: State<bool>,
    on_load_more: Option<Rc<dyn Fn()>>,
}

impl ViewerNav {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn prev(&self, idx: usize) {
        let (mut selected_key, mut want_next) = (self.selected_key, self.want_next);
        want_next.set(false);
        if idx > 0 {
            selected_key.set(Some(self.items[idx - 1].key.clone()));
        } else if let Some(f) = &self.on_load_more {
            f();
        }
    }

    pub fn next(&self, idx: usize) {
        let (mut selected_key, mut want_next) = (self.selected_key, self.want_next);
        if idx + 1 < self.items.len() {
            want_next.set(false);
            selected_key.set(Some(self.items[idx + 1].key.clone()));
        } else if let Some(f) = &self.on_load_more {
            f();
            want_next.set(true);
        }
    }

    pub fn close(&self) {
        let (mut selected_key, mut want_next) = (self.selected_key, self.want_next);
        selected_key.set(None);
        want_next.set(false);
    }
}

pub(super) fn use_viewer_nav(
    items: &Rc<[MediaViewerItem]>,
    selected_key: State<Option<String>>,
    on_load_more: Option<Rc<dyn Fn()>>,
) -> ViewerNav {
    let want_next: State<bool> = use_state(|| false);
    let items_len = items.len();
    let mut known_count: State<usize> = use_state(move || items_len);
    let nav = ViewerNav {
        items: items.clone(),
        selected_key,
        want_next,
        on_load_more,
    };

    // Near the start of the loaded list: load more, on navigation only.
    let prefetch_key = selected_key.read().clone();
    let (prefetch_items, prefetch_load) = (items.clone(), nav.on_load_more.clone());
    use_side_effect_with_deps(&prefetch_key, move |key| {
        let Some(k) = key.as_deref() else { return };
        let near_start = prefetch_items
            .iter()
            .position(|it| it.key == k)
            .is_some_and(|i| i < PREFETCH_AHEAD);
        if let (true, Some(f)) = (near_start, &prefetch_load) {
            f();
        }
    });

    // The back gesture closes the viewer, not the page under it.
    let back = nav.clone();
    crate::app::navigation::use_back_handler(move |pass| {
        if selected_key.peek().is_none() {
            return false;
        }
        if pass == crate::app::navigation::Back::Handle {
            back.close();
        }
        true
    });

    // New items arrived: move on to the first one if the user waits for it.
    let (grown_items, grown_nav) = (items.clone(), nav.clone());
    use_side_effect_with_deps(&items_len, move |&count| {
        let known = *known_count.peek();
        if count <= known {
            return;
        }
        *known_count.write() = count;
        if *grown_nav.want_next.peek() {
            let (mut selected_key, mut want_next) = (grown_nav.selected_key, grown_nav.want_next);
            if let Some(item) = grown_items.get(known) {
                selected_key.set(Some(item.key.clone()));
            }
            want_next.set(false);
        }
    });
    nav
}
