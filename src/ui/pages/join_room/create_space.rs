//! Creating a space: name, description, who can join.

use freya::prelude::*;

use crate::ui::components::{TextBox, TextKind, TopAppBar, primary_button, section_label};
use crate::utils::{directory, on_tokio, use_app_colors};

#[derive(PartialEq)]
pub struct CreateSpacePage;

impl Component for CreateSpacePage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let name = use_state(String::new);
        let topic = use_state(String::new);
        let mut public = use_state(|| false);
        let mut busy = use_state(|| false);
        let mut error = use_state(|| None::<String>);

        let create = move || {
            let typed = name.peek().trim().to_string();
            if typed.is_empty() {
                error.set(Some("Give the space a name".into()));
                return;
            }
            if *busy.peek() {
                return;
            }
            busy.set(true);
            error.set(None);
            let topic = topic.peek().clone();
            let public = *public.peek();
            spawn(async move {
                let result = on_tokio(directory::create_space(typed, topic, public)).await;
                busy.set(false);
                match result {
                    Some(Ok(id)) => {
                        // Not back here: the form is done.
                        crate::app::navigation::go_back_or_home();
                        super::open(&id);
                    }
                    Some(Err(e)) => error.set(Some(e)),
                    None => error.set(Some("Couldn't create the space".into())),
                }
            });
        };

        let is_public = *public.read();
        let choice = |title: &'static str, hint: &'static str, selected: bool, value: bool| {
            let border = if selected {
                c.primary
            } else {
                c.outline_variant
            };
            rect()
                .width(Size::fill())
                .padding(Gaps::new(12., 16., 12., 16.))
                .corner_radius(12.)
                .border(
                    Border::new()
                        .fill(border)
                        .width(if selected { 2. } else { 1. }),
                )
                .background(if selected {
                    c.primary_container
                } else {
                    c.surface
                })
                .vertical()
                .spacing(2.)
                .on_press(move |_| public.set(value))
                .child(
                    label()
                        .text(title)
                        .font_size(16.)
                        .font_weight(FontWeight::MEDIUM)
                        .color(c.on_surface),
                )
                .child(
                    label()
                        .width(Size::fill())
                        .text(hint)
                        .font_size(14.)
                        .color(c.on_surface_variant),
                )
        };

        rect()
            .vertical()
            .expanded()
            .content(Content::Flex)
            .background(c.surface)
            .child(TopAppBar::new("New space"))
            .child(
                ScrollView::new()
                    .width(Size::fill())
                    .height(Size::flex(1.))
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(8., 16., 24., 16.))
                            .spacing(12.)
                            .child(
                                label()
                                    .width(Size::fill())
                                    .text("A space groups rooms: a team, a community, a project. Rooms are added to it from their settings or by its admins.")
                                    .font_size(14.)
                                    .color(c.on_surface_variant),
                            )
                            .child(section_label("Name", c))
                            .child(TextBox {
                                value: name,
                                placeholder: "Space name",
                                kind: TextKind::Plain,
                                auto_focus: false,
                                icon: None,
                                on_submit: None,
                            })
                            .child(section_label("Description", c))
                            .child(TextBox {
                                value: topic,
                                placeholder: "What it is about (optional)",
                                kind: TextKind::Plain,
                                auto_focus: false,
                                icon: None,
                                on_submit: None,
                            })
                            .child(section_label("Who can join", c))
                            .child(choice(
                                "Private",
                                "Invited people only",
                                !is_public,
                                false,
                            ))
                            .child(choice(
                                "Public",
                                "Anyone can find it in the directory and join",
                                is_public,
                                true,
                            ))
                            .maybe_child(error.read().clone().map(|e| {
                                label().width(Size::fill()).text(e).font_size(14.).color(c.error)
                            }))
                            .child(primary_button(
                                if *busy.read() { "Creating…" } else { "Create space" },
                                *busy.read(),
                                create,
                                c,
                            )),
                    ),
            )
    }
}
