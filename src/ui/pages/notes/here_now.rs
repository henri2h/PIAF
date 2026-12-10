//! Who else has a note open (editing or reading): a name pill each, in the
//! colour of their caret, over the note's top right corner.

use freya::prelude::*;

use crate::utils::notes::engine::OpenNote;
use crate::utils::notes::presence::{self, Collaborator};
use crate::utils::{id_color, use_watch_tick};

#[derive(PartialEq)]
pub(super) struct HereNow {
    pub note: OpenNote,
}

impl Component for HereNow {
    fn render(&self) -> impl IntoElement {
        let changes = use_hook({
            let room_id = self.note.room.room_id().to_owned();
            move || presence::changes(&room_id)
        });
        let _ = use_watch_tick(&changes).read();

        // One pill per person, whatever their number of devices.
        let mut people: Vec<Collaborator> = Vec::new();
        for person in presence::cursors(self.note.room.room_id()) {
            if !people.iter().any(|p| p.user_id == person.user_id) {
                people.push(person);
            }
        }

        rect()
            .position(Position::new_absolute().top(8.).right(12.))
            .layer(1000)
            .horizontal()
            .spacing(4.)
            .children(people.into_iter().map(|person| {
                rect()
                    .key(&person.user_id)
                    .padding(Gaps::new(2., 8., 2., 8.))
                    .corner_radius(10.)
                    .background(id_color(&person.user_id))
                    .child(
                        label()
                            .text(person.name)
                            .font_size(12.)
                            .max_lines(1)
                            .color((255, 255, 255)),
                    )
                    .into_element()
            }))
    }
}
