use freya::prelude::*;
use freya_router::prelude::Routable;

use super::layout::Layout;
use crate::ui::pages::{
    bookmarks::BookmarksPage,
    feed::{DiscoverPage, FeedPage},
    home::HomePage,
    join_room::{CreateSpacePage, JoinRoomPage},
    login::LoginPage,
    mailbox::{ArchivedPage, LowPriorityPage, RecontactPage},
    more::MorePage,
    new_chat::{NewChat, NewGroup, NewGroupConfig, PendingDm, PendingGroup},
    notes::{NotePage, NotesPage},
    profile::{CreateProfilePage, EditProfilePage, ProfilePage},
    reactions::ReactionsPage,
    room::RoomPage,
    room_invite::RoomInvite,
    room_media::RoomMediaPage,
    room_members::RoomMembers,
    room_search::RoomSearch,
    room_settings::{RoomEditPage, RoomSettings},
    search::SearchPage,
    settings::{
        Settings, SettingsAbout, SettingsAccount, SettingsAdvanced, SettingsAppearance,
        SettingsNotifications, SettingsPrivacy, SettingsProfile, SettingsSecurity,
    },
    spaces::{SpacePage, SpacesPage},
    thread::ThreadPage,
    welcome::WelcomePage,
};

#[derive(Routable, Clone, PartialEq)]
#[rustfmt::skip]
pub enum Route {
    #[layout(Layout)]
        #[route("/")]
        HomePage,
        #[route("/welcome")]
        WelcomePage,
        #[route("/login")]
        LoginPage,
        #[route("/settings")]
        Settings,
        #[route("/settings/profile")]
        SettingsProfile,
        #[route("/settings/security")]
        SettingsSecurity,
        #[route("/settings/notifications")]
        SettingsNotifications,
        #[route("/settings/appearance")]
        SettingsAppearance,
        #[route("/settings/account")]
        SettingsAccount,
        #[route("/settings/privacy")]
        SettingsPrivacy,
        #[route("/settings/about")]
        SettingsAbout,
        #[route("/settings/advanced")]
        SettingsAdvanced,
        #[route("/new-chat")]
        NewChat,
        #[route("/new-group")]
        NewGroup,
        #[route("/new-group/config")]
        NewGroupConfig,
        #[route("/join")]
        JoinRoomPage,
        #[route("/new-space")]
        CreateSpacePage,
        #[route("/pending-dm/:user_id")]
        PendingDm { user_id: String },
        #[route("/pending-group")]
        PendingGroup,
        #[route("/room/:room_id")]
        RoomPage { room_id: String },
        #[route("/room/:room_id/search")]
        RoomSearch { room_id: String },
        #[route("/room/:room_id/settings")]
        RoomSettings { room_id: String },
        #[route("/room/:room_id/edit")]
        RoomEditPage { room_id: String },
        #[route("/room/:room_id/media")]
        RoomMediaPage { room_id: String },
        #[route("/room/:room_id/members")]
        RoomMembers { room_id: String },
        #[route("/room/:room_id/invite")]
        RoomInvite { room_id: String },
        /// A thread of the room: its root and replies.
        #[route("/room/:room_id/thread/:thread_root")]
        ThreadPage { room_id: String, thread_root: String },
        #[route("/reactions")]
        ReactionsPage,
        #[route("/bookmarks")]
        BookmarksPage,
        /// Android "Feed" tab (desktop: the home bar's feed button).
        #[route("/feed")]
        FeedPage,
        /// A social profile or group (MSC4501).
        #[route("/profile/:room_id")]
        ProfilePage { room_id: String },
        #[route("/discover")]
        DiscoverPage,
        #[route("/new-profile")]
        CreateProfilePage,
        #[route("/profile/:room_id/edit")]
        EditProfilePage { room_id: String },
        /// Android "Notes" tab (desktop: the home bar's notes button) and a note.
        #[route("/notes")]
        NotesPage,
        #[route("/notes/:room_id")]
        NotePage { room_id: String },
        /// Android "Spaces" tab and a space's rooms.
        #[route("/spaces")]
        SpacesPage,
        #[route("/spaces/:space_id")]
        SpacePage { space_id: String },
        /// Android "More" tab and its mailbox pages.
        #[route("/more")]
        MorePage,
        #[route("/recontact")]
        RecontactPage,
        #[route("/archived")]
        ArchivedPage,
        #[route("/low-priority")]
        LowPriorityPage,
        /// Android search mode (desktop searches inline in the home bar).
        #[route("/search")]
        SearchPage,
}
