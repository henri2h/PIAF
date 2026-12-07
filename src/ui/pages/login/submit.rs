use freya::prelude::*;
use freya_router::prelude::RouterContext;

use super::user_id::normalize_user_id;
use crate::utils::matrix::LoginOutcome;
use crate::{REQUESTER, Route};

/// The sign-in action: checks the form, then logs in in the background.
///
/// Called while `LoginPage` renders: the login task runs in the page's scope.
/// A plain `spawn` would belong to the pressed button (or the password field),
/// which remounts when the error box above it goes away on a retry, dropping
/// the task: signed in, but the page stays on its spinner.
pub(super) fn login_submit(
    login: State<String>,
    password: State<String>,
    mut error: State<Option<String>>,
    mut logging_in: State<bool>,
) -> impl FnMut() + Clone + 'static {
    let scope = current_scope_id();
    move || {
        if *logging_in.peek() {
            return;
        }
        let Some(user_id) = normalize_user_id(&login.peek()) else {
            error.set(Some(
                "Enter your full user ID, like @you:matrix.org.".into(),
            ));
            return;
        };
        let pwd = password.peek().clone();
        if pwd.is_empty() {
            error.set(Some("Enter your password.".into()));
            return;
        }
        error.set(None);
        logging_in.set(true);
        spawn_in_scope(
            async move {
                let result = REQUESTER
                    .get()
                    .expect("not initialized")
                    .login(user_id, pwd)
                    .await;
                logging_in.set(false);
                match result {
                    Ok(LoginOutcome::Active) => {
                        RouterContext::get().replace(Route::HomePage);
                    }
                    // The new account's client opens in a new process.
                    Ok(LoginOutcome::Added) => crate::app::restart::restart(),
                    Err(e) => error.set(Some(e.to_string())),
                }
            },
            scope,
        );
    }
}
