use std::rc::Rc;
use std::time::Duration;

use freya::animation::*;
use freya::prelude::*;

use super::super::room_list::RoomListCtx;
use crate::ui::components::{Swipe, SwipeBounds, use_swipe};
use crate::utils::const_values::AppColors;
use crate::utils::haptics::{self, Haptic};
use crate::utils::room_actions::{self, RoomAction};
use crate::utils::room_list::RoomSummary;
use crate::utils::swipe_actions::{self, Side, SwipeAction};

/// Furthest travel before the rubber band, and the commit point.
const MAX_TRAVEL: f64 = 120.;
const COMMIT: f32 = 88.;
/// A finger resting this long is a press, not the start of a scroll.
const TAP_TIMEOUT: Duration = Duration::from_millis(90);
/// How long a quick tap stays highlighted.
const TAP_FLASH: Duration = Duration::from_millis(160);
const LONG_PRESS_DELAY: Duration = Duration::from_millis(350);
const LONG_PRESS_HIGHLIGHT: Duration = Duration::from_millis(500);
/// Layers grow by one per nesting level: the sliding row is lifted above
/// the panels' icons, nested 4 levels deeper than the panels.
const ROW_LAYER: i16 = 8;
/// From the row's edge to a panel's icon, so it shows as soon as the row slides.
const PANEL_PADDING: f32 = 24.;
/// The swipe icon's box (its name below may be wider).
const ICON_BOX: f32 = 26.;
/// The action's name under the icon: its box, centred on the icon.
const NAME_W: f32 = 80.;
const NAME_H: f32 = 16.;
/// Fade of the colour flash confirming a committed swipe.
const COMMIT_FLASH_MS: u64 = 450;

/// Android row: press highlight, swipe actions (chosen in the settings),
/// long-press menu.
/// Bundled because a recognized swipe or scroll must cancel the press.
#[derive(Clone, Copy)]
pub struct RowInteraction {
    press_gen: State<u64>,
    pressed: State<bool>,
    long_pressed: State<bool>,
    /// Set when the touch was a swipe or long press, until the next touch: its
    /// lift is no tap. Checked by the row's `on_press`, which can run before
    /// or after `on_touch_end` cancels it.
    press_consumed: State<bool>,
    swipe: Swipe,
    /// `(commit count, panel colour)`: each committed swipe flashes the row
    /// in its panel's colour.
    commit_flash: State<(u64, (u8, u8, u8))>,
    /// Opacity of that flash, fading out.
    flash_opacity: f32,
    /// The list's scroll: it cancels the row's touch events once it claims a
    /// touch, so timers check its `touch_generation` instead.
    scroll: Option<ScrollController>,
}

pub fn use_row_interaction() -> RowInteraction {
    let commit_flash = use_state(|| (0u64, (0u8, 0u8, 0u8)));
    let flashed = *commit_flash.read();
    let flash = use_animation_with_dependencies(&flashed, |conf, _| {
        conf.on_creation(OnCreation::Finish);
        conf.on_change(OnChange::Rerun);
        AnimNum::new(0.85, 0.)
            .time(COMMIT_FLASH_MS)
            .ease(Ease::In)
            .function(Function::Quad)
    });
    let flash_opacity = flash.get().value();
    RowInteraction {
        commit_flash,
        flash_opacity,
        press_gen: use_state(|| 0u64),
        pressed: use_state(|| false),
        long_pressed: use_state(|| false),
        press_consumed: use_state(|| false),
        swipe: use_swipe(),
        scroll: try_consume_context::<RoomListCtx>().map(|ctx| ctx.scroll),
    }
}

impl RowInteraction {
    /// Whether the touch being lifted is a tap that should open the room.
    pub fn allows_press(&self) -> bool {
        !*self.press_consumed.peek() && !self.swipe.is_swiping() && !*self.long_pressed.peek()
    }

    pub fn is_highlighted(&self) -> bool {
        *self.pressed.read() || *self.long_pressed.read()
    }

    pub fn feedback(&self, inner: Rect) -> Element {
        inner.into()
    }

    /// No hover buttons over the timestamp on touch screens.
    pub fn meta_opacity(&self) -> f32 {
        1.
    }

    /// Changes once the list takes over this touch or sees it end (the row
    /// then gets neither `touchmove` nor `touchend`).
    fn touch_generation(&self) -> Option<u64> {
        self.scroll.map(|scroll| scroll.touch_generation())
    }

    /// Highlights after the tap timeout, then opens the menu after the long-press delay.
    fn start_press(&self, on_menu: super::OnMenu) {
        let this = *self;
        let (mut press_gen, mut pressed, mut long_pressed) =
            (self.press_gen, self.pressed, self.long_pressed);
        let next_gen = *press_gen.peek() + 1;
        press_gen.set(next_gen);
        let touch = this.touch_generation();
        spawn(async move {
            let still_down = || *press_gen.peek() == next_gen && this.touch_generation() == touch;
            timer(TAP_TIMEOUT).await;
            if !still_down() {
                return;
            }
            pressed.set(true);
            timer(LONG_PRESS_DELAY - TAP_TIMEOUT).await;
            if !still_down() {
                // Its end may never reach the row: clear the highlight here.
                if *press_gen.peek() == next_gen {
                    pressed.set(false);
                }
                return;
            }
            pressed.set(false);
            long_pressed.set(true);
            // The menu has the rest of this touch: no scroll, swipe nor tap.
            *this.press_consumed.write_unchecked() = true;
            this.swipe.cancel();
            if let Some(mut scroll) = this.scroll {
                scroll.release_touch();
            }
            haptics::play(Haptic::HeavyClick);
            on_menu(false);
            timer(LONG_PRESS_HIGHLIGHT).await;
            if *press_gen.peek() == next_gen {
                long_pressed.set(false);
            }
        });
    }

    fn cancel_press(&self) {
        *self.press_gen.write_unchecked() += 1;
        *self.pressed.write_unchecked() = false;
        *self.long_pressed.write_unchecked() = false;
    }

    /// Keeps a quick tap visible for a moment: it lifts before the tap timeout.
    fn flash_tap(&self) {
        let (mut press_gen, mut pressed) = (self.press_gen, self.pressed);
        let next_gen = *press_gen.peek() + 1;
        press_gen.set(next_gen);
        pressed.set(true);
        spawn(async move {
            timer(TAP_FLASH).await;
            if *press_gen.peek() == next_gen {
                pressed.set(false);
            }
        });
    }

    /// Adds touch handlers and the panels revealed behind `highlighted`: each
    /// side's action as chosen in the settings (`swipe_actions`).
    pub fn attach(
        self,
        outer: Rect,
        summary: &RoomSummary,
        c: AppColors,
        highlighted: Element,
        on_menu: super::OnMenu,
    ) -> Rect {
        let state = self;
        let swipe = self.swipe;
        // Read each render: a change in the settings applies at once.
        let right = resolve(swipe_actions::get(Side::Right), summary, c);
        let left = resolve(swipe_actions::get(Side::Left), summary, c);

        let offset = swipe.offset();
        let reveal_right = offset > 4.0 && right.is_some();
        let reveal_left = offset < -4.0 && left.is_some();
        let past_commit = offset.abs() > COMMIT;
        // The action grows in with the swipe; its name shows once releasing commits it.
        let progress = (offset.abs() / COMMIT).min(1.);
        // The icon is centred in the gap the row leaves until it has its
        // padding: never cut by the row's edge.
        let inset = ((offset.abs() - ICON_BOX) / 2.).clamp(0., PANEL_PADDING);

        let shown = if reveal_right {
            right.as_ref()
        } else if reveal_left {
            left.as_ref()
        } else {
            None
        };
        // The revealed side's panel only: the other's colour would show along
        // the clipped edge. Absolute so the row draws over it instead of
        // sharing its height. No negative layer: the page's background would
        // paint over it. 1px short of the row's edges, which would show a
        // line of its colour through their antialiasing.
        let action_panel = shown.map(|a| {
            let (align, padding) = if reveal_right {
                (Alignment::Start, Gaps::new(0., 0., 0., inset))
            } else {
                (Alignment::End, Gaps::new(0., inset, 0., 0.))
            };
            rect()
                .position(
                    Position::new_absolute()
                        .top(0.)
                        .bottom(0.)
                        .left(0.)
                        .right(0.),
                )
                .width(Size::fill())
                .height(Size::fill())
                .padding(Gaps::new(1., 0., 1., 0.))
                .child(
                    rect()
                        .width(Size::fill())
                        .height(Size::fill())
                        .background(a.bg)
                        .horizontal()
                        .main_align(align)
                        .cross_align(Alignment::Center)
                        .padding(padding)
                        .child(swipe_action(
                            a.icon.clone(),
                            a.name,
                            progress,
                            past_commit,
                            a.fg,
                        )),
                )
        });

        // What slides: a flat strip as wide as the row, in the list's colour,
        // carrying the card. Its straight edges meet the panel (the card's
        // rounded corners and inset would show the page through).
        let shifted = rect()
            .width(Size::fill())
            .height(Size::fill())
            .layer(ROW_LAYER)
            .offset_x(offset)
            .child(
                rect()
                    .expanded()
                    .background(c.surface)
                    .padding(super::card_inset())
                    .child(highlighted),
            );

        let commit_flash = self.commit_flash;
        let commit = move |released: f32| {
            let action = if released > 0. { &right } else { &left };
            let Some(action) = action else {
                return;
            };
            let mut commit_flash = commit_flash;
            let count = commit_flash.peek().0 + 1;
            commit_flash.set((count, action.bg));
            haptics::play(Haptic::Click);
            (action.run)();
        };
        let commit_fallback = commit.clone();
        // The finger lifted without this row's `touchend`.
        let finish = move || {
            if swipe.is_swiping() || *state.long_pressed.peek() {
                *state.press_consumed.write_unchecked() = true;
            }
            state.cancel_press();
            if let Some(released) = swipe.end(bounds()) {
                commit_fallback(released);
            }
        };
        let finish_lost = finish.clone();

        outer
            .on_touch_start(move |e: Event<TouchEventData>| {
                *state.press_consumed.write_unchecked() = false;
                swipe.start(e.global_location, state.touch_generation());
                state.start_press(on_menu.clone());
            })
            // Global: the finger drifting onto the next row must keep moving this one.
            .on_global_pointer_move(move |e: Event<PointerEventData>| {
                let was_swiping = swipe.is_swiping();
                if swipe.moved(e.global_location(), bounds(), state.touch_generation()) {
                    state.cancel_press();
                }
                if !was_swiping
                    && swipe.is_swiping()
                    && let Some(scroll) = state.scroll
                {
                    swipe.watch_lost_lift(scroll, finish_lost.clone());
                }
            })
            .on_touch_end(move |e: Event<TouchEventData>| {
                let long_pressed = *state.long_pressed.peek();
                let swiped = swipe.is_swiping();
                // The lift after a long press (menu open) or a swipe is not a tap:
                // otherwise `on_press` opens the room just archived.
                if long_pressed || swiped {
                    *state.press_consumed.write_unchecked() = true;
                    e.prevent_default();
                    state.cancel_press();
                } else {
                    state.flash_tap();
                }
                if let Some(released) = swipe.end(bounds()) {
                    commit(released);
                }
            })
            // The list cancels `touchend` for rows once it claims the drag, and
            // the finger may lift off another row: finish here too.
            .on_global_pointer_up(move |_: Event<PointerEventData>| {
                if swipe.is_touching() {
                    finish();
                }
            })
            .on_touch_cancel(move |_: Event<TouchEventData>| {
                state.cancel_press();
                swipe.cancel();
            })
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::fill())
                    .overflow(Overflow::Clip)
                    // Hidden at rest: fully covered by the row. An empty rect
                    // keeps the row's index, or revealing remounts it.
                    .child(match action_panel {
                        Some(panel) => panel.into_element(),
                        None => rect().into_element(),
                    })
                    .child(shifted)
                    .maybe_child((self.flash_opacity > 0.01).then(|| {
                        let flash_bg = self.commit_flash.peek().1;
                        rect()
                            .position(
                                Position::new_absolute()
                                    .top(0.)
                                    .bottom(0.)
                                    .left(0.)
                                    .right(0.),
                            )
                            .width(Size::fill())
                            .height(Size::fill())
                            .layer(ROW_LAYER + 2)
                            .background(flash_bg)
                            .opacity(self.flash_opacity)
                    })),
            )
    }
}

/// A swipe panel's icon, growing in with the swipe's `progress` (0 to 1),
/// with its action's name below once `committed` (its space kept before, so
/// the icon doesn't jump).
fn swipe_action(
    icon: Bytes,
    name: &'static str,
    progress: f32,
    committed: bool,
    color: (u8, u8, u8),
) -> Element {
    let icon_size = if committed { 26. } else { 16. + 6. * progress };
    // As wide as the icon: the name hangs centred under it without widening
    // the column (the icon would sit off-centre in a narrow gap).
    rect()
        .width(Size::px(ICON_BOX))
        .height(Size::px(ICON_BOX + 4. + NAME_H))
        .child(
            rect()
                .center()
                .width(Size::px(ICON_BOX))
                .height(Size::px(ICON_BOX))
                .opacity(if committed { 1. } else { 0.3 + 0.7 * progress })
                .child(
                    SvgViewer::new(icon)
                        .width(Size::px(icon_size))
                        .height(Size::px(icon_size))
                        .color(color),
                ),
        )
        .child(
            rect()
                .position(
                    Position::new_absolute()
                        .top(ICON_BOX + 4.)
                        .left(-(NAME_W - ICON_BOX) / 2.),
                )
                .width(Size::px(NAME_W))
                .child(
                    label()
                        .width(Size::fill())
                        .text_align(TextAlign::Center)
                        .text(name)
                        .font_size(12.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(color)
                        .opacity(if committed { 1. } else { 0. }),
                ),
        )
        .into_element()
}

/// How far the row slides each way: not at all toward a side that does
/// nothing. Read when the finger moves, not at render: a row drawn before the
/// settings changed (wide layouts show both) still swipes the new way.
fn bounds() -> SwipeBounds {
    let travel = |side| {
        if swipe_actions::get(side) == SwipeAction::Off {
            0.
        } else {
            MAX_TRAVEL
        }
    };
    SwipeBounds {
        max_left: travel(Side::Left),
        max_right: travel(Side::Right),
        commit: COMMIT,
    }
}

/// A side's action for this row: what its panel shows and what releasing
/// past the commit point does.
#[derive(Clone)]
struct RowAction {
    icon: Bytes,
    name: &'static str,
    bg: (u8, u8, u8),
    fg: (u8, u8, u8),
    run: Rc<dyn Fn()>,
}

/// `action` for the row `s` (toggles name the state they lead to); `None`
/// when that side does nothing.
fn resolve(action: SwipeAction, s: &RoomSummary, c: AppColors) -> Option<RowAction> {
    use crate::utils::room_mailbox;
    use freya_icons::lucide;
    let id = s.room_id.clone();
    let room = |a: RoomAction| -> Rc<dyn Fn()> {
        let id = id.clone();
        Rc::new(move || room_actions::run(id.clone(), a))
    };
    let accent = (c.primary, c.on_primary);
    let tinted = (c.primary_container, c.on_primary_container);
    let neutral = (c.surface_container_high, c.on_surface);
    let (icon, name, (bg, fg), run): (_, _, _, Rc<dyn Fn()>) = match action {
        SwipeAction::Off => return None,
        SwipeAction::Recontact => (
            lucide::user_check(),
            if room_mailbox::is_recontact(&s.room_id) {
                "Done"
            } else {
                "Recontact"
            },
            accent,
            Rc::new(move || room_mailbox::spawn_toggle_recontact(id.clone())),
        ),
        SwipeAction::Archive => (
            lucide::archive(),
            "Archive",
            neutral,
            Rc::new(move || room_mailbox::spawn_archive(id.clone())),
        ),
        SwipeAction::ReadUnread if s.is_unread() => (
            lucide::mail_open(),
            "Mark read",
            tinted,
            room(RoomAction::MarkRead),
        ),
        SwipeAction::ReadUnread => (
            lucide::mail(),
            "Mark unread",
            tinted,
            room(RoomAction::MarkUnread),
        ),
        SwipeAction::Favourite if s.is_favourite => (
            lucide::star_off(),
            "Unfavourite",
            tinted,
            room(RoomAction::Favourite(false)),
        ),
        SwipeAction::Favourite => (
            lucide::star(),
            "Favourite",
            tinted,
            room(RoomAction::Favourite(true)),
        ),
        SwipeAction::LowPriority if s.is_low_priority => (
            lucide::arrow_up_to_line(),
            "Move up",
            neutral,
            room(RoomAction::LowPriority(false)),
        ),
        SwipeAction::LowPriority => (
            lucide::arrow_down_to_line(),
            "Low priority",
            neutral,
            room(RoomAction::LowPriority(true)),
        ),
        SwipeAction::Mute if s.is_muted => (
            lucide::bell(),
            "Unmute",
            neutral,
            room(RoomAction::Mute(false)),
        ),
        SwipeAction::Mute => (
            lucide::bell_off(),
            "Mute",
            neutral,
            room(RoomAction::Mute(true)),
        ),
    };
    Some(RowAction {
        icon,
        name,
        bg,
        fg,
        run,
    })
}
