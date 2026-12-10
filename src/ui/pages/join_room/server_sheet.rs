//! "Browse another server": a server name typed for the Join page's
//! directory. Mounted at the page's root (a sheet nested in a row would be
//! placed in that row, under the keyboard).

use freya::prelude::*;

use crate::app::navigation::{Back, use_back_handler};
use crate::ui::components::{TextBox, TextKind, adaptive_sheet, primary_button};
use crate::utils::directory;
use crate::utils::use_app_colors;

#[derive(PartialEq)]
pub(super) struct ServerSheet {
    /// Set to the server typed (`None` if it's mine).
    pub server: State<Option<String>>,
    /// Open; the sheet closes itself.
    pub typing: State<bool>,
}

impl Component for ServerSheet {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let (mut server, mut typing) = (self.server, self.typing);
        let typed = use_state(String::new);
        let mut invalid = use_state(|| false);
        // Re-rendered as the keyboard opens: the sheet then sits above it
        // (`bottom_sheet` reads the insets when built).
        let _keyboard = crate::utils::insets::use_insets().read().ime;
        // Its field goes with it: so does the keyboard.
        use_drop(crate::utils::ime::dismiss);
        // The back gesture closes the sheet, not the page.
        use_back_handler(move |back| {
            if back == Back::Handle {
                let mut typing = typing;
                typing.set(false);
            }
            true
        });

        let mut submit = move || {
            let text = typed.read().clone();
            match directory::parse_server(&text) {
                Some(name) => {
                    typing.set(false);
                    let mine = directory::my_server();
                    server.set((Some(&name) != mine.as_ref()).then_some(name));
                }
                None => invalid.set(true),
            }
        };

        adaptive_sheet(
            c,
            Some("Browse another server"),
            move || typing.set(false),
            [rect()
                .vertical()
                .width(Size::fill())
                .padding(Gaps::new(4., 16., 16., 16.))
                .spacing(12.)
                .child(
                    label()
                        .width(Size::fill())
                        .text("Its public rooms are listed, and joined over federation.")
                        .font_size(14.)
                        .color(c.on_surface_variant),
                )
                .child(TextBox {
                    value: typed,
                    placeholder: "Server, e.g. example.org",
                    kind: TextKind::Code,
                    auto_focus: true,
                    icon: Some(freya_icons::lucide::server()),
                    on_submit: Some(EventHandler::new(move |_: String| submit())),
                })
                // Always there, so the button doesn't move when it shows.
                .child(
                    label()
                        .width(Size::fill())
                        .height(Size::px(18.))
                        .text(if *invalid.read() {
                            "That isn't a server name"
                        } else {
                            ""
                        })
                        .font_size(13.)
                        .color(c.error),
                )
                .child(primary_button("Browse", false, submit, c))
                .into_element()],
        )
    }
}
