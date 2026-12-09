//! Who a note is shared with: the people's avatars and names (list rows),
//! and the bar under a note's app bar (shared with whom, or only me).

use freya::prelude::*;

use crate::ui::components::{Avatar, HoverableExt, StackedAvatar};
use crate::utils::avatars::AvatarSource;
use crate::utils::const_values::AppColors;
use crate::utils::id_color;
use crate::utils::notes::engine::{NotePerson, NoteSummary};
use crate::utils::use_app_colors;

/// "Alice", "Alice and Bob", "Alice, Bob and 2 others"; "3 people" while the
/// names aren't known.
pub(super) fn with_label(note: &NoteSummary) -> String {
    let names: Vec<&str> = note.with.iter().map(|p| p.name.as_str()).collect();
    let rest = (note.others as usize).saturating_sub(names.len().min(2));
    match names.as_slice() {
        [] if note.others == 1 => "1 person".to_string(),
        [] => format!("{} people", note.others),
        [a] if rest == 0 => a.to_string(),
        [a, b] if rest == 0 => format!("{a} and {b}"),
        [a] => format!("{a} and {rest} other{}", plural(rest)),
        [a, b, ..] => format!("{a}, {b} and {rest} other{}", plural(rest)),
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// The people's faces: one avatar, or the first two stacked.
/// `border`: the surface behind (the ring between stacked circles).
pub(super) fn people_avatar(
    note: &NoteSummary,
    size: f32,
    border: (u8, u8, u8),
    c: AppColors,
) -> Element {
    let person = |p: &NotePerson| {
        (
            p.name.clone(),
            id_color(&p.user_id),
            Some(AvatarSource::member(&note.room_id, &p.user_id)),
        )
    };
    match note.with.as_slice() {
        [a, b, ..] => {
            let (a, b) = (person(a), person(b));
            StackedAvatar {
                size,
                name1: a.0,
                color1: a.1,
                source1: a.2,
                name2: b.0,
                color2: b.1,
                source2: b.2,
                border_color: border,
            }
            .into_element()
        }
        [a] => {
            let a = person(a);
            Avatar {
                size,
                source: a.2,
                name: a.0,
                color: a.1,
            }
            .into_element()
        }
        // Names not synced yet: the generic people icon.
        [] => rect()
            .center()
            .width(Size::px(size))
            .height(Size::px(size))
            .corner_radius(size / 2.)
            .background(c.primary_container)
            .child(
                SvgViewer::new(freya_icons::lucide::users())
                    .color(c.on_primary_container)
                    .width(Size::px(size * 0.5))
                    .height(Size::px(size * 0.5)),
            )
            .into_element(),
    }
}

/// Under a note's app bar: who it is shared with (and who hasn't joined
/// yet), or that only I can see it; a button to add people either way.
#[derive(PartialEq)]
pub(super) struct SharingBar {
    /// `None` while the note isn't listed yet.
    pub note: Option<NoteSummary>,
    pub on_share: EventHandler<()>,
    /// A tap on who it is shared with: the note's settings (its people).
    pub on_open: EventHandler<()>,
}

impl Component for SharingBar {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let shared = self.note.as_ref().filter(|n| n.shared);

        let (leading, text, detail) = match shared {
            Some(note) => (
                people_avatar(note, 28., c.primary_container, c),
                format!("Shared with {}", with_label(note)),
                (note.invited > 0).then(|| {
                    if note.invited == 1 {
                        "1 invited, not joined yet".to_string()
                    } else {
                        format!("{} invited, not joined yet", note.invited)
                    }
                }),
            ),
            None => (
                icon(freya_icons::lucide::lock(), c.on_surface_variant).into_element(),
                "Only you can see this note".to_string(),
                None,
            ),
        };
        let on_share = self.on_share.clone();
        let on_open = self.on_open.clone();

        rect()
            .horizontal()
            .content(Content::Flex)
            .width(Size::fill())
            .padding(Gaps::new(8., 8., 8., 16.))
            .spacing(12.)
            .cross_align(Alignment::Center)
            .background(if shared.is_some() {
                c.primary_container
            } else {
                c.surface_container
            })
            .child(leading)
            .child(
                rect()
                    .vertical()
                    .width(Size::flex(1.))
                    .spacing(2.)
                    .on_press(move |_| on_open.call(()))
                    .child(
                        label()
                            .width(Size::fill())
                            .max_lines(1)
                            .text_overflow(TextOverflow::Ellipsis)
                            .text(text)
                            .font_size(14.)
                            .font_weight(FontWeight::MEDIUM)
                            .color(if shared.is_some() {
                                c.on_primary_container
                            } else {
                                c.on_surface_variant
                            }),
                    )
                    .maybe_child(detail.map(|detail| {
                        label()
                            .text(detail)
                            .font_size(12.)
                            .color(c.on_surface_muted)
                    })),
            )
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(6.)
                    .padding(Gaps::new_symmetric(8., 12.))
                    .corner_radius(16.)
                    .on_press(move |_| on_share.call(()))
                    .child(icon(freya_icons::lucide::user_plus(), c.primary))
                    .child(
                        label()
                            .text(if shared.is_some() { "Add" } else { "Share" })
                            .font_size(14.)
                            .font_weight(FontWeight::MEDIUM)
                            .color(c.primary),
                    )
                    .hoverable(Size::auto(), Size::auto(), 16.),
            )
    }
}

fn icon(svg: bytes::Bytes, color: (u8, u8, u8)) -> SvgViewer {
    SvgViewer::new(svg)
        .color(color)
        .width(Size::px(18.))
        .height(Size::px(18.))
}
