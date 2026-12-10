mod controls;
mod gesture;
mod hooks;
mod panes;
mod touch;

use std::rc::Rc;

use freya::prelude::*;

use matrix_sdk::ruma::events::room::MediaSource;

use crate::utils::{
    queries::media_source_key,
    timeline_media::{MediaContent, MediaEntry},
};

use super::use_fade;
use controls::Controls;
use gesture::{Gesture, Point};
use hooks::{use_current_bytes, use_viewer_nav};
use std::time::Instant;

#[derive(Clone)]
pub enum ViewerSource {
    Bytes(Vec<u8>),
    Remote(MediaSource),
}

impl PartialEq for ViewerSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bytes(a), Self::Bytes(b)) => a == b,
            (Self::Remote(a), Self::Remote(b)) => media_source_key(a) == media_source_key(b),
            _ => false,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct MediaViewerItem {
    pub key: String,
    pub source: ViewerSource,
    /// (sender_name, timestamp) shown in the viewer header.
    pub info: Option<(String, String)>,
    pub caption: Option<String>,
    pub blurhash: Option<String>,
    pub thumbnail_source: Option<ViewerSource>,
}

impl MediaViewerItem {
    /// The images among `entries` (files and links are left out).
    pub fn from_entries<E: std::borrow::Borrow<MediaEntry>>(
        entries: impl IntoIterator<Item = E>,
    ) -> Rc<[Self]> {
        entries
            .into_iter()
            .filter_map(|e| Self::from_entry(e.borrow()))
            .collect()
    }

    /// Viewer item for an image entry; `None` for files and links.
    pub fn from_entry(entry: &MediaEntry) -> Option<Self> {
        let MediaContent::Image {
            source,
            caption,
            blurhash,
            thumbnail_source,
        } = &entry.content
        else {
            return None;
        };
        Some(Self {
            key: entry.key.clone(),
            source: ViewerSource::Remote(source.clone()),
            info: Some((entry.sender_name.clone(), entry.timestamp.clone())),
            caption: caption.clone(),
            blurhash: blurhash.clone(),
            thumbnail_source: thumbnail_source.clone().map(ViewerSource::Remote),
        })
    }
}

pub struct MediaViewer {
    pub items: Rc<[MediaViewerItem]>,
    pub selected_key: State<Option<String>>,
    pub on_load_more: Option<Rc<dyn Fn()>>,
    /// Shows a "Show in chat" button; called with the item key (its event ID).
    pub on_show_in_chat: Option<Rc<dyn Fn(String)>>,
}

impl PartialEq for MediaViewer {
    fn eq(&self, other: &Self) -> bool {
        (Rc::ptr_eq(&self.items, &other.items) || self.items == other.items)
            && self.selected_key == other.selected_key
    }
}

impl Component for MediaViewer {
    fn render(&self) -> impl IntoElement {
        let items = self.items.clone();
        let selected_key = self.selected_key;
        let on_load_more = self.on_load_more.clone();

        // Touch state of the shown image; the controls (hidden by a tap).
        let gesture = use_state(Gesture::default);
        let anim_gen = use_state(|| 0u64);
        let chrome = use_state(|| true);
        let clock = use_hook(|| Rc::new(Instant::now())).clone();
        let chrome_opacity = use_fade(
            *chrome.read() && gesture.read().dismiss_progress() < 0.05,
            150,
        );
        let current_bytes = use_current_bytes(&items, selected_key, gesture);
        let nav = use_viewer_nav(&items, selected_key, on_load_more.clone());

        let key_str = selected_key.read().clone();
        let idx = key_str
            .as_deref()
            .and_then(|k| items.iter().position(|i| i.key == k));
        let Some(idx) = idx else {
            return rect().into_element();
        };

        let total = items.len();
        let item = &items[idx];
        let go_prev: Rc<dyn Fn()> = {
            let nav = nav.clone();
            Rc::new(move || nav.prev(idx))
        };
        let go_next: Rc<dyn Fn()> = {
            let nav = nav.clone();
            Rc::new(move || nav.next(idx))
        };
        let close: Rc<dyn Fn()> = {
            let nav = nav.clone();
            Rc::new(move || nav.close())
        };

        let on_key_down = {
            let (go_prev, go_next, close) = (go_prev.clone(), go_next.clone(), close.clone());
            move |e: Event<KeyboardEventData>| match &e.key {
                Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowUp) => go_prev(),
                Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::ArrowDown) => go_next(),
                Key::Named(NamedKey::Escape) => close(),
                _ => {}
            }
        };
        let on_touch = touch::touch_handler(gesture, anim_gen, chrome, clock, nav.clone(), idx);

        let g = gesture.read().clone();
        let bytes = current_bytes.read().clone();
        let strip = panes::strip(&g, &items, idx, bytes.clone(), *nav.want_next.read());
        let controls = Controls {
            item,
            idx,
            total,
            bytes,
            opacity: chrome_opacity,
            height: g.viewport.y,
            can_load_more: on_load_more.is_some(),
            on_show_in_chat: self.on_show_in_chat.clone(),
            go_prev,
            go_next,
            close,
        }
        .build();

        let backdrop = (1. - g.dismiss_progress()) * 255.;
        rect()
            .expanded()
            .background((0u8, 0u8, 0u8, backdrop as u8))
            .on_global_key_down(on_key_down)
            .on_sized(move |e: Event<SizedEventData>| {
                let size = Point::new(e.area.width(), e.area.height());
                let mut gesture = gesture;
                if gesture.peek().viewport != size {
                    gesture.write().viewport = size;
                }
            })
            .on_touch_start(on_touch.clone())
            .on_touch_move(on_touch.clone())
            .on_touch_end(on_touch.clone())
            .on_touch_cancel(on_touch)
            .child(strip)
            .children(controls)
            .into()
    }
}

/// `viewer` over the whole page (the page stays mounted underneath: a
/// composer keeps its text, a list its position). `layer`: above the page's
/// own floating elements.
pub fn viewer_overlay(viewer: MediaViewer, layer: i16) -> Element {
    rect()
        .position(Position::new_absolute().top(0.).left(0.))
        .layer(layer)
        // Not `expanded()`: that is the space the siblings leave, none here.
        .width(Size::percent(100.))
        .height(Size::percent(100.))
        .child(viewer)
        .into_element()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use freya::prelude::*;
    use freya_testing::prelude::*;

    use super::{MediaViewer, MediaViewerItem, ViewerSource};

    thread_local! {
        static SELECTED: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    fn item(key: &str) -> MediaViewerItem {
        MediaViewerItem {
            key: key.to_string(),
            source: ViewerSource::Bytes(vec![]),
            info: Some(("Henri".into(), "Apr 22".into())),
            caption: Some("A caption".into()),
            blurhash: None,
            thumbnail_source: None,
        }
    }

    fn app() -> impl IntoElement {
        use_init_theme(dark_theme);
        let selected = use_state(|| Some("b".to_string()));
        SELECTED.with(|s| *s.borrow_mut() = selected.read().clone());
        MediaViewer {
            items: Rc::from([item("a"), item("b"), item("c")]),
            selected_key: selected,
            on_load_more: None,
            on_show_in_chat: None,
        }
    }

    fn runner() -> (tokio::runtime::Runtime, TestingRunner) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let test = {
            let _guard = runtime.enter();
            let (mut test, _) = TestingRunner::new(app, Size2D::new(400., 800.), |_| {}, 1.0);
            test.sync_and_update();
            test
        };
        (runtime, test)
    }

    fn drag(test: &mut TestingRunner, from: (f64, f64), to: (f64, f64)) {
        test.press_touch(from);
        for i in 1..=6 {
            let f = i as f64 / 6.;
            test.move_touch((from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f));
        }
        test.release_touch(to);
        // The settle animation, then the switch.
        test.poll(Duration::from_millis(16), Duration::from_millis(400));
    }

    fn selected() -> Option<String> {
        SELECTED.with(|s| s.borrow().clone())
    }

    fn controls_shown(test: &TestingRunner) -> bool {
        test.find(|_, element| Label::try_downcast(element).filter(|l| l.text.as_ref() == "Henri"))
            .is_some()
    }

    #[test]
    fn swipe_left_shows_the_next_image() {
        let (runtime, mut test) = runner();
        let _guard = runtime.enter();
        drag(&mut test, (300., 400.), (60., 410.));
        assert_eq!(selected().as_deref(), Some("c"));
    }

    #[test]
    fn swipe_down_closes() {
        let (runtime, mut test) = runner();
        let _guard = runtime.enter();
        drag(&mut test, (200., 300.), (205., 560.));
        assert_eq!(selected(), None);
    }

    #[test]
    fn back_closes_the_viewer_first() {
        let (runtime, mut test) = runner();
        let _guard = runtime.enter();
        assert!(crate::app::navigation::handle_back());
        test.sync_and_update();
        assert_eq!(selected(), None);
        assert!(
            !crate::app::navigation::handle_back(),
            "closed: back is the page's again"
        );
    }

    #[test]
    fn a_tap_toggles_the_controls() {
        let (runtime, mut test) = runner();
        let _guard = runtime.enter();
        assert!(controls_shown(&test));
        test.press_touch((200., 400.));
        test.release_touch((200., 400.));
        test.poll(Duration::from_millis(16), Duration::from_millis(600));
        assert!(!controls_shown(&test), "hidden after a tap");
        test.press_touch((200., 400.));
        test.release_touch((200., 400.));
        test.poll(Duration::from_millis(16), Duration::from_millis(600));
        assert!(controls_shown(&test), "back after another");
    }
}
