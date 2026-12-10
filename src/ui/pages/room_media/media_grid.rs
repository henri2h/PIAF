use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use freya::prelude::*;

use super::date_picker::DatePicker;
use super::fast_scroll::FastScroll;
use super::gallery_ctx::use_gallery_ctx;
use super::grid_cols::{self, Pinch};
use super::grid_layout::{
    anchor_key, date_at, offset_of_date, offset_of_key, short_date_label, total_height,
};
use super::media_thumb::MediaThumb;
use super::selection::Selection;
use super::use_room_media::{HistoryState, RoomMedia};
use super::{list_footer, use_auto_load};
use crate::utils::timeline_media::{MediaEntry, MediaKind};
use crate::utils::{format_date_label, use_app_colors};

const HEADER_H: f32 = 36.0;
const ROW_PAD: f32 = 2.0;
/// Rows rendered beyond the viewport, in pixels.
const OVERDRAW: f32 = 400.0;
const MIN_CELL: f32 = 140.0;
/// Height of the list footer (loader / load older).
const FOOTER_H: f32 = 60.0;

#[derive(Clone)]
pub(super) enum GridRow {
    DateHeader(String),
    Images(Vec<Arc<MediaEntry>>),
}

/// By identity: entries are immutable once extracted.
impl PartialEq for GridRow {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::DateHeader(a), Self::DateHeader(b)) => a == b,
            (Self::Images(a), Self::Images(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
            }
            _ => false,
        }
    }
}

pub(super) fn row_height(row: &GridRow, cell_size: f32) -> f32 {
    match row {
        GridRow::DateHeader(_) => HEADER_H,
        GridRow::Images(_) => cell_size + ROW_PAD,
    }
}

pub(super) fn cell_size(width: f32, cols: usize) -> f32 {
    if width > 0. {
        ((width - 8.) / cols as f32 - 2.).clamp(60., 600.)
    } else {
        120.
    }
}

pub(super) fn cols_for_width(width: f32) -> usize {
    ((width / MIN_CELL).floor() as usize).max(3)
}

/// Images grouped by day under a date header, `cols` per row.
pub(super) fn build_rows(images: &[Arc<MediaEntry>], cols: usize) -> Vec<GridRow> {
    let mut rows = Vec::new();
    let mut day: Vec<Arc<MediaEntry>> = Vec::new();
    let flush = |rows: &mut Vec<GridRow>, day: &mut Vec<Arc<MediaEntry>>| {
        rows.extend(day.chunks(cols).map(|c| GridRow::Images(c.to_vec())));
        day.clear();
    };
    for entry in images {
        if day.first().is_none_or(|d| d.date_key != entry.date_key) {
            flush(&mut rows, &mut day);
            rows.push(GridRow::DateHeader(entry.date_key.clone()));
        }
        day.push(entry.clone());
    }
    flush(&mut rows, &mut day);
    rows
}

/// Image grid with its own scrolling, so a scroll only re-renders the grid.
#[derive(PartialEq)]
pub(super) struct MediaGrid {
    pub media: RoomMedia,
    pub selected_key: State<Option<String>>,
    /// Owned by the page so the position survives the viewer.
    pub scroll: ScrollController,
}

impl Component for MediaGrid {
    fn render(&self) -> impl IntoElement {
        let _timer = crate::logging::RenderTimer::new("MediaGrid");
        let c = use_app_colors();
        let ctx = use_gallery_ctx();
        let media = self.media;
        let selected_key = self.selected_key;
        let scroll = self.scroll;
        let mut viewport = use_state(|| Size2D::new(0., 0.));
        let pref = use_state(grid_cols::pref);
        let mut pinch = use_state(Pinch::default);
        let mut scrolling = use_state(|| false);
        let mut scroll_gen = use_state(|| 0u64);
        // Ctrl + wheel arrives in bursts: one step per interval.
        let last_wheel_step = use_hook(|| Rc::new(Cell::new(None::<Instant>)));
        let first_run = use_hook(|| Rc::new(Cell::new(true)));

        let cols = use_memo(move || {
            let width = viewport.read().width;
            match *pref.read() {
                Some(p) => grid_cols::clamp_cols(width, p),
                None => cols_for_width(width),
            }
        });
        let rows: Memo<Rc<Vec<GridRow>>> = use_memo(move || {
            let images = ctx.visible(MediaKind::Image);
            Rc::new(build_rows(&images, *cols.read()))
        });
        use_auto_load(media, MediaKind::Image, scroll, viewport, move || {
            let cell = cell_size(viewport.read().width, *cols.read());
            total_height(&rows.read(), cell)
        });

        // The bubble shows while the grid moves, and a moment after.
        use_side_effect(move || {
            let _ = Into::<(f64, f64)>::into(scroll);
            if first_run.replace(false) {
                return;
            }
            let this = *scroll_gen.peek() + 1;
            scroll_gen.set(this);
            if !*scrolling.peek() {
                scrolling.set(true);
            }
            spawn(async move {
                loop {
                    timer(Duration::from_millis(700)).await;
                    if *scroll_gen.peek() != this {
                        return;
                    }
                    if scroll.is_animating() || scroll.is_dragging() {
                        continue;
                    }
                    scrolling.set(false);
                    return;
                }
            });
        });

        // One column step, keeping the row at the top of the viewport in view.
        let change_cols = move |zoom_in: bool| {
            let width = viewport.peek().width;
            let old = *cols.peek();
            let new = grid_cols::step_cols(width, old, zoom_in);
            if new == old {
                return;
            }
            let anchor = anchor_key(&rows.peek(), cell_size(width, old), rendered_scroll(scroll));
            grid_cols::set_pref(new);
            let mut pref = pref;
            pref.set(Some(new));
            let new_rows = build_rows(&ctx.visible(MediaKind::Image), new);
            let target = anchor.and_then(|k| offset_of_key(&new_rows, cell_size(width, new), &k));
            if let Some(y) = target {
                let mut scroll = scroll;
                scroll.stop();
                scroll.scroll_to_y(f64::from(y));
            }
        };
        let wheel = EventHandler::new(move |e: Event<WheelEventData>| {
            if !*ctx.ctrl.peek() {
                return;
            }
            e.stop_propagation();
            let now = Instant::now();
            if last_wheel_step
                .get()
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(150))
            {
                return;
            }
            if e.delta_y != 0. {
                last_wheel_step.set(Some(now));
                // Wheel up: bigger cells.
                change_cols(e.delta_y > 0.);
            }
        });
        let pinching = ctx.pinching;
        let sync_pinching = move |pinch: State<Pinch>| {
            let mut pinching = pinching;
            if pinch.peek().is_pinching() {
                if !*pinching.peek() {
                    pinching.set(true);
                }
            } else if pinch.peek().is_empty() && *pinching.peek() {
                // The lift that ends a pinch must not count as a tap.
                spawn(async move {
                    timer(Duration::from_millis(200)).await;
                    if pinch.peek().is_empty() {
                        pinching.set(false);
                    }
                });
            }
        };

        let width = viewport.read().width;
        let cols = *cols.read();
        let cell_size = cell_size(width, cols);
        let rows = rows.read().clone();
        let selection = ctx.selection.read().clone();

        let scrolled = rendered_scroll(scroll);
        let top = (scrolled - OVERDRAW).max(0.);
        let bottom = scrolled + viewport.read().height + OVERDRAW;
        let mut offset = 0.;
        let (mut top_spacer, mut bottom_spacer) = (0., 0.);
        let mut visible = Vec::new();
        for row in rows.iter() {
            let h = row_height(row, cell_size);
            if offset + h <= top {
                top_spacer += h;
            } else if offset >= bottom {
                bottom_spacer += h;
            } else {
                visible.push(
                    render_row(
                        row,
                        cell_size,
                        cols,
                        selected_key,
                        &selection,
                        c.on_surface_muted,
                        ctx.jump_open,
                    )
                    .on_wheel(wheel.clone())
                    .into_element(),
                );
            }
            offset += h;
        }

        let content_h = total_height(&rows, cell_size) + FOOTER_H;
        let scrollable = (content_h - viewport.read().height).max(1.);
        let date = date_at(&rows, cell_size, scrolled)
            .map(|d| short_date_label(&d))
            .unwrap_or_default();
        let fast_scroll = FastScroll {
            label: date,
            visible: *scrolling.read() && !rows.is_empty(),
            fraction: scrolled / scrollable,
            viewport_height: viewport.read().height,
            on_drag: EventHandler::new(move |fraction: f32| {
                let mut scroll = scroll;
                scroll.stop();
                scroll.scroll_to_y(f64::from(fraction * scrollable));
            }),
        };

        let picker = ctx.jump_open.read().then(|| {
            let jump_rows = rows.clone();
            let (close, pick_close) = (ctx.jump_open, ctx.jump_open);
            DatePicker {
                rows: rows.clone(),
                can_load_more: media.history(MediaKind::Image) != HistoryState::Start,
                on_pick: EventHandler::new(move |prefix: String| {
                    let mut pick_close = pick_close;
                    pick_close.set(false);
                    if let Some(y) = offset_of_date(&jump_rows, cell_size, &prefix) {
                        let mut scroll = scroll;
                        scroll.stop();
                        scroll.scroll_to_y(f64::from(y));
                    }
                }),
                on_load_more: EventHandler::new(move |_| media.load_more(MediaKind::Image)),
                on_close: EventHandler::new(move |_| {
                    let mut close = close;
                    close.set(false);
                }),
            }
            .into_element()
        });

        rect()
            .expanded()
            .on_sized(move |e: Event<SizedEventData>| {
                viewport.set_if_modified(e.area.size);
            })
            .on_touch_start(move |e: Event<TouchEventData>| {
                pinch.write().down(
                    e.finger_id,
                    (e.global_location.x as f32, e.global_location.y as f32),
                );
                sync_pinching(pinch);
            })
            // Captured: the list claims a dragging finger and stops its events.
            .on_capture_global_pointer_move(move |e: Event<PointerEventData>| {
                let PointerEventData::Touch(t) = &*e else {
                    return;
                };
                let at = (t.global_location.x as f32, t.global_location.y as f32);
                let step = pinch.write().moved(t.finger_id, at);
                if let Some(zoom_in) = step {
                    change_cols(zoom_in);
                }
            })
            .on_capture_global_pointer_up(move |e: Event<PointerEventData>| {
                if let PointerEventData::Touch(t) = &*e {
                    pinch.write().up(t.finger_id);
                    sync_pinching(pinch);
                }
            })
            .on_touch_cancel(move |_| {
                pinch.write().clear();
                sync_pinching(pinch);
            })
            .child(
                ScrollView::new_controlled(scroll)
                    .width(Size::fill())
                    .height(Size::fill())
                    .child(
                        rect()
                            .key("top-spacer")
                            .width(Size::fill())
                            .height(Size::px(top_spacer))
                            .on_wheel(wheel.clone()),
                    )
                    .children(visible)
                    .child(
                        rect()
                            .key("bottom-spacer")
                            .width(Size::fill())
                            .height(Size::px(bottom_spacer))
                            .on_wheel(wheel.clone()),
                    )
                    .child(list_footer(
                        c,
                        media,
                        MediaKind::Image,
                        rows.is_empty().then_some("No images"),
                    )),
            )
            .child(fast_scroll)
            .maybe_child(picker)
    }
}

/// How far the grid is scrolled as drawn, in px from the top. The controller
/// holds the scroll's *target*: a fling or smooth wheel scroll sets it at once
/// while the view animates towards it, so the window must follow the animated
/// position, or rows still on screen are dropped.
fn rendered_scroll(scroll: ScrollController) -> f32 {
    let (x, y) = Into::<(f64, f64)>::into(scroll);
    scroll.animated_position(ScrollPoint::new(x, y)).y as f32
}

fn render_row(
    row: &GridRow,
    cell_size: f32,
    cols: usize,
    selected_key: State<Option<String>>,
    selection: &Selection,
    header_color: (u8, u8, u8),
    jump_open: State<bool>,
) -> Rect {
    match row {
        GridRow::DateHeader(date_key) => {
            let mut jump_open = jump_open;
            rect()
                .key(format!("header-{date_key}"))
                .width(Size::fill())
                .height(Size::px(HEADER_H))
                .padding(Gaps::new(8., 12., 4., 12.))
                .on_press(move |_| jump_open.set(true))
                .child(
                    label()
                        .text(format_date_label(date_key))
                        .font_size(13.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(header_color),
                )
        }
        GridRow::Images(cells) => {
            let row_key = cells.first().map(|e| e.key.as_str()).unwrap_or_default();
            let selecting = !selection.is_empty();
            rect()
                .key(format!("row-{row_key}"))
                .horizontal()
                .width(Size::fill())
                .height(Size::px(cell_size + ROW_PAD))
                .content(Content::Flex)
                .spacing(2.)
                .padding(Gaps::new(1., 4., 1., 4.))
                .children(cells.iter().map(|entry| {
                    // Keyed wrapper: components can't take keys themselves.
                    rect()
                        .key(&entry.key)
                        .width(Size::flex(1.))
                        .child(MediaThumb {
                            entry: entry.clone(),
                            cell_size,
                            selected_key,
                            selected: selection.contains(&entry.key),
                            selecting,
                        })
                        .into_element()
                }))
                .children((cells.len()..cols).map(|_| rect().width(Size::flex(1.)).into_element()))
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{OwnedMxcUri, events::room::MediaSource};

    use std::cell::RefCell;
    use std::time::Duration;

    use freya_testing::prelude::*;

    use super::*;
    use crate::utils::timeline_media::MediaContent;

    thread_local! {
        /// (controller target, drawn position) per render.
        static SEEN: RefCell<Vec<(f32, f32)>> = const { RefCell::new(Vec::new()) };
    }

    /// A fling sets the controller's position to where it will end at once,
    /// while the view draws an animated position far behind: a window taken
    /// from the target drops rows still on screen.
    #[test]
    fn a_fling_runs_the_controller_ahead_of_the_drawn_position() {
        fn app() -> impl IntoElement {
            use_init_theme(light_theme);
            let scroll = use_scroll_controller(ScrollConfig::default);
            let (_, y) = Into::<(f64, f64)>::into(scroll);
            SEEN.with(|s| s.borrow_mut().push((y as f32, rendered_scroll(scroll))));
            ScrollView::new_controlled(scroll)
                .width(Size::fill())
                .height(Size::fill())
                .child(rect().width(Size::fill()).height(Size::px(20_000.)))
        }
        let (runtime, mut test) = {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let test = {
                let _guard = runtime.enter();
                let (mut test, _) = TestingRunner::new(
                    app,
                    Size2D::new(400., 800.),
                    |runner| runner.provide_root_context(|| TargetPlatform::Android),
                    1.0,
                );
                test.sync_and_update();
                test
            };
            (runtime, test)
        };
        let _guard = runtime.enter();
        test.press_touch((200., 700.));
        for i in 1..=6 {
            test.move_touch((200., 700. - 90. * i as f64));
        }
        test.release_touch((200., 160.));
        test.poll(Duration::from_millis(16), Duration::from_millis(100));
        let gap = SEEN.with(|s| {
            s.borrow()
                .iter()
                .map(|(target, drawn)| target - drawn)
                .fold(0f32, f32::max)
        });
        assert!(
            gap > OVERDRAW,
            "target ran ahead by {gap}px, less than the {OVERDRAW}px of overdraw"
        );
    }

    /// A window of rows taken from `rendered_scroll` must cover the viewport
    /// on every frame of a fling.
    #[test]
    fn a_fling_never_drops_rows_on_screen() {
        const ROW: f32 = 100.;
        const N: usize = 300;
        const MARK: f32 = 77.;
        fn app() -> impl IntoElement {
            use_init_theme(light_theme);
            let scroll = use_scroll_controller(ScrollConfig::default);
            let scrolled = rendered_scroll(scroll);
            let top = (scrolled - OVERDRAW).max(0.);
            let bottom = scrolled + 800. + OVERDRAW;
            let first = (top / ROW).floor() as usize;
            let last = ((bottom / ROW).ceil() as usize).min(N);
            ScrollView::new_controlled(scroll)
                .width(Size::fill())
                .height(Size::fill())
                .child(rect().key("top").height(Size::px(first as f32 * ROW)))
                .children((first..last).map(|i| {
                    rect()
                        .key(i)
                        .width(Size::px(MARK))
                        .height(Size::px(ROW))
                        .into_element()
                }))
                .child(
                    rect()
                        .key("bottom")
                        .height(Size::px((N - last) as f32 * ROW)),
                )
        }
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _guard = runtime.enter();
        let (mut test, _) = TestingRunner::new(
            app,
            Size2D::new(400., 800.),
            |runner| runner.provide_root_context(|| TargetPlatform::Android),
            1.0,
        );
        test.sync_and_update();
        let mut worst = 0f32;
        let mut check = |test: &TestingRunner| {
            let rows = test.find_many(|node, element| {
                let area = Rect::try_downcast(element).map(|_| node.layout().area)?;
                (area.width() == MARK).then_some(area)
            });
            let min = rows.iter().map(|a| a.min_y()).fold(f32::MAX, f32::min);
            let max = rows.iter().map(|a| a.max_y()).fold(f32::MIN, f32::max);
            worst = worst.max(min).max(800. - max);
        };
        for round in 0..4 {
            test.press_touch((200., 700.));
            for i in 1..=6 {
                test.move_touch((200., 700. - 90. * i as f64));
                test.sync_and_update();
                check(&test);
            }
            test.release_touch((200., 160.));
            for _ in 0..(if round == 3 { 120 } else { 12 }) {
                test.poll_n(Duration::from_millis(16), 1);
                test.sync_and_update();
                check(&test);
            }
        }
        assert!(worst <= 0., "a gap of {worst}px opened in the viewport");
    }

    fn image(key: &str, date_key: &str) -> Arc<MediaEntry> {
        Arc::new(MediaEntry {
            key: key.to_string(),
            event_id: Some(key.to_string()),
            sender_id: "@alice:example.org".to_string(),
            sender_name: "Alice".to_string(),
            timestamp: "10:00".to_string(),
            date_key: date_key.to_string(),
            content: MediaContent::Image {
                source: MediaSource::Plain(OwnedMxcUri::from("mxc://example.org/test")),
                caption: None,
                blurhash: None,
                thumbnail_source: None,
            },
        })
    }

    fn sizes(rows: &[GridRow]) -> Vec<Option<usize>> {
        rows.iter()
            .map(|r| match r {
                GridRow::DateHeader(_) => None,
                GridRow::Images(c) => Some(c.len()),
            })
            .collect()
    }

    #[test]
    fn cols_have_a_minimum_and_scale_with_width() {
        assert_eq!(cols_for_width(0.0), 3);
        assert_eq!(cols_for_width(419.9), 3);
        assert_eq!(cols_for_width(560.0), 4);
        assert_eq!(cols_for_width(700.0), 5);
    }

    #[test]
    fn row_heights() {
        assert_eq!(
            row_height(&GridRow::DateHeader("d".into()), 100.0),
            HEADER_H
        );
        assert_eq!(row_height(&GridRow::Images(vec![]), 100.0), 100.0 + ROW_PAD);
    }

    #[test]
    fn empty_input_has_no_rows() {
        assert!(build_rows(&[], 3).is_empty());
    }

    #[test]
    fn overflow_splits_rows() {
        let items: Vec<_> = (1..=4).map(|i| image(&format!("e{i}"), "d1")).collect();
        assert_eq!(sizes(&build_rows(&items, 3)), vec![None, Some(3), Some(1)]);
    }

    #[test]
    fn each_day_gets_a_header_and_flushes_its_partial_row() {
        let items = vec![image("a", "d2"), image("b", "d2"), image("c", "d1")];
        let rows = build_rows(&items, 3);
        assert_eq!(sizes(&rows), vec![None, Some(2), None, Some(1)]);
        assert!(matches!(&rows[0], GridRow::DateHeader(d) if d == "d2"));
        assert!(matches!(&rows[2], GridRow::DateHeader(d) if d == "d1"));
    }

    #[test]
    fn order_is_preserved_within_a_row() {
        let rows = build_rows(&[image("first", "d"), image("second", "d")], 3);
        let GridRow::Images(cells) = &rows[1] else {
            panic!("expected Images row");
        };
        assert_eq!(cells[0].key, "first");
        assert_eq!(cells[1].key, "second");
    }
}
