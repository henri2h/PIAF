mod archived;
mod low_priority;
mod recontact;

pub use archived::ArchivedPage;
pub use low_priority::LowPriorityPage;
pub use recontact::RecontactPage;

use freya::prelude::*;

use crate::ui::components::TopAppBar;
use crate::ui::pages::home::{Mailbox, RoomFilter, RoomList};
use crate::utils::use_app_colors;

/// One mailbox's rooms, or its rooms passing `filter` (Android "More"
/// tab): app bar, then the room list without its filter bar.
#[derive(PartialEq)]
pub struct MailboxRooms {
    pub mailbox: Mailbox,
    pub filter: RoomFilter,
}

impl Component for MailboxRooms {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new(match self.filter {
                RoomFilter::All => self.mailbox.label(),
                _ => self.filter.label(),
            }))
            .child(
                rect()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(RoomList {
                        mailbox: self.mailbox,
                        filter: self.filter.clone(),
                        filter_bar: None,
                        scope: None,
                        position_key: format!("mailbox/{:?}/{:?}", self.mailbox, self.filter),
                        trailing_space: 0.,
                    }),
            )
    }
}
