//! What swiping a chat row does on Android, per side (Settings › Appearance):
//! right reveals the row's left edge, left its right edge.

use crate::utils::prefs::ChoicePref;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwipeAction {
    Off,
    Recontact,
    Archive,
    ReadUnread,
    Favourite,
    LowPriority,
    Mute,
}

impl SwipeAction {
    /// In the order the settings list them.
    pub const ALL: [Self; 7] = [
        Self::Recontact,
        Self::Archive,
        Self::ReadUnread,
        Self::Favourite,
        Self::LowPriority,
        Self::Mute,
        Self::Off,
    ];

    /// The word saved in the preference file.
    fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Recontact => "recontact",
            Self::Archive => "archive",
            Self::ReadUnread => "read",
            Self::Favourite => "favourite",
            Self::LowPriority => "low_priority",
            Self::Mute => "mute",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    /// Its name in the settings.
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Nothing",
            Self::Recontact => "Recontact",
            Self::Archive => "Archive",
            Self::ReadUnread => "Mark as read / unread",
            Self::Favourite => "Favourite",
            Self::LowPriority => "Low priority",
            Self::Mute => "Mute / unmute",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The finger moves right.
    Right,
    Left,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Self::Right => "Swipe right",
            Self::Left => "Swipe left",
        }
    }

    fn pref(self) -> &'static ChoicePref {
        match self {
            Self::Right => &SWIPE_RIGHT,
            Self::Left => &SWIPE_LEFT,
        }
    }

    fn default(self) -> SwipeAction {
        match self {
            Self::Right => SwipeAction::Recontact,
            Self::Left => SwipeAction::Archive,
        }
    }
}

static SWIPE_RIGHT: ChoicePref = ChoicePref::new("swipe_right_pref", "recontact");
static SWIPE_LEFT: ChoicePref = ChoicePref::new("swipe_left_pref", "archive");

/// The action on `side` (its default if the saved word is unknown).
pub fn get(side: Side) -> SwipeAction {
    SwipeAction::from_id(&side.pref().get()).unwrap_or(side.default())
}

pub fn set(side: Side, action: SwipeAction) {
    side.pref().set(action.id());
}
