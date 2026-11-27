use std::time::Duration;

use freya::prelude::*;

use super::user_id::normalize_user_id;
use crate::utils::const_values::AppColors;

/// Typing pause before the server in the user ID is looked up.
const SERVER_CHECK_DELAY: Duration = Duration::from_millis(600);

/// Lookup of the server in the user ID, shown under the field.
#[derive(Clone, PartialEq)]
pub(super) enum ServerCheck {
    None,
    Checking(String),
    Found(String),
    NotFound(String),
}

impl ServerCheck {
    pub fn server(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Checking(s) | Self::Found(s) | Self::NotFound(s) => Some(s),
        }
    }
}

/// Looks the server in `login` up once typing pauses; a newer server supersedes it.
pub(super) fn use_server_check(login: State<String>) -> State<ServerCheck> {
    let mut server_check = use_state(|| ServerCheck::None);
    use_side_effect(move || {
        let server = normalize_user_id(&login.read())
            .and_then(|id| id.split_once(':').map(|(_, s)| s.to_string()));
        let Some(server) = server else {
            if *server_check.peek() != ServerCheck::None {
                server_check.set(ServerCheck::None);
            }
            return;
        };
        if server_check.peek().server() == Some(server.as_str()) {
            return;
        }
        server_check.set(ServerCheck::Checking(server.clone()));
        spawn(async move {
            timer(SERVER_CHECK_DELAY).await;
            if *server_check.peek() != ServerCheck::Checking(server.clone()) {
                return;
            }
            let lookup = server.clone();
            let found = crate::utils::on_tokio(async move {
                crate::utils::matrix::homeserver_exists(&lookup).await
            })
            .await
            .unwrap_or(false);
            if *server_check.peek() == ServerCheck::Checking(server.clone()) {
                server_check.set(if found {
                    ServerCheck::Found(server)
                } else {
                    ServerCheck::NotFound(server)
                });
            }
        });
    });
    server_check
}

/// The line under the user ID field: `(text, colour)`.
pub(super) fn user_helper(
    login: &str,
    check: &ServerCheck,
    c: AppColors,
) -> Option<(String, (u8, u8, u8))> {
    let user_id = normalize_user_id(login);
    match (&user_id, check) {
        (Some(_), ServerCheck::Checking(server)) => {
            Some((format!("Checking {server}…"), c.on_surface_muted))
        }
        (Some(_), ServerCheck::Found(server)) => {
            Some((format!("✓ Server found: {server}"), c.status_online))
        }
        (Some(_), ServerCheck::NotFound(server)) => {
            Some((format!("No Matrix server found at {server}"), c.error))
        }
        (Some(_), ServerCheck::None) => None,
        (None, _) if !login.trim().is_empty() => Some((
            "Include your server, e.g. @you:matrix.org".into(),
            c.on_surface_muted,
        )),
        (None, _) => None,
    }
}
