//! An audio or voice message: play / pause, the waveform (else a flat
//! track) coloured as it plays, elapsed / total time. A tap on the bar seeks.
//! Android plays in-app (`android::audio`, one clip app-wide); desktop opens
//! the file in the default app.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use freya::prelude::*;
use matrix_sdk::ruma::events::room::MediaSource;

use crate::utils::media::format_media_duration;
use crate::utils::queries::media_source_key;
use crate::utils::use_app_colors;

use super::PressGuard;

const BUTTON: f32 = 36.;
/// The bar's width: the bubble's media width less the button.
const BAR_W: f32 = 180.;
const BAR_H: f32 = 28.;
const BARS: usize = 40;

pub(super) struct AudioMessage {
    pub item_key: String,
    pub source: MediaSource,
    /// Shown for audio files, not for voice messages.
    pub name: Option<String>,
    pub mime: String,
    pub duration_ms: Option<u64>,
    /// MSC1767 amplitudes, 0..=1024.
    pub waveform: Option<Vec<u16>>,
    pub is_me: bool,
    pub guard: PressGuard,
}

impl PartialEq for AudioMessage {
    fn eq(&self, other: &Self) -> bool {
        self.item_key == other.item_key
            && self.name == other.name
            && self.duration_ms == other.duration_ms
            && self.waveform == other.waveform
            && self.is_me == other.is_me
            && media_source_key(&self.source) == media_source_key(&other.source)
    }
}

/// This clip in the player: (position ms, duration ms, playing).
type Playback = Option<(u64, u64, bool)>;

/// `waveform` resampled to `n` bars in 0..=1 (the peak of each slice);
/// empty without a waveform.
pub(super) fn bar_heights(waveform: &[u16], n: usize) -> Vec<f32> {
    if waveform.is_empty() || n == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|i| {
            let start = i * waveform.len() / n;
            let end = ((i + 1) * waveform.len() / n)
                .max(start + 1)
                .min(waveform.len());
            let start = start.min(end - 1);
            let peak = waveform[start..end].iter().copied().max().unwrap_or(0);
            (peak.min(1024) as f32 / 1024.).clamp(0., 1.)
        })
        .collect()
}

/// Where a tap at `x` on a bar `width` wide seeks to, as a fraction.
pub(super) fn seek_fraction(x: f64, width: f32) -> f32 {
    if width <= 0. {
        return 0.;
    }
    (x as f32 / width).clamp(0., 1.)
}

/// The played fraction of the clip.
pub(super) fn played_fraction(position_ms: u64, duration_ms: u64) -> f32 {
    if duration_ms == 0 {
        return 0.;
    }
    (position_ms as f32 / duration_ms as f32).clamp(0., 1.)
}

/// "0:12 / 0:40" once loaded, else the length alone ("0:40").
pub(super) fn time_label(position_ms: Option<u64>, duration_ms: Option<u64>) -> String {
    let fmt = |ms: u64| format_media_duration(Duration::from_millis(ms));
    match (position_ms, duration_ms) {
        (Some(p), Some(d)) if d > 0 => format!("{} / {}", fmt(p), fmt(d)),
        (Some(p), _) => fmt(p),
        (None, Some(d)) => fmt(d),
        (None, None) => String::new(),
    }
}

/// This clip's state in the app's player; re-renders only on its own changes.
fn use_playback(item_key: &str) -> State<Playback> {
    let mut playback = use_state(|| None);
    // A local echo's key becomes its event's: the callback reads the latest.
    let key = use_hook(|| Rc::new(RefCell::new(item_key.to_string())));
    if *key.borrow() != item_key {
        *key.borrow_mut() = item_key.to_string();
    }
    use_hook(move || {
        #[cfg(target_os = "android")]
        crate::utils::bridge_watch(&crate::android::audio::player_state(), move |s| {
            let mine = s.key.as_deref() == Some(key.borrow().as_str());
            let next = mine.then_some((s.position_ms, s.duration_ms, s.playing));
            if *playback.peek() != next {
                playback.set(next);
            }
        });
        #[cfg(not(target_os = "android"))]
        let _ = (&key, &mut playback);
    });
    playback
}

impl Component for AudioMessage {
    fn render(&self) -> impl IntoElement {
        let c = use_app_colors();
        let playback = use_playback(&self.item_key);
        let loading = use_state(|| false);

        let (text, muted, button_bg, button_fg, played_color, rest_color) = if self.is_me {
            (
                c.bubble_me_text,
                c.timestamp_me,
                c.bubble_me_text,
                c.bubble_me_bg,
                c.bubble_me_text,
                c.timestamp_me,
            )
        } else {
            (
                c.bubble_other_text,
                c.on_surface_muted,
                c.primary,
                c.on_primary,
                c.primary,
                c.outline_variant,
            )
        };

        let state = *playback.read();
        let playing = matches!(state, Some((_, _, true)));
        let duration_ms = state
            .map(|(_, d, _)| d)
            .filter(|&d| d > 0)
            .or(self.duration_ms);
        let fraction = state.map_or(0., |(p, _, _)| played_fraction(p, duration_ms.unwrap_or(0)));

        let guard = self.guard;
        let start = Starter {
            item_key: self.item_key.clone(),
            source: self.source.clone(),
            name: self.name.clone().unwrap_or_else(|| "Voice message".into()),
            mime: self.mime.clone(),
            loading,
        };
        let on_toggle = {
            let start = start.clone();
            move |_| {
                if !guard.allows() {
                    return;
                }
                match *playback.peek() {
                    Some((_, _, true)) => player::pause(),
                    Some((_, _, false)) => player::resume(),
                    None => start.play(0),
                }
            }
        };
        let total_ms = duration_ms;
        let on_seek = move |e: Event<PressEventData>| {
            // Desktop plays outside the app: nothing to seek.
            if !cfg!(target_os = "android") || !guard.allows() {
                return;
            }
            let x = match &*e {
                PressEventData::Mouse(m) => m.element_location.x,
                PressEventData::Touch(t) => t.element_location.x,
                _ => return,
            };
            let Some(total) = total_ms else {
                return;
            };
            let to = (seek_fraction(x, BAR_W) as f64 * total as f64) as u64;
            if playback.peek().is_some() {
                player::seek(to);
            } else {
                start.play(to);
            }
        };

        let button = rect()
            .center()
            .width(Size::px(BUTTON))
            .height(Size::px(BUTTON))
            .corner_radius(BUTTON / 2.)
            .background(button_bg)
            .on_press(on_toggle)
            .child(if *loading.read() {
                CircularLoader::new().size(20.).into_element()
            } else {
                SvgViewer::new(if playing {
                    freya_icons::lucide::pause()
                } else {
                    freya_icons::lucide::play()
                })
                .color(button_fg)
                .width(Size::px(18.))
                .height(Size::px(18.))
                .into_element()
            });

        let heights = self
            .waveform
            .as_deref()
            .map(|w| bar_heights(w, BARS))
            .unwrap_or_default();
        let track = if heights.is_empty() {
            // No waveform: a flat track.
            rect()
                .width(Size::px(BAR_W))
                .height(Size::px(4.))
                .corner_radius(2.)
                .background(rest_color)
                .child(
                    rect()
                        .width(Size::px(BAR_W * fraction))
                        .height(Size::fill())
                        .corner_radius(2.)
                        .background(played_color),
                )
                .into_element()
        } else {
            let n = heights.len() as f32;
            rect()
                .horizontal()
                .width(Size::px(BAR_W))
                .height(Size::fill())
                .cross_align(Alignment::Center)
                .main_align(Alignment::SpaceBetween)
                .children(heights.iter().enumerate().map(|(i, h)| {
                    let played = (i as f32 + 0.5) / n <= fraction;
                    rect()
                        .width(Size::px(2.5))
                        .height(Size::px((h * BAR_H).max(3.)))
                        .corner_radius(1.25)
                        .background(if played { played_color } else { rest_color })
                        .into_element()
                }))
                .into_element()
        };
        let bar = rect()
            .width(Size::px(BAR_W))
            .height(Size::px(BAR_H))
            .main_align(Alignment::Center)
            .on_press(on_seek)
            .child(track);

        let time = time_label(state.map(|(p, _, _)| p), duration_ms);
        rect()
            .vertical()
            .spacing(2.)
            .maybe_child(self.name.clone().map(|name| {
                label()
                    .text(name)
                    .max_lines(1)
                    .text_overflow(TextOverflow::Ellipsis)
                    .width(Size::px(BUTTON + 10. + BAR_W))
                    .font_size(14.)
                    .color(text)
            }))
            .child(
                rect()
                    .horizontal()
                    .cross_align(Alignment::Center)
                    .spacing(10.)
                    .child(button)
                    .child(
                        rect()
                            .vertical()
                            .child(bar)
                            .child(label().text(time).font_size(11.).color(muted)),
                    ),
            )
    }
}

/// Loads the clip and plays it (Android); opens the file (desktop).
#[derive(Clone)]
struct Starter {
    item_key: String,
    source: MediaSource,
    name: String,
    mime: String,
    loading: State<bool>,
}

impl Starter {
    fn play(&self, position_ms: u64) {
        #[cfg(target_os = "android")]
        {
            use freya_query::prelude::QueryCapability;
            // Desktop opens the file by name and type.
            let _ = (&self.name, &self.mime);
            let mut loading = self.loading;
            if *loading.peek() {
                return;
            }
            loading.set(true);
            let (key, item_key) = (media_source_key(&self.source), self.item_key.clone());
            spawn(async move {
                let bytes = crate::utils::queries::FetchMediaContent.run(&key).await;
                loading.set(false);
                match bytes {
                    Ok(bytes) => crate::android::audio::play(item_key, bytes, position_ms),
                    Err(()) => tracing::warn!("audio message: download failed"),
                }
            });
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (position_ms, &self.item_key, self.loading);
            crate::utils::media::open(&self.source, self.name.clone(), self.mime.clone());
        }
    }
}

/// The app's player; nothing to control on desktop (the file opens outside).
mod player {
    #[cfg(target_os = "android")]
    pub use crate::android::audio::{pause, seek};

    #[cfg(target_os = "android")]
    pub fn resume() {
        crate::android::audio::resume(None);
    }

    #[cfg(not(target_os = "android"))]
    pub fn pause() {}
    #[cfg(not(target_os = "android"))]
    pub fn resume() {}
    #[cfg(not(target_os = "android"))]
    pub fn seek(_position_ms: u64) {}
}

#[cfg(test)]
mod tests {
    use super::{bar_heights, played_fraction, seek_fraction, time_label};

    #[test]
    fn bars_resample_to_the_peak_of_each_slice() {
        assert!(bar_heights(&[], 40).is_empty());
        assert_eq!(bar_heights(&[0, 1024, 512, 256], 2), vec![1., 0.5]);
        // Fewer samples than bars: each sample repeats.
        assert_eq!(bar_heights(&[1024, 0], 4), vec![1., 1., 0., 0.]);
        assert_eq!(bar_heights(&[2000], 1), vec![1.]);
    }

    #[test]
    fn seek_follows_the_tap_within_the_bar() {
        assert_eq!(seek_fraction(90., 180.), 0.5);
        assert_eq!(seek_fraction(-5., 180.), 0.);
        assert_eq!(seek_fraction(500., 180.), 1.);
        assert_eq!(seek_fraction(10., 0.), 0.);
    }

    #[test]
    fn played_fraction_is_clamped() {
        assert_eq!(played_fraction(5_000, 10_000), 0.5);
        assert_eq!(played_fraction(12_000, 10_000), 1.);
        assert_eq!(played_fraction(1_000, 0), 0.);
    }

    #[test]
    fn time_shows_elapsed_over_total_once_loaded() {
        assert_eq!(time_label(Some(12_000), Some(40_000)), "0:12 / 0:40");
        assert_eq!(time_label(None, Some(40_000)), "0:40");
        assert_eq!(time_label(Some(3_000), None), "0:03");
        assert_eq!(time_label(None, None), "");
    }
}
