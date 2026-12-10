//! Voice messages (Android): hold the mic to record, release to send, slide
//! left to cancel. The recording bar covers the text field meanwhile.

use std::time::{Duration, Instant};

use freya::prelude::*;

use crate::utils::const_values::AppColors;
use crate::utils::media::format_media_duration;

/// Sliding this far left cancels the recording.
const CANCEL_PX: f32 = 100.;
/// Shorter holds are taps: nothing is sent.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const MIN_MS: u64 = 700;

/// The finger on the mic.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Hold {
    pub since: Instant,
    pub start_x: f64,
    /// How far left the finger slid (≤ 0).
    pub dx: f32,
    /// The recorder runs (it starts asynchronously).
    pub started: bool,
}

/// Where a slide of `dx` stands: `true` once it cancels.
pub(super) fn slide_cancels(dx: f32) -> bool {
    dx <= -CANCEL_PX
}

/// The recording state, its handlers and the composer's scope (the start
/// outlives the button's handler).
#[derive(Clone, Copy, PartialEq)]
pub(super) struct VoiceRecorder {
    pub hold: State<Option<Hold>>,
    scope: ScopeId,
}

pub(super) fn use_voice_recorder() -> VoiceRecorder {
    let hold = use_state(|| None);
    let scope = use_hook(current_scope_id);
    // Leaving the room mid-recording drops it.
    use_drop(|| {
        #[cfg(target_os = "android")]
        tokio::spawn(crate::android::audio::stop_recording(true));
    });
    VoiceRecorder { hold, scope }
}

impl VoiceRecorder {
    fn press(mut self, x: f64) {
        if self.hold.peek().is_some() {
            return;
        }
        self.hold.set(Some(Hold {
            since: Instant::now(),
            start_x: x,
            dx: 0.,
            started: false,
        }));
        #[cfg(target_os = "android")]
        spawn_in_scope(
            async move {
                use crate::utils::haptics::{self, Haptic};
                let started = crate::android::audio::start_recording().await;
                let current = *self.hold.peek();
                match current {
                    Some(hold) if started => {
                        haptics::play(Haptic::HeavyClick);
                        self.hold.set(Some(Hold {
                            since: Instant::now(),
                            started: true,
                            ..hold
                        }));
                    }
                    // No permission (asked for) or the recorder failed.
                    Some(_) => self.hold.set(None),
                    // Released before the recorder started.
                    None if started => {
                        tokio::spawn(crate::android::audio::stop_recording(true));
                    }
                    None => {}
                }
            },
            self.scope,
        );
    }

    fn moved(mut self, x: f64) {
        let current = *self.hold.peek();
        let Some(hold) = current else { return };
        let dx = ((x - hold.start_x) as f32).min(0.);
        if slide_cancels(dx) {
            self.hold.set(None);
            crate::utils::haptics::play(crate::utils::haptics::Haptic::Tick);
            if hold.started {
                stop(None);
            }
        } else if dx != hold.dx {
            self.hold.set(Some(Hold { dx, ..hold }));
        }
    }

    fn release(mut self, target: Target) {
        let current = *self.hold.peek();
        let Some(hold) = current else { return };
        self.hold.set(None);
        if hold.started {
            stop(Some(target));
        }
    }
}

/// Where a voice message goes: a room, and maybe one of its threads.
pub(super) type Target = (String, Option<String>);

/// Stops the recorder; sends the clip to `target` when given.
fn stop(target: Option<Target>) {
    #[cfg(target_os = "android")]
    tokio::spawn(async move {
        let Some(recording) = crate::android::audio::stop_recording(target.is_none()).await else {
            return;
        };
        let Some((room_id, thread_root)) = target else {
            return;
        };
        if recording.duration_ms < MIN_MS {
            tracing::info!(
                ms = recording.duration_ms,
                "voice message too short: dropped"
            );
            return;
        }
        let mut waveform = crate::utils::media::downsample_waveform(&recording.amplitudes);
        // Some recorders report no levels (all zeros): read them from the clip.
        if waveform.iter().all(|&v| v == 0)
            && let Some(decoded) = crate::android::audio::waveform(recording.bytes.clone()).await
        {
            waveform = decoded;
        }
        crate::utils::media::send_voice(
            &room_id,
            thread_root.as_deref(),
            recording.bytes,
            recording.duration_ms,
            waveform,
        )
        .await;
    });
    #[cfg(not(target_os = "android"))]
    let _ = target;
}

/// The round mic button: press and hold.
pub(super) fn mic_button(
    recorder: VoiceRecorder,
    target: Target,
    opacity: f32,
    c: AppColors,
) -> Element {
    let holding = recorder.hold.read().is_some();
    let scale = if holding { 1.2 } else { 0.6 + 0.4 * opacity };
    rect()
        .key("mic")
        .opacity(opacity)
        .scale((scale, scale))
        .width(Size::px(48.))
        .height(Size::px(48.))
        .corner_radius(24.)
        .center()
        .background(if holding { c.error } else { c.primary })
        .on_pointer_down(move |e: Event<PointerEventData>| recorder.press(e.global_location().x))
        .on_global_pointer_move(move |e: Event<PointerEventData>| {
            recorder.moved(e.global_location().x)
        })
        .on_global_pointer_up(move |_| recorder.release(target.clone()))
        .child(
            SvgViewer::new(freya_icons::lucide::mic())
                .color(c.on_primary)
                .width(Size::px(22.))
                .height(Size::px(22.)),
        )
        .into_element()
}

/// Over the text field while recording: a pulsing dot, the time, and
/// "‹ Slide to cancel" following the finger.
#[derive(PartialEq)]
pub(super) struct RecordingBar {
    pub hold: Hold,
    pub c: AppColors,
}

impl Component for RecordingBar {
    fn render(&self) -> impl IntoElement {
        let c = self.c;
        let mut tick = use_state(|| 0u64);
        use_hook(move || {
            spawn(async move {
                loop {
                    timer(Duration::from_millis(100)).await;
                    *tick.write() += 1;
                }
            })
        });
        let _ = tick.read();
        let elapsed = if self.hold.started {
            self.hold.since.elapsed()
        } else {
            Duration::ZERO
        };
        let pulse = 0.35 + 0.65 * (elapsed.as_secs_f32() * std::f32::consts::PI).cos().abs();
        let hint_opacity = 1. - (self.hold.dx / -CANCEL_PX).clamp(0., 1.) * 0.7;
        rect()
            .position(Position::new_absolute().top(0.).left(0.))
            // Above the text field's lines, nested deeper (layers add up).
            .layer(50)
            .width(Size::percent(100.))
            .height(Size::percent(100.))
            .background(c.surface_container)
            .horizontal()
            .content(Content::Flex)
            .cross_align(Alignment::Center)
            .padding(Gaps::new(0., 16., 0., 16.))
            .spacing(10.)
            .child(
                rect()
                    .width(Size::px(10.))
                    .height(Size::px(10.))
                    .corner_radius(5.)
                    .background(c.error)
                    .opacity(pulse),
            )
            .child(
                label()
                    .text(format_media_duration(elapsed))
                    .font_size(16.)
                    .color(c.on_surface),
            )
            .child(
                rect()
                    .width(Size::flex(1.))
                    .main_align(Alignment::End)
                    .horizontal()
                    .offset_x(self.hold.dx)
                    .opacity(hint_opacity)
                    .child(
                        label()
                            .text("‹ Slide to cancel")
                            .font_size(14.)
                            .color(c.on_surface_muted),
                    ),
            )
            .into_element()
    }
}

#[cfg(test)]
mod tests {
    use super::slide_cancels;

    #[test]
    fn cancels_past_the_threshold_only() {
        assert!(!slide_cancels(0.));
        assert!(!slide_cancels(-99.));
        assert!(slide_cancels(-100.));
        assert!(slide_cancels(-250.));
    }
}
