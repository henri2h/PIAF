use freya::prelude::*;
use freya_icons::lucide;
use freya_material_design::prelude::ButtonRippleExt;

use super::field::{field, icon};
use crate::ui::components::IconButton;
use crate::utils::const_values::AppColors;

pub(super) const FORM_MAX_WIDTH: f32 = 400.;

pub(super) struct LoginForm<S: FnMut() + Clone + 'static> {
    pub login: State<String>,
    pub password: State<String>,
    pub show_password: State<bool>,
    pub error: Option<String>,
    pub is_logging_in: bool,
    /// Signed in already: this adds an account.
    pub adding: bool,
    pub user_a11y: AccessibilityId,
    pub password_a11y: AccessibilityId,
    pub user_focused: bool,
    pub password_focused: bool,
    pub user_helper: Option<(String, (u8, u8, u8))>,
    pub submit: S,
}

impl<S: FnMut() + Clone + 'static> LoginForm<S> {
    pub fn build(self, c: AppColors) -> Rect {
        let LoginForm {
            login,
            password,
            mut show_password,
            error,
            is_logging_in,
            adding,
            user_a11y,
            password_a11y,
            user_focused,
            password_focused,
            user_helper,
            submit,
        } = self;
        let (mut on_enter, mut on_press) = (submit.clone(), submit);

        let hidden = !*show_password.read();
        let eye_toggle = IconButton::new(
            if hidden {
                lucide::eye()
            } else {
                lucide::eye_off()
            },
            c.on_surface_variant,
            move |_| show_password.toggle(),
        )
        .tooltip(if hidden {
            "Show password"
        } else {
            "Hide password"
        })
        .size(32., 18.)
        .into_element();

        rect()
            .vertical()
            .width(Size::fill())
            .max_width(Size::px(FORM_MAX_WIDTH))
            .spacing(20.)
            .child(
                rect()
                    .vertical()
                    .spacing(6.)
                    .child(
                        label()
                            .text(if adding { "Add account" } else { "Sign in" })
                            .font_size(28.)
                            .font_weight(FontWeight::BOLD)
                            .color(c.on_surface),
                    )
                    .child(
                        label()
                            .text("Use your Matrix account.")
                            .font_size(14.)
                            .color(c.on_surface_muted),
                    ),
            )
            .child(field(
                c,
                "User ID",
                Input::new(login)
                    .flat()
                    .placeholder("@you:matrix.org")
                    .auto_focus(true)
                    .a11y_id(user_a11y)
                    .leading(icon(lucide::at_sign(), c.on_surface_muted))
                    // Enter moves on to the password, as Tab does.
                    .on_submit(move |_| password_a11y.request_focus()),
                user_focused,
                None,
                user_helper,
            ))
            .child(field(
                c,
                "Password",
                Input::new(password)
                    .flat()
                    .placeholder("Your password")
                    .mode(if hidden {
                        InputMode::Hidden('•')
                    } else {
                        InputMode::Shown
                    })
                    .a11y_id(password_a11y)
                    .leading(icon(lucide::lock(), c.on_surface_muted))
                    .on_submit(move |_| on_enter()),
                password_focused,
                Some(eye_toggle),
                None,
            ))
            .maybe_child(error.map(|msg| super::error_box(c, msg)))
            .child(
                Button::new()
                    .filled()
                    .expanded()
                    .width(Size::fill())
                    .enabled(!is_logging_in)
                    .on_press(move |_| on_press())
                    .ripple()
                    .child(
                        rect()
                            .horizontal()
                            .center()
                            .spacing(10.)
                            .child(if is_logging_in {
                                CircularLoader::new().size(18.).into_element()
                            } else {
                                icon(lucide::log_in(), c.on_primary).into_element()
                            })
                            .child(
                                label()
                                    .text(if is_logging_in {
                                        "Signing in…"
                                    } else {
                                        "Sign in"
                                    })
                                    .font_size(16.),
                            ),
                    ),
            )
    }
}
