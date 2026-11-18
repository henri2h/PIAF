mod field;
mod form;
mod server_check;
mod submit;
mod user_id;

use freya::prelude::*;

use crate::ui::components::{IconButton, brand_hero, brand_logo, use_auth_size};

use freya_icons::lucide;
use freya_router::prelude::RouterContext;

use crate::utils::const_values::AppColors;
use crate::utils::insets::status_bar_inset;
use crate::utils::matrix::CLIENT;
use crate::utils::use_app_colors;
use field::icon;
use form::{FORM_MAX_WIDTH, LoginForm};
use server_check::{use_server_check, user_helper};
use submit::login_submit;

#[derive(PartialEq)]
pub struct LoginPage {}

impl Component for LoginPage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let size = use_auth_size();
        let login = use_state(String::new);
        let password = use_state(String::new);
        let show_password = use_state(|| false);
        let error: State<Option<String>> = use_state(|| None);
        let logging_in = use_state(|| false);
        let user_a11y = use_a11y();
        let password_a11y = use_a11y();
        let user_focus = use_focus(user_a11y);
        let password_focus = use_focus(password_a11y);
        let server_check = use_server_check(login);

        let is_logging_in = *logging_in.read();
        let submit = login_submit(login, password, error, logging_in);
        let form = LoginForm {
            login,
            password,
            show_password,
            error: error.read().clone(),
            is_logging_in,
            adding: CLIENT.get().is_some(),
            user_a11y,
            password_a11y,
            user_focused: user_focus() != Focus::Not,
            password_focused: password_focus() != Focus::Not,
            user_helper: user_helper(&login.read(), &server_check.read(), c),
            submit,
        }
        .build(c);

        let (is_wide, is_short) = (size.is_wide(), size.is_short());
        let body = if is_wide {
            rect()
                .horizontal()
                .expanded()
                .content(Content::Flex)
                .child(
                    brand_hero(c, is_short, 0.)
                        .width(Size::flex(1.))
                        .height(Size::fill()),
                )
                .child(
                    rect()
                        .vertical()
                        .width(Size::flex(1.))
                        .height(Size::fill())
                        .content(Content::Flex)
                        .child(top_bar(c))
                        // Centered; scrolls from the top when too short for it.
                        .child(if is_short {
                            ScrollView::new()
                                .width(Size::fill())
                                .height(Size::flex(1.))
                                .child(
                                    rect()
                                        .width(Size::fill())
                                        .cross_align(Alignment::Center)
                                        .padding(Gaps::new(8., 48., 24., 48.))
                                        .child(form),
                                )
                                .into_element()
                        } else {
                            rect()
                                .width(Size::fill())
                                .height(Size::flex(1.))
                                .center()
                                .padding(Gaps::new_symmetric(24., 48.))
                                .child(form)
                                .into_element()
                        }),
                )
                .into_element()
        } else {
            rect()
                .vertical()
                .expanded()
                .content(Content::Flex)
                .child(top_bar(c))
                .child(
                    ScrollView::new()
                        .width(Size::fill())
                        .height(Size::flex(1.))
                        .child(
                            rect()
                                .vertical()
                                .width(Size::fill())
                                .cross_align(Alignment::Center)
                                .padding(Gaps::new(8., 24., 32., 24.))
                                .spacing(32.)
                                .child(brand_mark(is_short))
                                .child(form),
                        ),
                )
                .into_element()
        };

        size.page(body, c)
    }
}

/// Back button, when there is somewhere to go back to.
fn top_bar(c: AppColors) -> Rect {
    let can_go_back = RouterContext::get().can_go_back();
    rect()
        .width(Size::fill())
        .padding(Gaps::new(status_bar_inset() + 8., 8., 0., 8.))
        .maybe_child(can_go_back.then(|| {
            IconButton::new(lucide::arrow_left(), c.on_surface, |_| {
                crate::app::navigation::go_back_or_home()
            })
            .size(40., 18.)
        }))
}

/// Narrow layout: the logo, centered above the form.
fn brand_mark(short: bool) -> Rect {
    rect()
        .width(Size::fill())
        .max_width(Size::px(FORM_MAX_WIDTH))
        .cross_align(Alignment::Center)
        .child(brand_logo(if short { 64. } else { 96. }))
}

pub(super) fn error_box(c: AppColors, message: String) -> Rect {
    let (r, g, b) = c.error;
    rect()
        .horizontal()
        .width(Size::fill())
        .padding(Gaps::new_all(12.))
        .spacing(8.)
        .corner_radius(12.)
        .cross_align(Alignment::Center)
        .background((r, g, b, 20u8))
        .border(
            Border::new()
                .fill((r, g, b, 70u8))
                .width(1.)
                .alignment(BorderAlignment::Inner),
        )
        .child(icon(lucide::circle_alert(), c.error))
        .child(label().text(message).font_size(13.).color(c.error))
}
