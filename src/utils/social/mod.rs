//! Social media on Matrix (MSC4501): profile rooms (one owner, followers
//! join them) and group rooms, whose messages are posts shown in a feed.
//! Rooms of these types are kept out of the chat list.

pub mod feed;
pub mod follow;
pub mod post;
pub mod profile;
pub mod repost;

use matrix_sdk::Room;

/// Identifiers, unstable (sent while the proposal is open) and stable
/// (accepted when reading).
pub mod ids {
    pub const PROFILE: &str = "org.matrix.msc4501.social.profile";
    pub const GROUP: &str = "org.matrix.msc4501.social.group";
    pub const POST: &str = "org.matrix.msc4501.social.post";
    pub const RELATES_TO: &str = "org.matrix.msc4501.social.relates_to";
    pub const REPOST: &str = "org.matrix.msc4501.social.repost";
    pub const REPLY: &str = "org.matrix.msc4501.social.reply";
    pub const PROFILE_ROOM: &str = "org.matrix.msc4501.social.profile_room";
    pub const PROFILE_USER_ID: &str = "org.matrix.msc4501.social.profile_user_id";
    pub const BODY: &str = "org.matrix.msc4501.social.body";
    pub const FORMATTED_BODY: &str = "org.matrix.msc4501.social.formatted_body";

    pub mod stable {
        pub const PROFILE: &str = "m.social.profile";
        pub const GROUP: &str = "m.social.group";
        pub const POST: &str = "m.social.post";
        pub const RELATES_TO: &str = "m.social.relates_to";
        pub const REPOST: &str = "m.social.repost";
        pub const REPLY: &str = "m.social.reply";
        pub const PROFILE_ROOM: &str = "m.social.profile_room";
        pub const PROFILE_USER_ID: &str = "m.social.profile_user_id";
        pub const BODY: &str = "m.social.body";
        pub const FORMATTED_BODY: &str = "m.social.formatted_body";
    }

    /// A profile's cover (MSC4221 room banners), unstable and stable.
    pub const BANNER: &str = "page.codeberg.everypizza.room.banner";
    pub const BANNER_STABLE: &str = "m.room.banner";

    /// A like is a 👍 reaction; a repost also sends a 🔁 one.
    pub const LIKE: &str = "👍";
    pub const REPOST_REACTION: &str = "🔁";
}

/// What kind of social room a room is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocialKind {
    /// One person's profile: following it means joining it.
    Profile,
    /// A shared page with no single owner.
    Group,
}

impl SocialKind {
    /// From a room's `m.room.create` type.
    pub fn from_room_type(room_type: &str) -> Option<Self> {
        match room_type {
            ids::PROFILE | ids::stable::PROFILE => Some(Self::Profile),
            ids::GROUP | ids::stable::GROUP => Some(Self::Group),
            _ => None,
        }
    }

    pub fn of(room: &Room) -> Option<Self> {
        Self::from_room_type(room.room_type()?.as_str())
    }

    /// "N followers" (a profile's owner isn't one) or "N members", from the
    /// room's joined members.
    pub fn count_label(self, members: u64) -> String {
        match self {
            Self::Profile => match members.saturating_sub(1) {
                1 => "1 follower".to_string(),
                n => format!("{n} followers"),
            },
            Self::Group => match members {
                1 => "1 member".to_string(),
                n => format!("{n} members"),
            },
        }
    }
}

/// Whether `room` is a social profile or group (not a chat).
pub fn is_social(room: &Room) -> bool {
    SocialKind::of(room).is_some()
}

/// Whether an event type is a post (MSC4501's own type, unstable or stable).
pub fn is_post_type(event_type: &str) -> bool {
    event_type == ids::POST || event_type == ids::stable::POST
}
