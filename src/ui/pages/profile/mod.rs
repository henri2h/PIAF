//! A profile or group (MSC4501): who it is, its followers, its posts. Mine
//! also lists follow requests and has the composer to post; a group's
//! members post too. Not followed yet: a preview with Follow. Creating and
//! editing mine have their own pages.

mod create;
mod edit;
mod follow_requests;
mod form;
mod header;
mod preview;
mod privacy_badge;
mod view;

pub use create::CreateProfilePage;
pub use edit::EditProfilePage;

use freya::prelude::*;

use preview::ProfilePreview;
use view::ProfileView;

#[derive(PartialEq)]
pub struct ProfilePage {
    pub room_id: String,
}

impl Component for ProfilePage {
    fn render(&self) -> impl IntoElement {
        // Not followed yet: a preview with Follow; followed, the profile.
        let followed = use_state(|| false);
        let joined = *followed.read()
            || crate::utils::matrix::get_room(&self.room_id)
                .is_some_and(|r| r.state() == matrix_sdk::RoomState::Joined);
        // Keyed: a profile → profile navigation must not keep the previous
        // one's timeline, nor following swap the preview's hooks for the view's.
        let key = format!("{}-{joined}", self.room_id);
        rect().key(&key).expanded().child(if joined {
            ProfileView {
                room_id: self.room_id.clone(),
            }
            .into_element()
        } else {
            ProfilePreview {
                room_id: self.room_id.clone(),
                followed,
            }
            .into_element()
        })
    }
}
