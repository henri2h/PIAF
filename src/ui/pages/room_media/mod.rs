use std::rc::Rc;
use std::sync::Arc;

use crate::app::navigation::{go_back_or_home, use_back_handler};
use freya::prelude::*;

use crate::ui::components::{
    Chip, MediaViewer, MediaViewerItem, Snackbar, TopAppBar, TopAppBarTitle, confirm_dialog,
    empty_state, loading_state,
};
use crate::utils::const_values::AppColors;
use crate::utils::timeline_media::{MediaEntry, MediaKind};
use crate::utils::{use_app_colors, use_remembered_scroll};

mod actions;
mod date_picker;
mod entry_list;
mod fast_scroll;
mod gallery_ctx;
mod grid_cols;
mod grid_layout;
mod loading_banner;
mod media_grid;
mod media_thumb;
mod selection;
mod use_room_media;

use entry_list::EntryList;
use gallery_ctx::{GalleryCtx, use_provide_gallery_ctx};
use loading_banner::LoadingBanner;
use media_grid::MediaGrid;
use use_room_media::{HistoryState, RoomMedia, use_room_media};

/// Start loading older history this close to the end of a list, in pixels.
const LOAD_AHEAD: f32 = 400.;

/// What to do with the selected images.
#[derive(Clone, Copy, PartialEq)]
enum SelectionAction {
    Save,
    Share,
    Delete,
}

thread_local! {
    /// Each room's last tab, for when its gallery is opened again.
    static LAST_TAB: std::cell::RefCell<std::collections::HashMap<String, Tab>> =
        Default::default();
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Images,
    Files,
    Links,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Images, Tab::Files, Tab::Links];

    fn label(self) -> &'static str {
        match self {
            Tab::Images => "Images",
            Tab::Files => "Files",
            Tab::Links => "Links",
        }
    }

    fn icon(self) -> Bytes {
        match self {
            Tab::Images => freya_icons::lucide::image(),
            Tab::Files => freya_icons::lucide::file(),
            Tab::Links => freya_icons::lucide::link(),
        }
    }

    fn kind(self) -> MediaKind {
        match self {
            Tab::Images => MediaKind::Image,
            Tab::Files => MediaKind::File,
            Tab::Links => MediaKind::Link,
        }
    }

    fn matches(self, entry: &MediaEntry) -> bool {
        entry.kind() == self.kind()
    }
}

/// Images, files and links shared in a room.
#[derive(Clone, PartialEq)]
pub struct RoomMediaPage {
    pub room_id: String,
}

impl Component for RoomMediaPage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let media = use_room_media(&self.room_id);
        let room = self.room_id.clone();
        let tab = use_state(|| {
            LAST_TAB
                .with(|t| t.borrow().get(&room).copied())
                .unwrap_or(Tab::Images)
        });
        let room = self.room_id.clone();
        use_side_effect(move || {
            let current = *tab.read();
            LAST_TAB.with(|t| t.borrow_mut().insert(room.clone(), current));
        });
        let selected_key: State<Option<String>> = use_state(|| None);
        // Owned here: the viewer replaces the grid, and closing it must land
        // back where the user was. Remembered for when the page is opened again.
        let remembered = use_remembered_scroll(&format!("media/{}/images", self.room_id));
        let grid_scroll = remembered.scroll;
        // The grid comes back from the viewer laid out shorter at first.
        use_side_effect(move || {
            if selected_key.read().is_some() {
                remembered.keep_position();
            }
        });
        let ctx = use_provide_gallery_ctx(&self.room_id, media, grid_scroll);
        let mut confirm_delete = use_state(|| false);
        let action: State<Option<SelectionAction>> = use_state(|| None);
        use_back_handler(move || {
            let mut selection = ctx.selection;
            let selecting = !selection.peek().is_empty();
            if selecting {
                selection.write().clear();
            }
            selecting
        });
        // Runs here, not in a button or dialog: their tasks end with them.
        let room_id = self.room_id.clone();
        use_side_effect(move || {
            let Some(act) = *action.read() else { return };
            let mut action = action;
            action.set(None);
            let picked = selected_entries(ctx);
            let (mut message, mut selection) = (ctx.message, ctx.selection);
            let room_id = room_id.clone();
            spawn(async move {
                match act {
                    SelectionAction::Save => {
                        let n = actions::save(&picked).await;
                        message.set(Some(count_text(n, "saved")));
                    }
                    SelectionAction::Share => {
                        if actions::share(&picked).await == 0 {
                            message.set(Some("Couldn't load the images".to_string()));
                        }
                    }
                    SelectionAction::Delete => {
                        let ids: Vec<String> = picked
                            .iter()
                            .filter(|e| ctx.can_delete(e))
                            .filter_map(|e| e.event_id.clone())
                            .collect();
                        let total = ids.len();
                        let failed = actions::delete(&room_id, ids).await;
                        message.set(Some(if failed == 0 {
                            count_text(total, "deleted")
                        } else {
                            format!("Couldn't delete {failed} of {total}")
                        }));
                    }
                }
                selection.write().clear();
            });
        });

        if selected_key.read().is_some() {
            return viewer(media, selected_key, self.room_id.clone()).into_element();
        }

        let current = *tab.read();
        let entries = media.entries.read().clone();
        let selecting = ctx.selecting();
        let selected_count = ctx.selection.read().len();
        let all_deletable = selecting && selected_entries(ctx).iter().all(|e| ctx.can_delete(e));
        let body = if *media.loading.read() {
            loading_state(None, c).into_element()
        } else if *media.failed.read() {
            empty_state(
                freya_icons::lucide::circle_alert(),
                "Couldn't load this room's media",
                None,
                c,
            )
            .into_element()
        } else {
            match current {
                Tab::Images => MediaGrid {
                    media,
                    selected_key,
                    scroll: grid_scroll,
                }
                .into_element(),
                // Keyed: switching tabs must remount (the list's memo captures `kind`).
                Tab::Files => rect()
                    .key("files")
                    .expanded()
                    .child(EntryList {
                        media,
                        kind: MediaKind::File,
                        room_id: self.room_id.clone(),
                    })
                    .into_element(),
                // Keyed: switching tabs must remount (the list's memo captures `kind`).
                Tab::Links => rect()
                    .key("links")
                    .expanded()
                    .child(EntryList {
                        media,
                        kind: MediaKind::Link,
                        room_id: self.room_id.clone(),
                    })
                    .into_element(),
            }
        };

        rect()
            .expanded()
            .vertical()
            .content(Content::Flex)
            .background(c.surface)
            // The image viewer handles its own Esc; it isn't mounted with this.
            .on_global_key_down(move |e: Event<KeyboardEventData>| {
                track_modifiers(ctx, &e);
                if e.key == Key::Named(NamedKey::Escape) {
                    let mut selection = ctx.selection;
                    if selection.peek().is_empty() {
                        go_back_or_home();
                    } else {
                        selection.write().clear();
                    }
                }
            })
            .on_global_key_up(move |e: Event<KeyboardEventData>| track_modifiers(ctx, &e))
            // Keyed: the bar's actions aren't part of its props.
            .child(
                rect()
                    .key(format!(
                        "bar-{selecting}-{selected_count}-{all_deletable}-{}",
                        current == Tab::Images
                    ))
                    .child(if selecting {
                        selection_bar(ctx, selected_count, all_deletable, action, confirm_delete)
                    } else {
                        let mut bar = TopAppBar::new("Media");
                        if current == Tab::Images && !entries.is_empty() {
                            let jump_open = ctx.jump_open;
                            bar = bar.action(freya_icons::lucide::calendar(), move || {
                                let mut jump_open = jump_open;
                                jump_open.set(true)
                            });
                        }
                        bar
                    }),
            )
            .child(tab_bar(tab, &entries, ctx))
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(body)
                    .child(LoadingBanner {
                        active: *media.paginating.read() && !*media.loading.read(),
                    }),
            )
            .child(Snackbar {
                message: ctx.message,
            })
            .maybe_child(confirm_delete.read().then(|| {
                let noun = if selected_count == 1 {
                    "image"
                } else {
                    "images"
                };
                confirm_dialog(
                    format!("Delete {selected_count} {noun}?"),
                    "The messages are removed for everyone in the room.",
                    "Delete",
                    move || confirm_delete.set(false),
                    move || {
                        confirm_delete.set(false);
                        let mut action = action;
                        action.set(Some(SelectionAction::Delete));
                    },
                )
            }))
            .into_element()
    }
}

fn viewer(media: RoomMedia, selected_key: State<Option<String>>, room_id: String) -> MediaViewer {
    let items = MediaViewerItem::from_entries(media.entries.read().iter().map(|e| &**e));
    let on_load_more: Option<Rc<dyn Fn()>> = (media.history(MediaKind::Image)
        == HistoryState::More)
        .then(|| Rc::new(move || media.load_more(MediaKind::Image)) as Rc<dyn Fn()>);
    MediaViewer {
        items,
        selected_key,
        on_load_more,
        on_show_in_chat: Some(Rc::new(move |key: String| {
            if !key.starts_with("local-") {
                crate::app::navigation::navigate_to_room_at_event(room_id.clone(), key);
            }
        })),
    }
}

fn tab_bar(tab: State<Tab>, entries: &[Arc<MediaEntry>], ctx: GalleryCtx) -> Element {
    let current = *tab.read();
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .padding(Gaps::new(4., 12., 8., 12.))
        .spacing(6.)
        .children(Tab::ALL.into_iter().map(|t| {
            let count = entries.iter().filter(|e| t.matches(e)).count();
            let text = if count > 0 {
                format!("{} {count}", t.label())
            } else {
                t.label().to_string()
            };
            let mut tab = tab;
            Chip::new(text, t == current, move |_| {
                // The selection holds images only.
                let mut selection = ctx.selection;
                selection.write().clear();
                tab.set(t)
            })
            .icon(t.icon())
            .width(Size::flex(1.))
            .height(34.)
            .into_element()
        }))
        .into_element()
}

/// Bottom of a `kind` list: spinner while loading, then the empty message
/// (when the list has nothing) and "Load older" while more history may exist.
fn list_footer(
    c: AppColors,
    media: RoomMedia,
    kind: MediaKind,
    empty: Option<&'static str>,
) -> Element {
    let history = media.history(kind);
    let loading = *media.paginating.read() || history == HistoryState::More;
    let footer = rect().center().width(Size::fill()).vertical().spacing(12.);
    let footer = match empty {
        Some(_) => footer.height(Size::px(240.)),
        None => footer.height(Size::px(60.)),
    };
    if loading {
        return footer.child(CircularLoader::new()).into_element();
    }
    footer
        .maybe_child(empty.map(|text| label().text(text).font_size(15.).color(c.on_surface_muted)))
        .maybe_child((history == HistoryState::Paused).then(|| {
            Button::new()
                .on_press(move |_| media.load_more(kind))
                .child("Load older")
        }))
        .into_element()
}

/// Loads older `kind` history while the end of a list is within `LOAD_AHEAD`
/// of the viewport. `content_height` computes the list's full height from
/// state (memos), not from the last render: a request's last entries and its
/// completion arrive together, before the list re-renders.
fn use_auto_load(
    media: RoomMedia,
    kind: MediaKind,
    scroll: ScrollController,
    viewport: State<Size2D>,
    content_height: impl Fn() -> f32 + 'static,
) {
    use_side_effect(move || {
        if *media.paginating.read() || *media.loading.read() {
            return;
        }
        let viewport = viewport.read().height;
        if media.history(kind) != HistoryState::More || viewport <= 0. {
            return;
        }
        let (_, y) = Into::<(i32, i32)>::into(scroll);
        if -y as f32 + viewport >= content_height() - LOAD_AHEAD {
            media.load_more(kind);
        }
    });
}

fn selected_entries(ctx: GalleryCtx) -> Vec<Arc<MediaEntry>> {
    let selection = ctx.selection.read();
    ctx.visible(MediaKind::Image)
        .into_iter()
        .filter(|e| selection.contains(&e.key))
        .collect()
}

fn count_text(n: usize, done: &str) -> String {
    format!("{n} {} {done}", if n == 1 { "image" } else { "images" })
}

/// Ctrl / Shift as last seen on a key event (for clicks, which carry none).
fn track_modifiers(ctx: GalleryCtx, e: &KeyboardEventData) {
    let (mut ctrl, mut shift) = (ctx.ctrl, ctx.shift);
    let (is_ctrl, is_shift) = (e.modifiers.ctrl(), e.modifiers.shift());
    if *ctrl.peek() != is_ctrl {
        ctrl.set(is_ctrl);
    }
    if *shift.peek() != is_shift {
        shift.set(is_shift);
    }
}

/// The bar while images are selected: their count, and what to do with them.
#[allow(clippy::arc_with_non_send_sync)] // `TopAppBar` holds its handlers in an `Arc`.
fn selection_bar(
    ctx: GalleryCtx,
    count: usize,
    can_delete: bool,
    action: State<Option<SelectionAction>>,
    confirm_delete: State<bool>,
) -> TopAppBar {
    let mut bar = TopAppBar::new("");
    bar.title = TopAppBarTitle::Text(format!("{count} selected"));
    bar.on_back = Some(Arc::new(move || {
        let mut selection = ctx.selection;
        selection.write().clear();
    }));
    let request = move |what| {
        let mut action = action;
        action.set(Some(what));
    };
    if can_delete {
        bar = bar.action(freya_icons::lucide::trash_2(), move || {
            let mut confirm = confirm_delete;
            confirm.set(true)
        });
    }
    if cfg!(target_os = "android") {
        bar = bar.action(freya_icons::lucide::share_2(), move || {
            request(SelectionAction::Share)
        });
    }
    bar.action(freya_icons::lucide::download(), move || {
        request(SelectionAction::Save)
    })
}
