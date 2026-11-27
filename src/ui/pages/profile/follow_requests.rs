use freya::prelude::*;
use matrix_sdk::ruma::OwnedUserId;

use crate::ui::components::{ListItem, accept_decline, section_label};
use crate::utils::const_values::AppColors;
use crate::utils::on_tokio;
use crate::utils::social::follow;

/// People asking to follow: Accept / Decline.
pub(super) fn follow_requests(
    room_id: &str,
    requests: &[(OwnedUserId, String)],
    mut refresh: State<u32>,
    c: AppColors,
) -> Element {
    let rows = requests.iter().map(|(user_id, name)| {
        let answer = |accept: bool| {
            let (room_id, user_id) = (room_id.to_string(), user_id.clone());
            EventHandler::new(move |_| {
                let (room_id, user_id) = (room_id.clone(), user_id.clone());
                let done =
                    on_tokio(
                        async move { follow::answer_request(&room_id, &user_id, accept).await },
                    );
                spawn(async move {
                    let _ = done.await;
                    *refresh.write() += 1;
                });
            })
        };
        ListItem::new(name.clone())
            .supporting(user_id.to_string())
            .trailing(accept_decline(answer(false), answer(true), c))
            .into_element()
    });
    rect()
        .vertical()
        .width(Size::fill())
        .child(
            rect()
                .padding(Gaps::new(8., 16., 4., 16.))
                .child(section_label("Follow requests", c)),
        )
        .children(rows)
        .into_element()
}
