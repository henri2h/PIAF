mod account_switcher;
mod app_bar;
mod collapsing_filter_bar;
mod filter_bar;
mod invites_row;
mod room_list;
pub mod room_list_item;
pub mod room_list_model;
mod room_menu;
mod row_interaction;
pub mod search;
mod search_panel;
mod search_tile;
mod space_rail;
mod verify_banner;

use std::sync::atomic::Ordering;

use app_bar::HomeAppBar;
use collapsing_filter_bar::CollapsingFilterBar;
use freya::prelude::*;

use crate::ui::components::{HoverableExt, slot, use_fade};
use filter_bar::filter_bar_height;
use room_list::FilterBarScroll;
pub(crate) use room_list::RoomList;
pub(crate) use room_list_model::{Mailbox, RoomFilter};
pub use search::SearchFilter;
pub use search_panel::SearchResults;
use space_rail::SpaceRail;
use verify_banner::VerifyBanner;

use crate::ACTIVE_ROOM_RX;
use crate::logging::RenderTimer;
use crate::utils::const_values::AppColors;
use crate::utils::spaces;
use crate::utils::{use_app_colors, use_watch, use_watch_tick};

// ---------------------------------------------------------------------------
// Shared context for the currently active room ID
// ---------------------------------------------------------------------------

/// Provided by HomePage; consumed by RoomListItem to highlight the active room.
#[derive(Clone, Copy)]
pub struct ActiveRoomCtx(pub State<Option<String>>);

/// Mirrors ACTIVE_ROOM_RX as context so rows re-render in place (highlight)
/// without remounting VirtualScrollView, which would reset scroll position.
fn provide_active_room_context() {
    let active_room = use_watch(ACTIVE_ROOM_RX.get().expect("not initialized"));
    use_provide_context(|| ActiveRoomCtx(active_room));
}

// ---------------------------------------------------------------------------
// HomePage
// ---------------------------------------------------------------------------

thread_local! {
    static LAST_LIST: std::cell::RefCell<(RoomFilter, Mailbox)> =
        const { std::cell::RefCell::new((RoomFilter::All, Mailbox::Inbox)) };
}

#[derive(PartialEq)]
pub struct HomePage {}

impl Component for HomePage {
    fn render(&self) -> impl IntoElement {
        let _timer = RenderTimer::new("HomePage");
        let c = use_app_colors();
        provide_active_room_context();
        // Back on the room list: search mode is over.
        use_hook(crate::ui::pages::search::clear_last_query);

        let search: State<String> = use_state(String::new);
        let search_open: State<bool> = use_state(|| false);
        // Kept across remounts (back from a room in narrow mode), with the
        // list's scroll position.
        let filter: State<RoomFilter> = use_state(|| LAST_LIST.with(|l| l.borrow().0.clone()));
        let mailbox: State<Mailbox> = use_state(|| LAST_LIST.with(|l| l.borrow().1));
        use_side_effect(move || {
            let last = (filter.read().clone(), *mailbox.read());
            LAST_LIST.with(|l| *l.borrow_mut() = last);
        });
        // Pixels of the filter bar slid out of view, following the list's scroll.
        let chips_hidden: State<f32> = use_state(|| 0.);
        // Whether the bar is mostly in view.
        let chips_visible: State<bool> = use_state(|| true);
        // The list scrolled under the bars: they take a tinted surface.
        let list_scrolled: State<bool> = use_state(|| false);

        // Re-render on sync ticks so the session-expired banner appears.
        let _sync = use_watch_tick(crate::SYNC_RX.get().expect("not initialized"));

        let search_active = !search.read().trim().is_empty();
        // The FAB stays put while scrolling; hidden only while searching.
        let fab_shown = use_fade(!search_active, 200);
        let session_expired = crate::SESSION_EXPIRED.load(Ordering::Relaxed);
        // Desktop: the space picked in the rail narrows the list (Android
        // has a Spaces tab instead).
        let spaces = use_watch(spaces::receiver());
        let selection = use_watch(spaces::selection());
        let show_rail = !cfg!(target_os = "android") && !spaces.read().is_empty();
        let (space, sub) = if show_rail {
            let selection = selection.read();
            (
                spaces::selected(&spaces.read(), &selection).cloned(),
                selection.sub.clone(),
            )
        } else {
            (None, None)
        };
        let scope = space.as_ref().map(|s| s.scope(sub.as_deref()));
        let position_key = format!(
            "home/{:?}/{:?}/{}/{}",
            *mailbox.read(),
            *filter.read(),
            space.as_ref().map_or("", |s| s.room_id.as_str()),
            sub.as_deref().unwrap_or(""),
        );
        let bar_height = filter_bar_height(space.as_ref());

        let column = rect()
            .width(Size::flex(1.))
            .height(Size::fill())
            .vertical()
            .content(Content::Flex)
            .child(HomeAppBar {
                search,
                search_open,
                tinted: list_scrolled,
            })
            .child(if session_expired {
                session_expired_banner(c)
            } else {
                rect().into_element()
            })
            .child(VerifyBanner)
            .child(if search_active {
                SearchResults {
                    search,
                    filter: SearchFilter::All,
                    on_scroll: None,
                }
                .into_element()
            } else {
                // The bar overlays the list, which leaves room for it at its top.
                rect()
                    .width(Size::fill())
                    .height(Size::fill())
                    .overflow(Overflow::Clip)
                    .child(RoomList {
                        mailbox: *mailbox.read(),
                        filter: filter.read().clone(),
                        filter_bar: Some(FilterBarScroll {
                            hidden: chips_hidden,
                            visible: chips_visible,
                            scrolled: list_scrolled,
                            height: bar_height,
                        }),
                        scope,
                        position_key,
                        trailing_space: FAB_CLEARANCE,
                    })
                    .child(CollapsingFilterBar {
                        hidden: chips_hidden,
                        tinted: list_scrolled,
                        mailbox,
                        filter,
                        space,
                        sub,
                    })
                    .into_element()
            })
            .maybe_child((fab_shown > 0.).then(|| new_chat_fab(c, fab_shown)));

        rect()
            .expanded()
            .horizontal()
            .content(Content::Flex)
            .background(c.surface)
            // Slots: the rail comes with the first space; the list must not remount.
            .child(slot(show_rail.then(|| SpaceRail.into_element())))
            .child(slot(show_rail.then(|| {
                rect()
                    .width(Size::px(1.))
                    .height(Size::fill())
                    .background(c.outline_variant_light)
                    .into_element()
            })))
            .child(column)
    }
}

/// The new-chat button's height and margin: the list's last row scrolls
/// clear of it.
const FAB_CLEARANCE: f32 = 56. + 16. + 8.;

/// Material floating action button, bottom right: start a new chat.
/// `shown`: 0 (hidden below the edge) to 1 (in place).
fn new_chat_fab(c: AppColors, shown: f32) -> Element {
    rect()
        .position(Position::new_absolute().bottom(16.).right(16.))
        .offset_y((1. - shown) * 88.)
        .opacity(shown)
        // Layers grow by one per nesting level, so the list rows sit far above
        // `layer(1)`. Jump well past them, but stay below overlays (popups, menus).
        .layer(1000)
        .corner_radius(16.)
        .shadow(Shadow::new().y(3.).blur(8.).color((0, 0, 0, 60)))
        .child(
            TooltipContainer::new(Tooltip::new_text("New chat"))
                .position(AttachedPosition::Top)
                .child(
                    rect()
                        .center()
                        .width(Size::px(56.))
                        .height(Size::px(56.))
                        .corner_radius(16.)
                        .background(c.primary_container)
                        // Solid nodes only block hover for events they listen to: without
                        // this, room rows (`on_pointer_over`) underneath light up too.
                        .on_pointer_over(|_| {})
                        .on_press(|_| {
                            crate::app::navigation::push(crate::Route::NewChat);
                        })
                        .child(
                            SvgViewer::new(freya_icons::lucide::pencil())
                                .color(c.on_primary_container)
                                .width(Size::px(24.))
                                .height(Size::px(24.)),
                        )
                        .hoverable(Size::px(56.), Size::px(56.), 16.),
                ),
        )
        .into_element()
}

/// Shown once the server revokes our token; sync has stopped. Signing in
/// again replaces the expired account.
fn session_expired_banner(c: AppColors) -> Element {
    rect()
        .horizontal()
        .content(Content::Flex)
        .width(Size::fill())
        .padding(Gaps::new(8., 8., 8., 16.))
        .spacing(12.)
        .cross_align(Alignment::Center)
        .background(c.error)
        .child(
            label()
                .width(Size::flex(1.))
                .text("Session expired: this device was signed out.")
                .font_size(13.)
                .color(c.on_primary),
        )
        .child(
            rect()
                .padding(Gaps::new(8., 14., 8., 14.))
                .corner_radius(16.)
                .background(c.on_primary)
                .on_press(|_| crate::app::navigation::push(crate::Route::LoginPage))
                .child(
                    label()
                        .text("Sign in again")
                        .font_size(13.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(c.error),
                )
                .hoverable(Size::auto(), Size::auto(), 16.),
        )
        .into()
}
