#![cfg(test)]
use freya::prelude::*;
use freya_testing::prelude::*;

thread_local! { static ROW: std::cell::Cell<Option<State<f32>>> = const { std::cell::Cell::new(None) }; }

/// A row whose height changes through its own state: only it re-renders.
#[derive(PartialEq)]
struct Row(usize);
impl Component for Row {
    fn render(&self) -> impl IntoElement {
        let h = use_state(|| 41f32);
        if self.0 == 20 {
            ROW.with(|c| c.set(Some(h)));
        }
        rect().width(Size::fill()).height(Size::px(*h.read()))
    }
}

fn app() -> impl IntoElement {
    use_init_theme(light_theme);
    let scroll = use_scroll_controller(|| ScrollConfig {
        vertical_anchor: ScrollAnchor::Bottom,
        default_vertical_position: ScrollPosition::End,
        ..Default::default()
    });
    rect()
        .expanded()
        .vertical()
        .content(Content::Flex)
        .child(
            rect().width(Size::fill()).height(Size::flex(1.)).child(
                ScrollView::new_controlled(scroll)
                    .width(Size::fill())
                    .height(Size::fill())
                    .child(
                        rect()
                            .vertical()
                            .width(Size::fill())
                            .padding(Gaps::new(4., 0., 4., 0.))
                            .children((0..40).map(|i| {
                                rect()
                                    .key(i)
                                    .width(Size::fill())
                                    .child(Row(i))
                                    .into_element()
                            })),
                    ),
            ),
        )
        .child(rect().width(Size::fill()).height(Size::px(50.)))
}

fn bottom(test: &mut TestingRunner) -> f32 {
    test.poll(
        std::time::Duration::from_millis(16),
        std::time::Duration::from_millis(200),
    );
    let all =
        test.find_many(|node, element| Rect::try_downcast(element).map(|_| node.layout().area));
    // The content rect: widest-and-tallest with padding = the one whose height > 1000.
    all.iter()
        .filter(|a| a.height() > 1000.)
        .map(|a| a.max_y())
        .fold(f32::MIN, f32::max)
}

#[test]
fn scratch_anchor() {
    let mut test = launch_test(app);
    eprintln!("initial content bottom: {} (want 450)", bottom(&mut test));
    let mut h = ROW.with(|c| c.get()).unwrap();
    h.set(97.);
    eprintln!("row grows +56: {}", bottom(&mut test));
    h.set(78.4);
    eprintln!("row shrinks -18.6: {}", bottom(&mut test));
}
