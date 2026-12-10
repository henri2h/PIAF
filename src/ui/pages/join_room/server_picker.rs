//! Which server's directory the Join page lists: mine, matrix.org, servers
//! browsed before (chips), or one typed in `ServerSheet`. Another server's rooms are
//! read over federation and joined through it.

use freya::prelude::*;

use crate::ui::components::Chip;
use crate::utils::directory;

/// Offered without having been browsed: the largest public server.
const SUGGESTED: &str = "matrix.org";

#[derive(PartialEq)]
pub(super) struct ServerPicker {
    /// The directory listed: `None` for mine.
    pub server: State<Option<String>>,
    /// The "Other server" sheet is open (`ServerSheet`, at the page's root).
    pub typing: State<bool>,
}

impl Component for ServerPicker {
    fn render(&self) -> impl IntoElement {
        let mut server = self.server;
        let mut typing = self.typing;
        let selected = server.read().clone();
        // Re-read each render: a server browsed is remembered after it loads.
        let recent = directory::recent_servers();

        let mine = directory::my_server();
        let mut others: Vec<String> = recent;
        if !others.iter().any(|s| s == SUGGESTED) {
            others.push(SUGGESTED.to_string());
        }
        // A server typed but not loaded yet (or failing) still shows, selected.
        if let Some(s) = &selected
            && !others.contains(s)
        {
            others.insert(0, s.clone());
        }
        others.retain(|s| Some(s) != mine.as_ref());

        let chip = |text: String, is_selected: bool, value: Option<String>| {
            Chip::new(text, is_selected, move |_| server.set(value.clone())).into_element()
        };
        let mut chips = vec![chip(
            mine.clone().unwrap_or_else(|| "My server".into()),
            selected.is_none(),
            None,
        )];
        chips.extend(
            others
                .into_iter()
                .map(|s| chip(s.clone(), selected.as_ref() == Some(&s), Some(s))),
        );
        chips.push(
            Chip::new("Other server…", false, move |_| typing.set(true))
                .icon(freya_icons::lucide::plus())
                .into_element(),
        );

        ScrollView::new()
            .direction(Direction::Horizontal)
            .width(Size::fill())
            .height(Size::auto())
            .show_scrollbar(false)
            .child(
                rect()
                    .horizontal()
                    .padding(Gaps::new(0., 16., 8., 16.))
                    .spacing(8.)
                    .children(chips),
            )
    }
}
