# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

```bash
cargo run          # Run the app (debug)
cargo build        # Build (debug)
cargo build --release
cargo check        # Fast type-check without linking (use this to verify edits)
just -f AndroidApp/Justfile check  # Verify Android build via cargo-ndk (always run after editing src/app/, src/android/ or cfg(android) code)
cargo test                  # Run all unit tests
cargo test <name>           # Run tests whose name contains <name>
```

Freya's scroll offsets are `f64`, positive from the start (0 = top); layout values (`on_sized` areas) stay `f32`: convert where they meet the `ScrollController`.

The project optimizes dependency crates at `opt-level = 1` in dev builds (`Cargo.toml [profile.dev.package."*"]`, line-table debug info only), so incremental rebuilds are fast. Android debug APKs (`just build`) use the `android-dev` profile: dependencies optimised, the piaf crate at `opt-level = 0` (an edit rebuilds in ~5s), arm64 only. `just -f AndroidApp/Justfile sweep` (by hand, `cargo install cargo-sweep`) drops artifacts of uninstalled toolchains and caps `target/` at 30 GB; never run it after each build (it deletes the oldest-by-mtime files, i.e. the dependencies just used, so the next build recompiles everything). Cargo never deletes build files of configurations it stops using (~1 GB per piaf configuration).

## Architecture

**PIAF** is a Matrix messaging client built with the [Freya](https://freyaui.dev) Rust GUI framework and `matrix-sdk` 0.19 (needs Rust ≥ 1.96; TLS via its `rustls-aws-lc-rs` feature, required with `default-features = false`). On Android, certificates are checked by `rustls-platform-verifier` against the system trust store: `android_main` initializes it (`init_tls_verifier`, jni 0.22 as `jni22`), and so does `nativeInitForPush` (a process started for a push never runs `android_main`), and Gradle pulls its Kotlin component (`org.rustls:rustls-platform-verifier`, from the GitHub Maven repo in `settings.gradle.kts`) at the version of `rustls-platform-verifier-android` in `Cargo.lock` (read by `app/build.gradle.kts`). Without the init every HTTPS request panics (`Expect rustls-platform-verifier to be initialized`); with a component older than 0.2.0, Let's Encrypt certificates (no OCSP URL) fail as `Revoked` (its manifest allows the CA revocation lists over HTTP). matrix-sdk's HTTP client is our own (`android/tls.rs`, set in `matrix::with_http_client`): host name checked by rustls, chain by Android's default trust manager (`TlsVerifier.kt`, the app's `network_security_config.xml`: system + user CAs), without online revocation checks (see SECURITY.md). rustls-platform-verifier only backs matrix-sdk's default client, the fallback. The JNI check runs in `block_in_place`: a blocking check on a tokio worker otherwise stalls every task queued on it.

**Freya** comes from the fork `henri2h/freya` (git, `Cargo.toml`); locally `.cargo/config.toml` (not committed) patches every Freya crate to the checkout at `/home/user/dev/rust/freya`. Changes to Freya itself go there.

### Crate layout

`src/main.rs` only calls `piaf::run_desktop()`; everything lives in the lib (`src/lib.rs`). Android enters via `android_main` in `src/android/mod.rs` (JNI push exports in `src/android/jni_push.rs`).

- `src/app/routes.rs` — `Route`
- `src/app/layout/{desktop,android}.rs` — `Layout` per platform
- `src/app/active_room_panel.rs` — wide-mode right panel
- `src/app/navigation.rs` — navigation helpers
- `src/app/state.rs` — global singletons + `init()`
- `src/app/theme.rs` — `effective_theme`
- `src/app/page_transition.rs` — Android: incoming page slides/fades in around the `Outlet` (direction from path depth)

### Routing & Layout (`src/app/`)

`Route` is a `Routable` enum covering all screens. The `Layout` component measures window width and decides how many panels to show:

- `< 800px`: single panel (standard `Outlet`)
- `≥ 800px`: two panels — `HomePage` (400px fixed) + `ActiveRoomPanel` (flex)
- `≥ 1200px`: three panels — room list + room + settings

Navigation uses `RouterContext::get().push(Route::...)`. In wide mode, the right panel is driven by `ACTIVE_ROOM_TX`/`ACTIVE_ROOM_RX` (watch channel) rather than router navigation.

**Always navigate rooms via the shared helper** `navigate_to_room(room_id)` (and `navigate_to_room_at_event`) in `src/app/navigation.rs` — it handles both wide-mode (`ACTIVE_ROOM_TX`) and narrow-mode (router push) correctly. Open a DM with `open_dm(UserInfo)` (existing room, else the pending-DM page; never create rooms on a tap). Back buttons use `go_back_or_home`, never a push of the parent route (that grows the history). Other taps that navigate use `navigation::push(route)`: all of these play the navigation haptic. Raw `RouterContext::get().push` only for programmatic redirects (session restore, after login / leaving a room). Overlays that should close on the system back gesture (instead of the page under them going back) register `navigation::use_back_handler(|back: Back| -> bool)`: return whether it takes the gesture, and act only for `Back::Handle` (`Back::Check` asks without acting, for the back preview); both layouts call `handle_back()` before the router.

Predictive back (Android 13+, `enableOnBackInvokedCallback="true"`): `MainActivity` registers an `OnBackAnimationCallback` (34+; progress also from the finger's travel, the system's can stay 0) and reports it over JNI (`nativeBackGesture`) to `navigation::set_back_gesture` → `BackGesture` on `back_gesture()`. While dragging, `PageTransition` shrinks the page (90%, rounded corners) if `back_leaves_page()`; the release runs the Android layout's back (`go_back`). Once the callback is registered (`navigation::BACK_CALLBACK`), the back key event the native window still receives is ignored, or back runs twice; below Android 13 back stays a key event. The test Fairphone (Android 16) sends progress only at the gesture's start, even with "Predictive back animations" on: no preview there, back works. `PageTransition` keeps the same wrappers whatever the gesture: changing the tree would remount the page. Injected `adb input` doesn't drive the system's back tracking (progress stays 0): try it with a finger.

### Global Singletons (`src/app/state.rs`, re-exported at crate root)

```rust
REQUESTER: OnceLock<Requester>                               // Send tasks to the background worker
SYNC_TX/RX: OnceLock<watch::...>                             // Fires when a sync changed the room list
ACTIVE_ROOM_TX/RX: OnceLock<watch::...>                      // Currently selected room (wide mode)
FOCUS_EVENT_TX/RX: OnceLock<watch::Option<(String, String)>> // (room_id, event_id) for scroll-to-event
WIDE_MODE: AtomicBool                                        // Current layout mode
```

`FOCUS_EVENT_TX/RX` passes a search-result target event to `RoomPage` across a navigation. Handled in `room/focus.rs`: `take_focus_event` runs once when a `RoomPage` mounts and **always clears** the channel (whether or not the room_id matches), so an aborted navigation can't leak a stale focus. `watch_focus_events` (installed by `TimelineView`) handles re-focus when the same room is already mounted (wide mode) and clears the channel after handling.

### Room page (`src/ui/pages/room/`)

`RoomPage` is a wrapper: rooms in `RoomState::Invited` render `InviteView` (inviter, Accept / Decline via `room.join()` / `room.leave()`), joined rooms render `RoomView`. Never build a timeline or composer for an invited room. For invites use `room.is_direct().await`, not `room.is_dm()` (unreliable before joining).

- `timeline_task.rs` — tokio side: builds the matrix timeline, applies diffs, runs `MsgAction`s (send / edit / reply take an `outgoing::Draft`: markdown → `formatted_body`, mentions → pills + `m.mentions`; `MarkRead`, `Typing`). Failed actions come back as `errors`, shown by a `Snackbar`. It fetches reply details the SDK marks `Unavailable`, and sends typing names as display names. UI talks to it through `TimelineHandle` (`paginate()`, `actions()`, `mark_read()`); dropping the handle stops the task.
- `use_room_timeline.rs` — hook returning `RoomTimeline { handle, state }`; `state` is a `Copy` bundle of `State`s (messages, loading, paginating, …). The smol receive loop must never hold the handle.
- `timeline_view.rs` — `TimelineView`: scroll view, rows, row height measuring, pagination triggers, read receipts (live timeline, at its end, app focused, no focus pending; `MarkRead` sends the read receipt and `m.fully_read`), `JumpToLatest` (`jump_to_latest.rs`). A live room opens at its read marker (`use_room_timeline::read_marker_focus`: the SDK's `ReadMarker` item, searched over a few pages when the room has unread messages but the first page holds none; a marker after the last message is not shown). Only it reads `messages`, so timeline updates don't re-render `RoomPage`. Scrolling to an event (`focus::focus_event`: a tapped reply, a search result) loads older pages until the event is found, then highlights its row.
- Positions in the timeline are measured from its end (`timeline_view/scroll_anchor.rs`; Freya's `ScrollController::distance_from_end` / `scroll_to_distance_from_end` / `content_added_at_end`): exact while history loads above. Focus jumps (`PendingFocus { key, pages_left, margin, flash }`) wait until the rows from the target to the end are measured. Rows arriving at the end while scrolled up (`TimelineRow::follow`) shift the scroll so the view keeps its messages. `timeline_view/date_pill.rs`: the day under the app bar while scrolling, and it remembers where a live room was left (reopened there during the same run, before the read marker). `timeline_view/return_button.rs`: back to where the user was after a jump.
- `message_row/` — `MessageRow` (bubble, avatar, platform extras) built from `content.rs` (per msgtype), `body.rs` (text: a formatted message's body is its markdown source, a plain one is escaped; rendered line by line since Freya's markdown joins lines; mentions from `utils/mentions.rs` become `MentionPill`s with the member's display name, through `MarkdownViewer::inline_element`); bare URLs become autolinks (`utils/links.rs`): underlined spans of the paragraph, a press on one opens it (Freya's markdown hit-tests them: an inline `Link` element got no width in a bubble sized to its text; Android opens through freya-android's `UrlOpener`, an `ACTION_VIEW` intent); a bridged pill whose name isn't in the plain body is matched by its puppet's number (`mentions::find_pill`, WhatsApp), `reply_quote.rs`, `reactions.rs`, `receipts.rs`, `meta.rs` (time, "edited", send state), `notices.rs` (day dividers, read marker, membership, deleted / undecryptable placeholders). Forwarded messages (bridges): found by the `<p data-mx-forwarded-notice>` of the HTML body (`timeline_media::forward_split`), never by its text; the row shows a small "Forwarded" line and the notice is dropped from the body, captions and file names.
- `message_actions.rs` — a message's menu (long press, right click, "more"): reaction row (the message's reactions, ours highlighted, then quick ones), Reply / Copy text / Edit / Bookmark / Details / Delete (confirmed). A bottom sheet on Android, a popup on desktop. The avatar's `UserPopupOverlay` follows the same rule.
- Polls (MSC3381, `org.matrix.msc3381.poll.*`): `message_row/poll.rs` draws a `MsgLikeKind::Poll` bubble from `utils/polls.rs` (`PollView`: counts, your choices, winners, `selection_after_tap`, `footer`; `new_poll` builds the start event). A tap on an answer sends `MsgAction::Vote` (all chosen answer ids; single choice replaces the vote). Results show once ended, or for a disclosed poll once you voted. The creator ends it from the message menu (`MsgAction::EndPoll`). Created from `composer/poll_form.rs` (`PollForm`, an `adaptive_sheet`: question, 2–20 answers as keyed `AnswerField`s over one `State<Vec<(id, text)>>`, several answers, results only at the end) opened from the Android attach sheet or the desktop poll button; sent as `MsgAction::SendPoll` through the timeline, so it lands in a thread on a thread's page. Form fields are `TextBox` (components: IME bridge on Android, `Input` on desktop). Room list previews show "📊 question" (`room_preview::poll_question`).
- `message_ops.rs` (copy / share / forward / pin, pure helpers tested), `forward_picker.rs` (room picker sheet), `pinned_banner.rs` (latest pinned message under the app bar, tap scrolls to it). Multi-select: `RoomUiCtx::selection` (event ids), rows wrapped by `selectable()` in `message_row/mod.rs`, the app bar becomes a selection bar (`room_app_bar.rs` `RoomAppBar`, which also shows the members / typing subtitle); the back gesture leaves selection first. `RoomUiCtx::notice` is the non-error snackbar.
- Composer on Android: the soft keyboard types into an invisible `ImeInputView` (`AndroidApp/.../ImeInput.kt`, an `InputConnection`: suggestions, accents, swipe typing); commits / compositions / deletes reach the composer (`composer/ime.rs`, `use_composer_ime`) through `android/ime.rs` → `utils/ime.rs` (no-op on desktop), applied by `utils/ime_edit.rs` (shared with the search field). `ime::show(text, cursor, ImeKind)`: `Composer` (multiline) or `Search` (one line, the action key arrives as `ImeEvent::Action`). `ImeInputView` is focusable only between show and hide, or it steals the keyboard from every other text field. The composer shows/hides it on focus and re-syncs it (`ime::sync`) when its text changes elsewhere. Fields typed through the bridge are marked `.a11y_app_keyboard()` (Freya's own show would race ours; Freya still hides the keyboard once no text field is focused) and call `ime::reshow()` when tapped while focused (Android may have hidden the keyboard). Touch editing (long press selects the word under the finger, dragging extends the selection; Cut / Copy / Paste / Select all bar) comes from Freya's `touch_edit` (`use_touch_edit`, `place_cursor`, `EditMenu`), shared with `SearchField` and built into Freya's `Input`. Fields on `UseEditable` (composer, note editor, `SearchField`) take their key-up, pointer-up and edit menu from `components::text_editing`. The Android text clipboard is installed by `freya-android`; `utils/clipboard.rs` only reads desktop clipboard images.
- Composer (`composer/`): one filled pill (`@` suggestions and the reply / edit card on top, attach icon + text below, placeholder kept while focused and empty), and a round send button that fades in only with something to send. Desktop Ctrl+V with an image, or a copied image file, on the clipboard stages it for sending instead of pasting text (`utils/clipboard.rs::read_image`). `@` autocomplete (`mentions.rs`) inserts `@Name` and remembers the member for the `Draft`; Tab / Enter take the first suggestion. Typing notices while there is text. Reply / edit state is `RoomUiCtx::{reply_to, editing}` (`ReplyTo`, `Editing`); `RoomUiCtx::reply` starts a reply. Attach: desktop opens the file dialog; Android a sheet (Photos & videos / Camera / File) → `media::pick_attachment(AttachSource)` → `android/attachments.rs` ↔ `AttachmentPicker.kt` (photo picker, `ACTION_IMAGE_CAPTURE` into the FileProvider cache, `ACTION_OPEN_DOCUMENT`; ≤ 100 MB) → `media::send_attachment`.
- Attachments go through a preview sheet before sending (`composer/preview.rs`: image or file card, caption, Cancel / Send; desktop Ctrl+V images too); `media::send_attachment(room, name, mime, bytes, caption, info)`. Voice messages (Android): hold the mic (empty composer) to record (`composer/voice.rs`, `android/audio.rs` ↔ `AudioRecorder.kt`), slide left cancels, < 700 ms sends nothing; sent as `m.audio` with the MSC3245 voice marker and MSC1767 waveform (`media::send_voice`). `message_row/audio_message.rs` plays audio inline (`AudioPlayer.kt`, one clip at a time, waveform bars, tap to seek); desktop opens the file.
- Threads: the live timeline hides threaded replies (`TimelineFocus::Live { hide_threaded_events: true }`); a root shows "N replies · sender: preview" under its bubble (`message_row/thread_summary.rs`; a latest reply the SDK left `Unavailable` is fetched by the task from `/relations` into `TimelineState::thread_latest`). A tap or "Reply in thread" (`thread::reply_in_thread`, composer focused) opens `Route::ThreadPage { room_id, thread_root }` (`ui/pages/thread/`): the same `RoomView` with `thread_root`, i.e. a `TimelineMode::Thread` timeline (`spawn_timeline(room_id, TimelineMode::{Live, Event, Thread})`), `RoomUiCtx::in_thread`, "Thread" app bar, no pinned banner. Its sends land in the thread through the SDK (`Timeline::send` / `send_reply` add the relation on a thread-focused timeline); attachments and voice get it from `media::send_attachment(.., thread_root, ..)`; its draft is `drafts::key(room, Some(root))`. Read receipts: a thread sends a threaded one (`mark_as_read`); the room keeps an unthreaded receipt on its newest event, hidden thread replies included, so unread counts behave as before. Wide mode shows the thread in the right panel from the route (`ActiveRoomPanel`); back returns to the room's route. Never build a thread view another way than `RoomView { thread_root: Some(..) }`.
- `ui_ctx.rs` — `RoomUiCtx` (popup/overlay states) provided as context; rows use `use_room_ui_ctx()` instead of props. Tasks started from its menus and sheets (share, forward, pin) run in `RoomUiCtx::scope`, the page's: the sheet closes first. The media viewer covers the room (overlay) instead of replacing it, so the composer and its text stay mounted.
- The `ScrollController` and `pending_focus` live in `RoomPage` scope so they survive the media viewer unmounting `TimelineView`.

All OnceLocks are initialized by `app::state::init()` before `launch()` (desktop and Android), so `.get()` always returns `Some`. Call with `.expect("not initialized")` — never wrap in `if let Some(...)`.

### Background Worker (`src/utils/worker/`)

All Matrix SDK calls happen off the UI thread:

- **`MatrixClientWorker`** (`worker/client.rs`): handles login and room preview fetches. Send tasks via `REQUESTER.get().expect(...).method(...)`.
- **Sync** (`utils/sync.rs`): matrix-sdk-ui `SyncService` (sliding sync: room list with account data/receipts/typing, plus encryption sync), built and started by `activate_client`. There is no classic `/sync` loop. A room-updates watcher calls `room_list::refresh`, which fires `SYNC_TX` when the room list changed; a state watcher maps `Offline`/`Error` to `DISCONNECTED` and restarts after errors (not after session expiry). Room subscriptions go through `sync::subscribe_room` (guard held by `RoomView`: the open room gets 20 events per update; without it the room list's limit of 1 makes responses `limited` and the event cache unloads all but the newest messages) and `sync::subscribe_previews`; never call `set_room_subscriptions` directly (it replaces the whole set).
- Event handlers (`add_event_handler`) fire for sliding-sync responses too, but the room list uses `timeline_limit` 1: only the latest event per room per update reaches them.
- Requires a homeserver with Simplified Sliding Sync (MSC4186).

### Social feed (MSC4501, `src/utils/social/`, `src/ui/pages/{feed,profile}/`)

PIAF began as MinesTRIX (this repo's `master`, Flutter, MSC3639); that proof of concept is not supported. The Rust app follows **MSC4501** ("Social Media on Matrix"), unstable prefix `org.matrix.msc4501.social.*` (stable `m.social.*` accepted when reading; identifiers in `social::ids`).
- Rooms whose `m.room.create` type is `…social.profile` / `…social.group` (`SocialKind::of`) are social: kept out of the chat list (`room_list::listed_rooms`) and shown in the Feed tab (Android: Chats / Feed / Spaces / More; desktop: the home bar's feed button).
- Posts: `m.room.message` (what we send, MSC4501's first rollout phase) or `…social.post` (same content, an "other" kind in the SDK timeline, read from raw JSON). `social::post::PostContent::from_item` reads either, applies `…social.body` / `formatted_body`, and an embedded repost (`…social.relates_to`). Polls are posts too (`post::is_post`; the card shows the chat's poll, `room::post_poll`). Comments are thread replies: a post opens `Route::ThreadPage`. A like is a 👍 reaction, a repost count 🔁.
- `social::feed`: one SDK timeline per joined social room (live, threaded replies hidden, synced through `sync::subscribe_room`), started once by the Feed page and kept live. Posts merge newest first down to a watermark (`merge`: no holes from rooms loaded less far back); it pages back the rooms holding it until enough posts show (`load_more` raises the target). Publishes `FeedSnapshot` (`feed::receiver()`), incl. social invites. Actions: `toggle_like`, `vote` (both start the feed if it isn't: a profile can be opened first).
- `social::profile` (tokio, via `on_tokio`): `create_profile` (`profile_request`: type, `…social.profile_user_id` state at power 100, public = directory + shared history, private = knock + encrypted, the cover as an MSC4221 banner `page.codeberg.everypizza.room.banner` (16:9; `m.room.banner` read too, `banner_of`); then links `…social.profile_room` on the Matrix profile when `/versions` has 1.16 / MSC4133), `Privacy::of` (Public / Private / Private · End-to-end encrypted: shown as a badge on profiles, previews, Discover rows), `update_profile` (`edit_plan`: only what changed; the cover set or cleared with an empty banner). Custom state (the banner, `…social.profile_user_id`) never reaches the local store: matrix-sdk-ui's room list syncs a fixed `required_state`. `state_content` reads the store, else the server (`get_state_event_for_key`); covers are cached (`BANNERS`), updated on save. `owner_of`, `my_profile_room`, `profile_room_of`.
- `social::follow` (tokio): `follow` (join, or knock; posts then notify mentions only), `unfollow`, `follow_requests` / `answer_request`, `discover` (public directory filtered by room type), `preview` (`Found`), `remember_via` / `via_for` (servers for the page opened next). `SocialKind::count_label`: "N followers" (the owner isn't one) / "N members".
- UI, `ui/pages/feed/`: `FeedPage` (cards, invites, empty state, My profile / Discover), `DiscoverPage`, `PostCard` (content through `room::post_content`, the room's message renderer with wider pictures, `media_w`; its header opens the post's profile, `links_profile`). `ui/pages/profile/`: `ProfilePage { room_id }` (not joined: `ProfilePreview` with Follow / Ask to follow, "Requested" from the preview's knock state; joined: cover, header (avatar coloured by the owner, like their posts), privacy badge, follow requests for mine, posts, and the room's composer ("Write a post") through `room::use_room_feed_view` when I can post: mine or a group), `CreateProfilePage` (`Route::CreateProfilePage`, the first-run page: what a profile is, a live preview with cover, name, bio, Public / Private cards saying who can follow and whether posts are encrypted; replaced by the new profile), `EditProfilePage { room_id }` (mine: "Edit profile" on the profile; cover change / remove, name, bio, previewed; privacy stays as chosen). Creating and editing share `form.rs` (`preview_card`, `CoverView`, `cover_area`, `pick_cover`, `current_cover`, also the profile header's cover). "View profile" in the user popup.

### Notes (`src/utils/notes/`, `src/ui/pages/notes/`)

One encrypted room per note, `m.room.create` type `cc.carnot.piaf.note` (`notes::is_note`: kept out of the chat list and room search; muted on creation / join, since every edit is an event). The text is a Yjs CRDT (`yrs`, UTF-16 offsets like Freya's editor), never state events (not encrypted, 64 KiB, last writer wins). The title is the text's first line, inside the encrypted document: never put it in `m.room.name`.
- Events: `cc.carnot.piaf.note.update` `{ update: base64 }` (edits batched 700 ms) and `cc.carnot.piaf.note.snapshot` `{ snapshot, seq, count, data }` chunks (≤ 30 KB raw each: base64 twice under the 64 KiB limit) every 50 updates, for a too-big update, and when someone joins (older keys aren't theirs). Updates are counted from the server's echo.
- `doc.rs` (pure): `NoteDoc` (`apply`, `edit(TextChange)`, `state`, `missing_from`), `diff` (one replaced range, never splitting a surrogate pair), `TextChange::after` (moves a local change past a concurrent remote one), `title_and_preview`, `search_snippet`, `Snapshots` (chunk assembly). Undo / redo: a yrs `UndoManager` (feature `sync`) tracking only the `LOCAL` origin (`edit` transacts with it), so a peer's edits are never undone; steps group typing within 600 ms, `end_undo_step()` before discrete edits (format bar, table, checkbox).
- `engine.rs` (tokio): a task per joined note (`entry`; it holds no sender, so it ends once the note leaves `NOTES`). Load: local cache (`state_store` custom value `piaf.note.<room>`) → the room's event cache back to the newest complete snapshot (`run_backwards_once`, events newest first) → resend what only this device has (`missing_from` against the room's own document, after a complete load only). Live: event cache diffs (undecrypted events stay unseen until the cache re-decrypts them). Publishes `NotesSnapshot` (`receiver()`: notes pinned first then by last change, invites). `open(room_id) -> OpenNote` for the editor (`doc`, `remote` tick, `local(update)`, `flush()`, `restore(text)`: one undoable edit to that text). `search(query)`: room id → snippet over every loaded note (the list's search box).
- `history.rs`: `load(room_id)` replays the room's updates and snapshots (`/messages` backward, ≤ 5000 events) into `Version`s, one per editing session (10 min gap), newest first; shown by `notes/history.rs` (`VersionHistory`, from the note's menu: a version's text, Restore).
- `settings.rs`: roles as power levels (`Role`: Owner = admin level, Editor = may send `UPDATE`, Viewer = one level below that, so people invited later can edit), `load` (`NoteInfo`: people joined / invited with the roles I may give them, created, encryption, version), `set_role`, `remove` (kick / revoke invite), `can_edit`. The engine's `send` skips a viewer's events; `NotePage` gives a viewer the read-only preview ("View only"). UI: `notes/settings.rs` (`NoteSettings`, replaces the note page while open: from the menu or a tap on the sharing bar; back closes its sheet / dialog first).
- `actions.rs`: `create` (waits until the room is known as a note), `delete` (leave + forget + cache), `share`, `set_pinned` (`m.favourite`), `answer_invite`.
- `presence.rs` (live cursors): Olm-encrypted to-device `cc.carnot.piaf.note.cursor` messages (matrix-sdk `experimental-send-custom-to-device`), never room events. Positions are Yjs sticky indices (`NoteDoc::sticky` / `resolve`: they follow concurrent edits). `join(room) -> Presence` (joined by `engine::open`: `OpenNote::presence`, so reading in preview counts as here; the editor sets the cursor and clears it on unmount; the last clone dropped says `left`): a `hello` to every device of the joined members, then moves (throttled 150 ms) and a 20 s heartbeat to peers only; peers / cursors expire after 50 s. `listen` (from `engine::run`) accepts only encrypted messages from joined members. `cursors(room)` / `changes(room)` for the UI.
- `components::remote_carets` (a custom Freya element, not a component: it paints from the line's `ParagraphHolder`, so carets are never a frame behind the layout) draws `RemoteMark`s over a `ComposeLine` (`remote`, empty in the composer); the editor adds name tags (2.5 s after a move); `HereNow` (`notes/here_now.rs`, from `NotePage`, over editor and preview) shows who has the note open.
- UI: `NotesPage` (Android "Notes" tab; desktop home bar button; wide desktop shows list + note), `NotePage { room_id }` (app bar: preview, share through `Route::RoomInvite`, menu: pin, share, delete / leave). `editor.rs`: the composer's `ComposeLine`s and `use_composer_ime`; `reconcile` merges what the editor and the document each did since `synced` (both on edits and on the `remote` tick). Never write the editor's text into the document wholesale.
- Writing aids (markdown stays the text; every aid is an `Edit` applied to the editor, which `reconcile` takes to the document): `utils/markdown_edit.rs` (pure) styles lines as typed (`style_lines`: markers dimmed, bold / italic / strike / `<u>` / code, headings sized by `editor::line_font`, checked items struck), toggles inline styles and line formats (`toggle_inline` steps out of a run at its closing marker, hugs the text), continues blocks on Enter (`continue_block` / `continue_item`: nested quotes, then a list marker (next number, unchecked box), else the indent; an empty item ends the list, inside a quote it leaves the list but stays in the quote), checks items (`task_box` / `toggle_task`: a tap on `- [ ]` in a `ComposeLine` with `on_check`, the cursor stays), and reads / writes tables (`Table`, `table_at`, `table_blocks` (a separator row is required), `write_table`). `notes/format_bar.rs`: the bar under the text (above the keyboard), active styles highlighted; "Edit table" first in a table. Tables show as grids (`table_card.rs`) unless the cursor is in them, and are edited in `table_sheet.rs` (a field per cell, rows / columns added and removed; back or a tap outside keeps the edits, Cancel drops them; `ime::dismiss` on close: its fields go with it). "/" at a line's start opens `slash_menu.rs` (`COMMANDS`: headings, lists, checklist, quote, code, divider, table; filtered as typed, Enter or a tap applies; its `ScrollView` is `.focus_on_drag(false)` (Freya fork) so the editor keeps the focus, `markdown_edit::slash_query` / `slash_replace`). The format bar starts with undo / redo (`editor::undo_redo`). In the table sheet the keyboard's Next key (`SearchField { next: true }`, `ImeKind::Next`) goes to the following cell, adding a row after the last. The preview (`notes/preview.rs`) draws task items as tappable checkboxes. The editor dismisses the keyboard when it unmounts focused (switch to the preview). Shortcuts: Ctrl/⌘+B/I/U, Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y, Tab between cells. Notes list previews and the preview's title are plain text (`markdown_edit::plain`). Freya's markdown (fork) renders `~~strike~~`, `<u>`, and task lists (☐ / ☑).

### Accounts (`src/utils/accounts.rs`)

Several accounts can be signed in; one is active (its client runs, only it syncs). `persist_session/accounts.json` is the registry (active id, accounts with cached name, `expired`); `persist_session/accounts/<id>/` holds an account's `session`, stores, `drafts.json`, `recent_searches.json`, cached `avatar`, push endpoint/gateway (`matrix::account_dir()` for the active one). A single-account install is moved there on first start (`migrate`). **Switching restarts the app** (`accounts::switch_to`, via `app::restart`): `CLIENT` and everything built on it are set once per process, so never try to swap the client in place. Adding an account = `LoginPage` while signed in (`LoginOutcome::Added` → restart); signing out moves to the next account; an expired session is flagged and skipped at startup, signing in again replaces it. Switcher: `home/account_switcher.rs` (the home app bar avatar; Settings is in it). Theme and downloads stay app-wide.

### Matrix Client (`src/utils/matrix.rs`)

- `CLIENT: OnceLock<matrix_sdk::Client>` — the global Matrix client
- Sessions are persisted per account (see Accounts below)
- SQLite store with random passphrase per install (`bundled-sqlite` feature)
- `restore_matrix_client()` is called at startup; if a session exists, it fires sync immediately
- Use `create_or_get_dm(user_id)` for DM creation — it checks for an existing DM room first

### Notifications

- Desktop (`utils/notifications.rs`): event handler on new messages, gated by window focus and session start, then the account's push rules (`room.event_push_actions`); icon = the room's avatar (`AvatarSource::Room`, DM → other user).
- Android: every account gets pushes, through its own UnifiedPush instance (id = account id, `Accounts.kt` registers them; the old shared `default` instance is dropped, and `push::register_pusher` deletes this device's stale pushers). Each JNI call takes the account: the active one uses `CLIENT`, others `matrix::account_client` (restored from their session, no sync, so their encrypted messages show as "Encrypted message" until opened). Notifications, history, `SeenEvents` and shortcuts are keyed by `RoomNotifications.key(account, room)`; a tapped notification of another account restarts into it, then opens the room (`accounts::save_open_room`). UnifiedPush → Kotlin `PushReceiver` → `RoomNotifications.show` (on its own thread: the main thread must stay free to start the app on a tap) (`AndroidApp/.../RoomNotifications.kt`): one MessagingStyle notification per room. Content comes from Rust over JNI (`android/jni_push.rs` → `push::fetch_notification_payload`: `Show` / `Skip` (edits, non-messages) / `Unavailable`), else `HttpFallback`. Large icon: other user in a DM, the room's own avatar in a group (never a member's), letter avatar (`id_color`) without picture. `SeenEvents` dedupes event IDs; swiping a notification away (`NotificationDismissedReceiver`) or reading the room clears its history. Tapping one calls `nativeOpenRoom` → `navigation::request_open_room`, opened by the Android layout once past welcome/login. Each room notification has Reply / Mark as read actions (`NotificationActionReceiver` → `nativeSendReply` / `nativeMarkRead` → `push::send_text` / `push::mark_read`) and a long-lived conversation shortcut (id = account|room); no group summary. `fetch_notification_payload` skips events the user's read receipt already covers; an invite (room unknown or invited) is described from its invite state. After each push, `history_prefetch::catch_up` (a one-off sliding sync of that room, `nativeCatchUpRoom`, own thread) stores its newest events so the room opens without waiting; in the app, `history_prefetch::start` loads unread rooms' first page after each sync. Without a UnifiedPush distributor, `BackgroundSyncService` (foreground service, permanent notification, sticky: restarted in a UI-less process after `MainActivity` ends the process; boot receiver) keeps the sync running and `push/sync_notify.rs` turns its messages / invites into the same notifications (`PushReceiver.notifyFromSync`), only while the activity is stopped (`nativeSetAppVisible` → `APP_FOCUSED`).

### Verification (`src/utils/verification/`)

Interactive SAS (emoji) verification, one flow at a time app-wide. Start with `verify_this_session()` / `verify_own_device(id)` / `verify_user(id)` (in a DM); incoming requests (to-device, in-room `m.key.verification.request`) arrive through event handlers registered by `listen()` (`sync::start`). `drive.rs` runs each flow on a tokio task (we only advertise `m.sas.v1`, so QR offers fall back to emojis) and publishes `Flow` on `flow()`; each flow has a generation and a replaced task can't publish. The sheet answers with `answer(Answer)`. `changed()` bumps after a success. `VerificationSheet` (components) is mounted by both layouts; the user popup offers "Verify" / shows a shield; `session_prompt()` drives the home `VerifyBanner` (verify this session when cross-signing exists, else link to security settings; dismissal per account in `verification_prompt_dismissed`).

### Encryption settings / recovery

`utils/recovery.rs` wraps matrix-sdk's recovery, backups and cross-signing for the active client (tokio side, call through `on_tokio`): `status()` → `Status` (recovery state, `Backup` incl. upload %, this session's `verification_state()`, whether the server has our cross-signing identity — asked with a raw keys query, since a failed upload leaves the identity in the local store), `set_up` (bootstraps cross-signing if the server has none, then `recovery().enable()`; returns the key; `set_up` / `change_key` take an optional recovery password (secret storage passphrase, `check_new_passphrase`), `Status::has_passphrase` says the account has one and the unlock flow then asks for it first — never `wait_for_backups_to_upload()`: on a long history the room-key upload takes minutes or stalls, and the key would never be shown; the upload continues in the background, shown on the Key backup row), `recover` (key or security phrase), `change_key`, `reset_identity`, `sessions` / `rename_session` / `sign_out_sessions`. Server password challenges (UIA) go through `with_password`: tried without auth, `Failure::NeedsPassword` → the UI asks (`PasswordDialog`) and calls again with the password; `Failure::message()` is the user-facing text. Progress of long steps on `recovery::progress()`, changes on `recovery::changes()`. `check_key_input` validates a typed key locally (base58, prefix, parity). Never log the key or the password. UI: `ui/pages/settings/security/` — hero card (`hero::choose`, also the Settings root's summary line), Recovery / Key backup rows, sessions (`ListItem`s, `SessionSheet`: rename, verify via `verification::verify_own_device`, sign out; sign out of all others, or of those inactive for 90+ days), Advanced (key details, reset encryption); flows (`RecoveryFlow`: set up, enter key, change key, reset) replace the page while open. A session is "Verified" when cross-signed by our identity (`is_cross_signed_by_owner`; this one: `verification_state()`), never `Device::is_verified()`.

### Settings (`src/ui/pages/settings/`)

Root list → Profile, Account (`account/`: change password, email addresses / phone numbers, add email by mailed link, deactivate), Encryption & Sessions, Privacy, Notifications, Appearance, Advanced, About & Help. Account-side work is in `utils/account.rs` (tokio; password challenges through `recovery::with_password`; ignored users with `changes()`, pending ignores shown until sync echoes them; `clear_cache` then restart). Notification rules are the account's push rules (`utils/push_rules.rs`: master switch, default mode for DMs / groups, mentions, @room, invites, keywords), shared by every device; `notification_rules.rs` shows them above the device's own push section. App-wide switches are `utils/prefs.rs` `BoolPref`s (one file each next to the theme's; a `ChoicePref` saves a word instead): `SEND_READ_RECEIPTS` (off: private receipts, at every receipt site), `SEND_TYPING`, `DESKTOP_NOTIFICATIONS`, `SHOW_HIDDEN_EVENTS` (`message_row/notices.rs::hidden_event_text`). Settings switches are `SwitchRow` (`SwitchRow::pref` for a `BoolPref`), paragraphs `settings::note` (a fill-width label with a margin overflows); a settings page is `settings::page(title, content, c)` (app bar over a scroll view; sheets and dialogs go after it, outside the scroll). Android row swipes are chosen in Appearance (`utils/swipe_actions.rs`: an action per side, `ChoicePref`s; `swipe_settings.rs`), resolved per row in `row_interaction/android.rs` (`resolve`; bounds read at gesture time).

### Search Feature (`src/ui/pages/home/search.rs`, `search_tile.rs`)

Desktop searches inline in the home bar (`HomeAppBar`). Android opens search mode as its own page, `Route::SearchPage` (`ui/pages/search/`), reusing `SearchResults`; its query survives a result's round trip and is cleared when `HomePage` mounts. The page's field is `SearchField` (the app bar's own text, typed through the IME bridge with `ImeKind::Search`: search key, × clear), filter chips (`SearchFilter`: All / Rooms / People / Messages; one section alone shows more results), and `EmptySearch` before typing (recent chats, recent searches from `utils/recent_searches.rs`, cleared on sign-out). Scrolling the results hides the keyboard.

Three search functions:
- `search_rooms_local(client, query, limit)` — filters `joined_rooms()` + `invited_rooms()` client-side, top `limit` by recency (8, or 50 with the Rooms chip)
- `search_users_remote(query)` — calls `client.search_users()` (network)
- `search_messages_remote(query, next_batch)` — calls Matrix search API with pagination

Room list data lives in `src/utils/room_list.rs`, built off the UI thread:
- `RoomSummary`: everything a row shows (name, latest_ts, unread/mention counts, `m.marked_unread`, dm, muted, `m.favourite`/`m.lowpriority`, invite, send failure, draft preview) plus the `Room` for the lazy preview text. Its `PartialEq` (ignores the `Room`) is the single definition of a visible change: it decides both whether a new list is published and whether a row re-renders. Add new visible fields there.
- `refresh(source)` only *requests* a rebuild: one background task coalesces requests (16ms) and rebuilds, so nothing builds on the UI thread (a build costs ~1.5µs/room, several ms on large accounts). The rebuild sorts (sections: invites, favourites, rooms, low priority; within each by server recency stamp, see `SortKey`) and publishes a `RoomListSnapshot { version, rooms }` only if the list changed (then also fires `SYNC_TX`). `version == 0` means not built yet.
- Room actions show instantly through `Pending` overrides applied in the build (`update_pending`), cleared when the server echo lands or on failure/timeout.
- Latest events (previews) are computed only for rooms registered with `sync::track_latest_event`, which each `RoomListItem` calls on mount — large accounts (thousands of rooms) only pay for rooms actually shown.
- `RoomList` reads it with `use_watch(room_list::receiver())`; `home/room_list_model.rs` only has the UI-side `RoomFilter` and `visible_rooms`. `list_rows` folds the low-priority section under a `ListRow::LowPriority { count, expanded }` header (folded by default, remembered for the run) when other sections are shown. `RoomList { trailing_space }`: empty space after the last row, so it scrolls clear of the new-chat button on home.
- `sort_rooms_by_recency(&mut Vec<Room>)` for code working on raw `Room`s (search).

Spaces (`utils/spaces.rs`): matrix-sdk-ui's `SpaceService` (started by `sync::start`, stopped on logout) publishes the joined top-level spaces on `spaces::receiver()`: `Space { rooms, subspaces }`, `rooms` covering sub-spaces too (`build`, unit-tested). Joined spaces are not listed as chats (`room_list::listed_rooms`); invites to them are. `RoomList { scope }` and `visible_rooms` / `unread_conversations(.., scope)` narrow to a space. Desktop: `home/space_rail.rs` (left of the list, inside the 400px side panel) selects through the global `spaces::selection()`; a space's sub-spaces become a chip row in `RoomFilterBar` (`filter_bar_height`). Android: a Spaces tab (`ui/pages/spaces/`: `SpacesPage`, `SpacePage` with sub-space chips over a scoped `RoomList`).

Android bottom tabs: Chats, Feed, Spaces, Notes, More (Settings opens from the avatar in the home app bar). The More tab (`ui/pages/more/`) holds Reactions, Bookmarks, the Recontact / Archived mailboxes and Low priority (`ui/pages/mailbox/`, `MailboxRooms { mailbox, filter }`: `RoomList` with `filter_bar: None`; `RoomFilter::LowPriority` is not a home chip); desktop keeps them in the home app bar and the filter bar's mailbox selector.

Room actions: `home/room_menu.rs` (one entry list; desktop right-click opens a `ContextMenu`, Android long-press a `BottomSheet` held in `RoomListCtx`), actions in `utils/room_actions.rs`. `ContextMenuViewer` is mounted in both layouts.

Drafts: `utils/drafts.rs` (in-memory, mirrored to `drafts.json`). Read with `drafts::get`/`preview`, write with `drafts::set`/`clear`; `set` refreshes the list when the preview changes.

Row gestures are in `home/row_interaction/{desktop,android}.rs`, same API on both: `use_row_interaction()`, `is_highlighted()`, `feedback()`, `attach()`. Put platform differences there, not `#[cfg]` in `RoomListItem`. Mailbox actions from the UI: `room_mailbox::spawn_archive` / `spawn_toggle_recontact`, `is_recontact`.

### Shared helpers

- `utils/time.rs`: date / time labels (`format_timestamp`, `format_date_label`…), re-exported by `utils`. `utils/store.rs`: the stores' key and re-keying (the session migration in `matrix.rs` uses it). `utils/push/`: `mod.rs` (pusher / gateway registration, quick reply, mark read), `payload.rs` (notification content, read lookups), `android.rs` (JNI: JVM handles, `PushReceiver` calls; they block, so run in `block_in_place`). Call a Kotlin class with `push::with_app_class("dev/piaf/app/X", |env, class| ..)` (attaches the thread, loads through the app's class loader); a file handed from Kotlin is read by `android::attachments::read_file`.
- `utils/matrix.rs`: `get_room(&str)`, `my_user_id()`, `latest_event_ts(&Room)` — use instead of `RoomId::parse` + `CLIENT.get_room`.
- `utils/room_preview.rs`: `message_body(&MessageType)` (one label per msgtype, used by room list, notifications, reactions, search), `reply_preview`, `sender_name(&EventTimelineItem)`, `event_preview`, `last_message`, `preview_text`.
- `utils/timeline_media.rs`: images / files / links in timeline items (`entries`, `MediaEntry`, `MediaKind`, `caption`).
- `utils/media.rs`: `play_video` (Android streams unencrypted videos in `VideoActivity.kt`, Media3, authenticated media URL + token header; encrypted ones fall back to `open`), `video_frame` (a video without a thumbnail, as bridges send them: Android reads its first frame from the stream, `VideoActivity.frame`; cached by `FetchVideoFrame`, shown by `message_row/video_frame.rs`; videos with a picture are edge to edge like images), `open(&MediaSource, name, mime)` (a tapped file: Android opens it in the system's app through the FileProvider, `ShareSheet.open`; desktop saves it under downloads and opens it; `use_opening(key)` while it fetches, shown by `message_row/opening.rs`), `download(&MediaSource)`, `save_to_downloads`, `send_attachment` (through the send queue: local echo with upload progress, shown over the image), `pick_image` (desktop), `image_mime`, `format_file_size`, `format_media_duration`.
- `utils/users.rs`: `UserInfo`, `search` (user directory), `dm_contacts`. `utils/members.rs`: `MemberItem`, `joined(&Room)`, `ADMIN_LEVEL`.
- `utils::id_color(id)`: the one color for a user/room ID (avatars, sender names).
- `utils/url_preview.rs`: link previews (homeserver `preview_url`, OpenGraph, cached by `FetchUrlPreview`; never in encrypted rooms; Settings › Appearance toggle), shown by `message_row/link_preview.rs`.
- `utils/room_mailbox.rs`: `is_archived_hidden(latest_ts, archived_until_ts)`.
- `utils/haptics.rs`: `play(Haptic::Click | HeavyClick)` (Android vibrator, no-op elsewhere). `navigate_to_room` and `go_back_or_home` already tick.
- `utils/insets.rs`: system insets in logical px, reported by `MainActivity` (edge to edge). `status_bar_inset()` for app bars drawn under the status bar; `use_insets()` (reactive: keyboard) — the Android `Layout` pads the app above the keyboard / navigation bar and hides the tab bar while typing. Never hard-code bottom paddings for the gesture bar.

Debounced searches (home search, new chat, in-room search) use `utils/debounced_search.rs`: `use_debounced_search(deps, delay, on_change, search)` hands each query a `Ticket` from a `SearchVersion` (an `Arc<AtomicU64>` counter, bumped per query); async tasks check `ticket.is_current()` before writing results.

### UI Components (`src/ui/`)

Components are structs that implement `Component + PartialEq`. They use Freya's builder API:

```rust
#[derive(PartialEq)]
pub struct MyComponent { pub some_prop: String }

impl Component for MyComponent {
    fn render(&self) -> impl IntoElement {
        let state = use_state(|| 0u32);
        rect().vertical().child(label().text(self.some_prop.clone()))
    }
}
```

Key Freya hooks: `use_state`, `use_hook` (runs once on mount), `use_query`, `use_side_effect_with_deps`, and ours in `utils/hooks.rs` (re-exported by `utils`): `use_watch(rx) -> State<T>` (mirrors a tokio watch channel), `use_watch_tick(rx) -> State<u64>` (change counter, for memo keys), `bridge_watch(rx, on_change)` (callback form). Never await `watch::Receiver::changed()` from a Freya `spawn` (tokio coop budget makes it spin at 100% CPU); these helpers await it on tokio and stop when the component unmounts.

#### Shared building blocks (`src/ui/components/`) — reuse, don't re-implement

- `Hoverable` / `.hoverable(w, h, radius)`: hover tint for anything pressable (fades in/out). No hand-rolled `hovered` states for highlights.
- `IconButton`: round icon button (hover, ripple, optional `.tooltip()`, press doesn't reach the parent).
- `Chip`: pill toggle for filters, tabs and option pickers (selection colours animate).
- `ListItem`: any list row (leading or `.icon(svg, colour)`, headline + optional badge, supporting line, trailing or `.chevron()`, `.destructive()`, press). Text fills the space left and ellipsizes, so it never runs under `trailing`: build rows on it instead of hand-made `rect`s. `ListItem::with_headline(el)` for a styled headline.
- `TopAppBar::new(title)`: a page's bar with a back button (`go_back_or_home`); `.action(icon, on_press)` adds trailing buttons. `search_app_bar(SearchField {..}, c)`: a search page's bar.
- `picked_users(users, on_remove, c)`: removable chips for people being picked (invites, new group). `sender_in_room(sender, room, c)` / `row_time(ts_ms, c)`: headline and time of a `ListItem` pointing at a message elsewhere (bookmarks, reactions).
- `use_member_name(room_id, user_id) -> Option<String>` (`utils/queries.rs`): a member's display name, cached. `matrix::own_display_name(&client)`.
- `use_auth_size()` → `AuthSize` (`is_wide`, `is_short`, `page(body, c)`): the welcome / login layout.
- `PersonRow`: a person (a `ListItem`: avatar, name, badge, subtitle or user ID, trailing, press). `badge("Admin", c)`.
- `adaptive_sheet(c, title, on_close, body)`: a bottom sheet on Android, a `Popup` (with the title) elsewhere; for menus and detail panels. Sites that need one platform only use `bottom_sheet` / `Popup` directly.
- `section_label(text, c)`: a section's heading (primary, 12px, medium); the caller adds the padding.
- `bottom_sheet(c, on_close)`: Freya's `BottomSheet` (shared with rusty_map, in the Freya fork) in piaf colours, above the navigation bar, grab bar on Android. `Dialog` (centered modal, any children; `dialog_text` message, `dialog_error`, `dialog_actions(on_cancel, action, background, on_action, c)` for Cancel + the action, `dialog_button` for others) / `confirm_dialog(title, message, confirm, on_cancel, on_confirm)`: dialogs and destructive confirmations. `room_picker(rooms, query, height, on_pick, c)`: search field + joined rooms for a sheet that picks a room (forward, share to PIAF). `primary_button(text, busy, on_press, c)`: a page's main action, full width. `accept_decline(on_decline, on_accept, c)`: an invitation's or request's two buttons in a row.
- `empty_state(icon, title, hint, c)` / `loading_state(caption, c)`: placeholders filling a list's area; `inline_loader()`: a small spinner row (search results loading).
- `TextBox { value, placeholder, auto_focus, icon, on_submit }`: a filled one-line field for forms (Android: types through the IME bridge, a `SearchField` inside; desktop: an `Input`). `SearchBox { value, placeholder, auto_focus }`: a `TextBox` with the search icon, filtering a page's list. `SearchField`: the query field of a search page's app bar. Plain `search_input(state, placeholder, c)` only for desktop-only UI: an `Input` gets Android's raw keyboard (no suggestions, accents or swipe typing).
- `use_fade(visible, ms) -> f32` and `use_fading(Option<T>, ms) -> Option<(T, opacity)>` (keeps the last value while fading out): for things that appear and disappear. Both start at their end value, so nothing animates on mount (virtual lists remount rows while scrolling).
- `use_load_near_end(scroll, viewport, content, ahead, ready, load)` (`utils/hooks.rs`): loads older content while a scrolled list's end is close (feed, profile, room gallery).
- `use_remembered_scroll(key) -> RememberedScroll { scroll, initial_y }` (`utils/hooks.rs`): a `ScrollController` that starts where the list under `key` was left. Pages remount on navigation (back from a room in narrow mode), so lists that open something use it: `RoomList { position_key }` (home, mailboxes, space page), the Spaces tab, the room gallery (grid, Files / Links; the tab is kept per room). The position is re-applied as the content grows (a list paging its content back in, clamped meanwhile) until reached or the user scrolls; `keep_position()` re-arms that before a list unmounts for a while (the gallery's viewer). `HomePage` also keeps its filter and mailbox across remounts.
- `use_color_transition(target, ms)`: a colour easing to each new target (bars tinting on scroll). A page whose content scrolls under its `TopAppBar` provides `AppBarTint(State<bool>)` to tint it.
- `MediaViewer` (`components/media_viewer/`): full-bleed image on black, controls over it on gradients (a tap hides them). Touch gestures live in the pure, unit-tested `gesture.rs` model (page between images, swipe down/up to close, double tap / pinch to zoom, pan); `settle` eases the offsets after a release. Desktop keeps arrow keys and round overlay arrows. Share uses `media::share_image` → `android/share.rs` ↔ `ShareSheet.kt`. `viewer_overlay(viewer, layer)`: the viewer over a page that stays mounted (room, feed, profile).
- `slot(Option<Element>)`: an optional child that comes and goes before a stateful sibling (timeline, text field, image). Unkeyed siblings pair by position, so a bare `maybe_child` there remounts the sibling (images blink, caret lost). Alternatively key the optional child (`.key("quote")`). Not in parents with `spacing` (the empty slot would add a gap).
- Helpers: `utils::now_ms()`, `unique_key(prefix)` (a key unique for the run, for picked / staged files), `format_ms(ms)`, `count_label(n)` ("99+"), `matrix::member_name(&Room, &UserId)` (display name, else localpart), `matrix::room_of(&Client, &str)` (a room on a non-global client), `home::search::highlight_match(text, query)`.
- `Avatar` + `AvatarSource` (see Avatars).
- `use_swipe()` / `SwipeBounds` (Android): horizontal swipe on a touch row (follows the finger, haptic tick at the commit point, spring back). Used by room rows and swipe-to-reply (`room/message_gesture.rs`). It picks its direction with the scroll view's rule (8px slop; the row's only when clearly sideways, `|dx| > 2|dy|`, else the list's: a thumb scrolls at an angle), so a drag is always either the list's or the row's. Panels revealed behind a swiped row stay at the normal layer, with the row lifted above them (`ROW_LAYER`): a negative layer goes below the page's background. Feed `moved` from `on_global_pointer_move` (a row's `touchmove` stops once the finger drifts onto the next row, leaving it stuck half-swiped) and pass `start`/`moved` the scroll's `touch_generation()`. Rows inside a scroll view must also finish on `on_global_pointer_up`, and long-press timers must snapshot `ScrollController::touch_generation()` at touch start and give up if it changed: once the list claims a touch (or cancels its lift, e.g. a tap that stops a fling), rows get no more `touchmove`/`touchend`/global pointer up. When `moved` starts a swipe, call `watch_lost_lift(scroll, finish)`: a touch that stopped a fling has its lift swallowed by the scroll view. Panels or icons that appear during a swipe go after the row (or keep an empty placeholder): inserting a child before it shifts its index and remounts it (images blink). A long press that opens a menu calls `ScrollController::release_touch()` (Freya fork) and cancels the swipe: the rest of that touch neither scrolls the list nor swipes the row. Taps on parts of a swipeable row (message image, reactions, avatar…) check a guard (`allows_press()` / `PressGuard`) in their `on_press`: it can run before the row's `on_touch_end` cancels it.

#### Hooks rules (Freya)

**Hooks must be called unconditionally at the top of `render`, every time, in the same order.** Never inside `if`/`else`, loops, or after an early `return`. This includes `use_state`, `use_hook`, `use_query`, `use_watch` and `use_watch_tick`.

**Layers add up with nesting depth**: an overlay (`.layer(n)`) is drawn under anything nested deeper than it plus `n`, e.g. images inside timeline rows. Floating things over the timeline use a large layer (`1000`, like the composer's edit menu). An absolutely positioned overlay sized with `expanded()` gets the space its siblings leave (often none): size it with `Size::percent(100.)`.

**`offset_x`/`offset_y` move an element's children, not the element**: its own area (the pivot of `.scale()`) stays put. To move something that is scaled, change its `position` instead.

**`Size::flex()` requires `.content(Content::Flex)` on the parent** — any rect whose children use `Size::flex(n)` must have `.content(Content::Flex)`, or the flex sizing is silently ignored.

**RefCell double-borrow hazard:** `State<T>.read()` returns a `Ref<T>`. Rust extends the `Ref`'s lifetime to the end of an `if let` block, so calling `.write()` on the same `State` inside the block panics at runtime. Always extract to a named `let` first to drop the borrow:

```rust
// Wrong — Ref lives until the closing } and write() panics
if let Some(x) = my_state.read().clone() { *my_state.write() = None; }

// Correct — Ref is dropped at the semicolon
let val = my_state.read().clone();
if let Some(x) = val { *my_state.write() = None; }
```

#### File layout rules

- **1 file = 1 component or 1 page.** Page-specific sub-components go under `src/ui/pages/<page_name>/`.
- Shared, reusable components live under `src/ui/components/`.

#### VirtualScrollView is required for long lists

**Key every item the builder returns** by a stable id (`rect().key(&room_id).child(Row {..})`); components can't take keys themselves. Unkeyed items are matched by position, so each scroll step gives every visible row new props and re-renders all of them (measured: 11× more renders).

**Never replace `VirtualScrollView` with `ScrollView`** for the room list — it is too large. The message list is the exception: its rows have no fixed height (text, images, reactions), which `VirtualScrollView` needs, so `TimelineView` uses a `ScrollView` with measured row heights. The media grid (`room_media/media_grid.rs`) keeps a hand-made window (spacers, 400px overdraw so thumbnails load before they show) over a `ScrollView`: it must follow `ScrollController::animated_position`, never the controller's position, which is the scroll's *target* (a fling sets it at once, far ahead of what is drawn). `VirtualScrollView` memoizes on `length` + `item_size`; force a re-render when content changes without a count change by keying on a stamp derived from the top item's recency (e.g. `first_room.recency_stamp() + rooms_len`).

**`spawn` belongs to the component current when it runs**, and dies when that component unmounts. A task started from a dialog's or sheet's button (a password prompt, a confirm) is the dialog's: if the dialog closes before the task ends (the step changes to "Working…"), its result is lost — the work done on tokio, the screen stuck. Capture the owning page's scope at render (`let scope = current_scope_id();`) and use `spawn_in_scope(future, scope)` for tasks that must outlive the dialog that started them (`settings/security/flow.rs`).

### Async bridging: `utils::on_tokio`, never `tokio::sync::oneshot`

Run tokio work from the UI with `let result = on_tokio(async move { ... }).await;` (returns `Option<T>`, `None` if the task panicked). It spawns right away and bridges through a `futures` oneshot. To wait inside a Freya task use Freya's `timer(duration)`, not `tokio::time::sleep`. The rule below is what `on_tokio` implements:

Freya's `spawn` runs on the smol executor. Awaiting a `tokio::sync::oneshot::Receiver` inside a smol task blocks the entire smol thread, freezing the UI.

**Rule:** whenever you need to bridge a `tokio::spawn` result back to a Freya `spawn` task, use `futures::channel::oneshot` — it is executor-agnostic and safe to `.await` from either runtime.

```rust
// Correct
let (tx, rx) = futures::channel::oneshot::channel::<Result<T, ()>>();
tokio::spawn(async move { let _ = tx.send(do_work().await); });
let result = rx.await; // safe in smol

// Wrong — freezes UI
let (tx, rx) = tokio::sync::oneshot::channel::<T>();
```

### Avatars (`src/utils/avatars.rs`, `ui/components/avatar.rs`)

`Avatar { size, source: Option<AvatarSource>, name, color }` shows `source`'s image, else the initial of `name` (don't compute initials yourself; color: `id_color`). **Always pick the source by what is shown, never build string keys:** `Room(room_id)` (DM → other user, else the room's own avatar; never a member's), `Member { room_id, user_id }` (room avatar → global profile; use `AvatarSource::member(..)` for anyone seen in a room: senders, receipts, member lists), `User(user_id)`, `Mxc(uri)` (raw `mxc://` URI already in hand, e.g. search results), `Me`, `Bytes(..)`. Each source has one cache entry app-wide and one fetch path (`avatars::fetch`, server thumbnails). Failures log under `piaf::avatar` (debug). **A room's avatar anywhere goes through `components::room_avatar(&RoomLook, ..)` / `room_avatar_of(room_id, ..)`**: groups without a picture show two members stacked (heroes, else members with a picture; one with the room's initial), never one person alone (it would read as a DM).

### Data Fetching (`src/utils/queries.rs`)

Display-name and media lookups use `freya-query` for caching. Implement `QueryCapability` with `stale_time`, then call `use_query(Query::new(key, MyCapability).stale_time(...))` in a component.

### Design System (`src/utils/const_values.rs`)

All colors are Material Design 3 tokens as `(u8, u8, u8)` RGB tuples (`AppColors`, from `use_app_colors()`): `primary`, `on_surface`, `on_surface_variant`, `error`, `outline_variant`, etc. Three themes (`app/theme.rs`, `ThemeChoice`, Settings › Appearance, saved in `theme_pref`): Light and Dark ("Ink": a periwinkle accent, deepened on the light page, blue-black in the dark) and Black (OLED: teal on true black); both dark ones are Freya's `"dark"` theme, told apart by `ThemeChoice::of`. The chat colours are derived from each palette (`AppColors::from_colors`, `mix`): the sent bubble is `bubble_me_bg` (a tint of the accent), never `primary`, and what sits on it uses `bubble_me_text` / `bubble_me_bg`. The `Ripple` component from `freya-material-design` is the standard interactive feedback for tappable items. Use `Overflow::Clip` on the outer container.

## Keyboard navigation (desktop, vim-style)

`src/app/keys.rs`. The desktop `Layout` is the only raw key handler: it ignores keys while a text field is focused (`text_input_focused`, by accessibility role), parses them (`parse`, incl. `gg`), and publishes a `KeyCommand` on the `KeyNav` context bus. Components react with `use_key_commands(|nav, command| ...)`, which skips commands sent before they mounted; check `nav.area` (`List` / `Room`) so only the focused pane acts. `KeyNav.selected` is the list cursor. In wide mode the area follows the active room (opening a room focuses it; `h`/`Esc` returns to the list); in narrow mode it follows the route. Text inputs must handle `Esc` themselves (unfocus) so navigation resumes. Bindings and the `?` help text live in `keys.rs` (`HELP`).

## Logging

Use `tracing` (`tracing::info!` etc.), never `println!`. Setup in `src/logging.rs`: desktop filters with `RUST_LOG` (default `DEFAULT_FILTER`: `warn,matrix_sdk_crypto=error,piaf=info`); Android forwards to logcat through the `log` bridge. Never log secrets or private data: push endpoints, tokens, keys, message content, user IDs or names at info and above.

Perf diagnostics use the `piaf::perf` target (`crate::logging::PERF`): hold a `RenderTimer::new("Name")` for a component's whole `render` (trace = every render, debug = slow renders). Sync batches and timeline updates also log there.

```bash
RUST_LOG=warn,piaf=info,piaf::perf=debug cargo run   # timings
RUST_LOG=warn,piaf=info,piaf::perf=trace cargo run   # + every render
```

## Tests

**Don't add new tests.** Agents verify changes on the phone instead (build, install, drive it over adb, screenshots); the existing suite stays and is run as before.

```bash
cargo test                     # Run all tests (unit + integration)
cargo test <name>              # Run tests whose name contains <name>
cargo test --lib               # Unit tests only (src/utils/mod.rs)
cargo test --test search       # Integration tests only (tests/search.rs)
```

**Unit tests** (`#[cfg(test)]` modules, e.g. `src/utils/mod.rs`, `utils/room_preview.rs`) cover pure functions with no Freya context; `utils/room_list.rs` tests build real `Room`s from a mocked sync via `room_list::test_support` (`MatrixMockServer`). Build events for tests with `Raw::from_json_string(json!({...}).to_string())`.

**Integration tests** (`tests/search.rs`) use `matrix_sdk::test_utils::logged_in_client_with_server()` to spin up a `wiremock::MockServer` and exercise the search functions at the HTTP layer — no real homeserver needed.

**Path versioning note:** The test client uses `MatrixVersion::V1_0`, so ruma routes requests to `/_matrix/client/r0/…` paths (not `/v3/`). When writing new integration tests, check the ruma `metadata! { history: { 1.0 => "...", 1.1 => "..." } }` block for the correct path per API.

**Component tests** use `freya-testing` (headless runner): `launch_test(app)`, then `sync_and_update()`, `click_cursor`, `write_text`, `find(..)` / `layout()`, `render_to_file(path)` for a PNG. Call `use_init_theme(light_theme)` in the test app (`use_app_colors` needs a theme). Toggle a component's states in a test to catch hook-order panics (e.g. `bookmarks::tests`). Components reading the global singletons (`CLIENT`, `REQUESTER`…) need `app::state::init` first, or test their pure parts.
