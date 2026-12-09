use freya::prelude::*;

use crate::ui::components::{Chip, TopAppBar, adaptive_sheet, empty_state, loading_state};
use crate::ui::pages::home::{Mailbox, RoomFilter, RoomList};
use crate::ui::pages::join_room::listed_row;
use crate::utils::directory::{self, Listed};
use crate::utils::{on_tokio, spaces, use_app_colors, use_watch};

/// One space's rooms (Android), narrowed by its sub-space chips.
#[derive(PartialEq)]
pub struct SpacePage {
    pub space_id: String,
}

impl Component for SpacePage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let spaces = use_watch(spaces::receiver());
        let mut sub: State<Option<String>> = use_state(|| None);
        // The space's rooms I'm not in, from the server's hierarchy.
        let mut unjoined = use_state(Vec::<Listed>::new);
        let mut browsing = use_state(|| false);
        // The back gesture closes the rooms sheet, not the page.
        crate::app::navigation::use_back_handler(move |back| {
            let open = *browsing.peek();
            if open && back == crate::app::navigation::Back::Handle {
                let mut browsing = browsing;
                browsing.set(false);
            }
            open
        });
        let joining = use_state(|| None::<String>);
        let notice = use_state(|| None::<Result<String, String>>);
        let space_id = self.space_id.clone();
        use_hook(move || {
            spawn(async move {
                if let Some(Ok(found)) =
                    on_tokio(async move { directory::space_children(&space_id).await }).await
                {
                    unjoined.set(found);
                }
            });
        });

        let space = spaces
            .read()
            .iter()
            .find(|s| s.room_id == self.space_id)
            .cloned();
        let Some(space) = space else {
            let content = if spaces.read().is_empty() {
                loading_state(None, c).into_element()
            } else {
                empty_state(
                    freya_icons::lucide::layers(),
                    "Space not found",
                    Some("You may have left it"),
                    c,
                )
                .into_element()
            };
            return rect()
                .vertical()
                .expanded()
                .content(Content::Flex)
                .background(c.surface)
                .child(TopAppBar::new("Space"))
                .child(content)
                .into_element();
        };

        let current = sub.read().clone();
        let chips = (!space.subspaces.is_empty()).then(|| {
            let mut chips = rect().horizontal().spacing(6.).child(Chip::new(
                "All",
                current.is_none(),
                move |_| sub.set(None),
            ));
            for s in &space.subspaces {
                let id = s.room_id.clone();
                chips = chips.child(Chip::new(
                    s.name.clone(),
                    current.as_deref() == Some(s.room_id.as_str()),
                    move |_| sub.set(Some(id.clone())),
                ));
            }
            rect()
                .width(Size::fill())
                .height(Size::px(48.))
                .main_align(Alignment::Center)
                .padding(Gaps::new(0., 16., 0., 16.))
                .child(
                    ScrollView::new()
                        .direction(Direction::Horizontal)
                        .show_scrollbar(false)
                        .width(Size::fill())
                        .height(Size::auto())
                        .child(chips),
                )
        });

        // An action, not a row over the list: it shows once the server
        // answered, and a row would push the list down then.
        let more = !unjoined.read().is_empty();
        let sheet = browsing.read().then(|| {
            let busy = joining.read().clone();
            let mut body: Vec<Element> = unjoined
                .read()
                .iter()
                .cloned()
                .map(|room| listed_row(room, busy.as_deref(), joining, notice, c))
                .collect();
            if let Some(n) = notice.read().clone() {
                let (text, color) = match n {
                    Ok(t) => (t, c.on_surface_variant),
                    Err(t) => (t, c.error),
                };
                body.insert(
                    0,
                    rect()
                        .width(Size::fill())
                        .padding(Gaps::new(0., 16., 8., 16.))
                        .child(
                            label()
                                .width(Size::fill())
                                .text(text)
                                .font_size(14.)
                                .color(color),
                        )
                        .into_element(),
                );
            }
            adaptive_sheet(
                c,
                Some("Rooms in this space"),
                move || browsing.set(false),
                body,
            )
        });

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(if more {
                TopAppBar::new(space.name.clone()).action(
                    freya_icons::lucide::compass(),
                    move || {
                        let mut browsing = browsing;
                        browsing.set(true)
                    },
                )
            } else {
                TopAppBar::new(space.name.clone())
            })
            .maybe_child(chips)
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(RoomList {
                        mailbox: Mailbox::Inbox,
                        filter: RoomFilter::All,
                        filter_bar: None,
                        scope: Some(space.scope(current.as_deref())),
                        position_key: format!(
                            "space/{}/{}",
                            self.space_id,
                            current.as_deref().unwrap_or("")
                        ),
                        trailing_space: 0.,
                    }),
            )
            .maybe_child(sheet)
            .into_element()
    }
}
