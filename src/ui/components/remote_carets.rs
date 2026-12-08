//! Other people's carets and selections over one line of text (a note's
//! collaborators), drawn from the line's laid-out paragraph.
//!
//! A custom element, not components: a position in the text is only known
//! once the paragraph is laid out, which a component's render comes before.
//! It reads the paragraph's [`ParagraphHolder`] while painting, so it is never
//! a frame behind the text. Place it over the paragraph (absolute, same size);
//! it takes no pointer events.

use std::any::Any;
use std::borrow::Cow;
use std::rc::Rc;

use freya::prelude::*;
use freya_core::data::LayoutData;
use freya_core::element::{ElementExt, EventMeasurementContext, RenderContext};
use freya_core::elements::paragraph::ParagraphCursorExt;
use freya_core::tree::DiffModifies;
use freya_engine::prelude::{
    Paint, PaintStyle, ParagraphBuilder, ParagraphStyle, RRect, RectHeightStyle, RectWidthStyle,
    SkRect, TextStyle,
};

/// Someone's caret and selection, as far as they fall on this line.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteMark {
    /// The caret's column (UTF-16), when it is on this line.
    pub caret: Option<usize>,
    /// The selected part of this line (UTF-16 columns, `from < to`).
    pub selection: Option<(usize, usize)>,
    pub color: (u8, u8, u8),
    /// A name tag over the caret (shown a while after it moved).
    pub tag: Option<String>,
}

/// The overlay for one line: `holder` is the line paragraph's, `text` its text.
pub fn remote_carets(
    holder: ParagraphHolder,
    text: String,
    marks: Vec<RemoteMark>,
) -> RemoteCarets {
    RemoteCarets {
        key: DiffKey::None,
        element: RemoteCaretsElement {
            layout: LayoutData::default(),
            holder,
            text,
            marks,
        },
    }
}

pub struct RemoteCarets {
    key: DiffKey,
    element: RemoteCaretsElement,
}

impl From<RemoteCarets> for Element {
    fn from(value: RemoteCarets) -> Self {
        Element::Element {
            key: value.key,
            element: Rc::new(value.element),
            elements: vec![].into(),
        }
    }
}

impl LayoutExt for RemoteCarets {
    fn layout_mut(&mut self) -> &mut LayoutData {
        &mut self.element.layout
    }
}

impl ContainerExt for RemoteCarets {}

impl KeyExt for RemoteCarets {
    fn key_mut(&mut self) -> &mut DiffKey {
        &mut self.key
    }
}

#[derive(PartialEq)]
struct RemoteCaretsElement {
    layout: LayoutData,
    holder: ParagraphHolder,
    text: String,
    marks: Vec<RemoteMark>,
}

/// Selections are this opaque over the text.
const SELECTION_ALPHA: u8 = 0x48;
const CARET_W: f32 = 2.;
const TAG_FONT: f32 = 11.;
const TAG_PAD_X: f32 = 4.;
const TAG_PAD_Y: f32 = 1.;

impl ElementExt for RemoteCaretsElement {
    fn changed(&self, other: &Rc<dyn ElementExt>) -> bool {
        (other.as_ref() as &dyn Any)
            .downcast_ref::<Self>()
            .is_none_or(|other| self != other)
    }

    fn diff(&self, other: &Rc<dyn ElementExt>) -> DiffModifies {
        let Some(other) = (other.as_ref() as &dyn Any).downcast_ref::<Self>() else {
            return DiffModifies::all();
        };
        let mut diff = DiffModifies::empty();
        if self.layout != other.layout {
            diff.insert(DiffModifies::LAYOUT);
        }
        if self.holder != other.holder || self.text != other.text || self.marks != other.marks {
            diff.insert(DiffModifies::STYLE);
        }
        diff
    }

    fn layout(&'_ self) -> Cow<'_, LayoutData> {
        Cow::Borrowed(&self.layout)
    }

    fn is_point_inside(&self, _context: EventMeasurementContext) -> bool {
        false
    }

    fn render(&self, context: RenderContext) {
        let holder = self.holder.0.borrow();
        let Some(inner) = holder.as_ref() else {
            return;
        };
        let paragraph = &inner.paragraph;
        let scale = context.scale_factor as f32;
        let area = context.layout_node.area;
        let at = |r: SkRect| r.with_offset((area.min_x(), area.min_y()));

        let fill = |color: Color| {
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            paint.set_style(PaintStyle::Fill);
            paint.set_color(color);
            paint
        };

        // Selections first: carets and tags go over every selection.
        for mark in &self.marks {
            let Some((from, to)) = mark.selection else {
                continue;
            };
            let (r, g, b) = mark.color;
            let paint = fill(Color::from_argb(SELECTION_ALPHA, r, g, b));
            let rects = paragraph.get_rects_for_range(
                from..to,
                RectHeightStyle::Max,
                RectWidthStyle::Tight,
            );
            for rect in rects {
                context.canvas.draw_rect(at(rect.rect), &paint);
            }
        }

        let align = context.text_style_state.text_align;
        for mark in &self.marks {
            let Some(col) = mark.caret else {
                continue;
            };
            let (r, g, b) = mark.color;
            let color = Color::from_rgb(r, g, b);
            let caret = paragraph.cursor_rect(&self.text, col, align);
            let caret = at(SkRect::new(
                caret.left,
                caret.top,
                caret.left + CARET_W * scale,
                caret.bottom,
            ));
            context.canvas.draw_rect(caret, &fill(color));

            match &mark.tag {
                Some(name) => self.draw_tag(&context, name, color, caret, scale),
                // A small flag on top says it isn't ours.
                None => {
                    let s = 3. * scale;
                    let flag = SkRect::new(
                        caret.left - s / 2. + CARET_W * scale / 2.,
                        caret.top - s,
                        caret.left + s * 1.5,
                        caret.top + s / 2.,
                    );
                    context.canvas.draw_rect(flag, &fill(color));
                }
            }
        }
    }
}

impl RemoteCaretsElement {
    /// The name in a pill sitting on the caret's top.
    fn draw_tag(
        &self,
        context: &RenderContext,
        name: &str,
        color: Color,
        caret: SkRect,
        scale: f32,
    ) {
        let mut text_style = TextStyle::new();
        text_style.set_font_size(TAG_FONT * scale);
        text_style.set_font_families(&context.text_style_state.font_families);
        text_style.set_color(Color::WHITE);
        let mut paragraph_style = ParagraphStyle::default();
        paragraph_style.set_text_style(&text_style);
        paragraph_style.set_max_lines(1);
        let mut builder = ParagraphBuilder::new(&paragraph_style, &*context.font_collection);
        builder.push_style(&text_style);
        builder.add_text(name);
        let mut text = builder.build();
        text.layout(f32::MAX);

        let (pad_x, pad_y) = (TAG_PAD_X * scale, TAG_PAD_Y * scale);
        let width = text.max_intrinsic_width() + pad_x * 2.;
        let height = text.height() + pad_y * 2.;
        let pill = SkRect::new(
            caret.left,
            caret.top - height,
            caret.left + width,
            caret.top,
        );
        let radius = 3. * scale;
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_color(color);
        context
            .canvas
            .draw_rrect(RRect::new_rect_xy(pill, radius, radius), &paint);
        text.paint(context.canvas, (pill.left + pad_x, pill.top + pad_y));
    }
}
