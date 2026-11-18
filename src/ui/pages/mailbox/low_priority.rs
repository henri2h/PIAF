use freya::prelude::*;

use super::MailboxRooms;
use crate::ui::pages::home::{Mailbox, RoomFilter};

/// Inbox rooms tagged low priority.
#[derive(PartialEq)]
pub struct LowPriorityPage;

impl Component for LowPriorityPage {
    fn render(&self) -> impl IntoElement {
        MailboxRooms {
            mailbox: Mailbox::Inbox,
            filter: RoomFilter::LowPriority,
        }
    }
}
