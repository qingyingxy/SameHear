//! A sidechain from the post-fader microphone only. No lookahead and no
//! extra delay on speech. The detector never changes the microphone samples.
use crate::{Frame, BLOCK, RATE};

const _: () = assert!(RATE == 48_000 && BLOCK == 480);
// A smoothstep envelope starts and ends with zero slope. The time base
// is the sample clock and does not depend on the WASAPI packet size.
const ATTACK: f64 = 1. / (8 * BLOCK) as f64; // 80 ms
const RELEASE: f64 = 1. / (52 * BLOCK) as f64; // 520 ms
const CANCEL: f64 = 1. / (11 * BLOCK) as f64; // 110 ms after mute / off
const HOLD: usize = 28; // 280 ms, bridges word boundaries

#[derive(Default)]
struct Band {
    low: f32,
    rumble: f32,
    speech: f32,
}

impl Band {
    fn process(&mut self, x: f32) -> f32 {
        // Two high-passes at 135 Hz and a low-pass at 4 kHz. Only the
        // detector uses the filters. Preserve bass in both actual streams.
        self.low += 0.017_52 * (x - self.low);
        let high = x - self.low;
        self.rumble += 0.017_52 * (high - self.rumble);
        self.speech += 0.407_62 * (high - self.rumble - self.speech);
        if x == 0. && self.low.abs().max(self.rumble.abs()).max(self.speech.abs()) < 1e-10 {
            *self = Self::default();
        }
        self.speech
    }
}

#[derive(Default)]
struct Detector {
    bands: [Band; 2],
    total: f32,
    speech: f32,
    music: f32,
    music_avg: f32,
    voice_avg: f32,
    samples: usize,
    noise: f32,
    steady_level: f32,
    steady_ticks: u8,
    recent: u8,
    hold: usize,
}

impl Detector {
    fn observe(&mut self, mic: Frame, music: Frame) -> Option<f32> {
        self.music += music[0] * music[0] + music[1] * music[1];
        for (x, band) in mic.into_iter().zip(&mut self.bands) {
            self.total += x * x;
            let y = band.process(x);
            self.speech += y * y;
        }
        self.samples += 1;
        if self.samples != BLOCK {
            return None;
        }
        self.samples = 0;
        let scale = (2 * BLOCK) as f32;
        let all = std::mem::take(&mut self.total) / scale;
        let music = std::mem::take(&mut self.music) / scale;
        // Measure the actual post-fader bed before attenuation (no feedback).
        // Follow a large fader reduction more quickly than a natural dip.
        // A separate slow depth envelope below still prevents syllable pumping.
        let follow = if music > self.music_avg {
            0.24
        } else if music < 0.20 * self.music_avg {
            0.14
        } else {
            0.055
        };
        self.music_avg += (music - self.music_avg) * follow;
        if self.music_avg < 1e-12 {
            self.music_avg = 0.;
        }
        let band = std::mem::take(&mut self.speech) / scale;
        // A clipped power estimate falls fast in pauses and rises slowly
        // during speech. Bound it so a loud word cannot mask the next one.
        let candidate = band.min(0.000_020);
        self.noise += (candidate - self.noise) * if candidate < self.noise { 0.18 } else { 0.008 };
        let threshold = (self.noise * 5.).max(0.000_008);
        let threshold = if self.hold == 0 {
            threshold
        } else {
            threshold * 0.48
        };
        // Reject hum, broadband hiss and isolated clicks. Three of the
        // last four 10 ms windows must cross the speech-band threshold.
        // A quiet, near-constant tone can sit above the normal noise
        // estimate indefinitely. Reject it after 0.8 s within ~2 dB of a
        // fixed reference. Clear modulation re-arms the normal attack.
        // Never learn loud sustained speech as a new background level.
        if band > 0.000_4 || band < self.steady_level * 0.63 || band > self.steady_level * 1.58 {
            self.steady_level = band;
            self.steady_ticks = 0;
        } else {
            self.steady_ticks = self.steady_ticks.saturating_add(1);
        }
        let hit = band > threshold && band > 0.30 * all && self.steady_ticks < 80;
        self.recent = (self.recent << 1 | u8::from(hit)) & 15;
        if !hit || self.recent.count_ones() < 3 {
            self.hold = self.hold.saturating_sub(1);
            if self.hold == 0 {
                self.voice_avg = 0.;
            }
            return None;
        }
        self.hold = HOLD;
        // Follow the body of a phrase, not every consonant and breath.
        // Only voiced frames refresh this estimate and the attenuation.
        if self.voice_avg == 0. {
            self.voice_avg = all;
        } else {
            self.voice_avg +=
                (all - self.voice_avg) * if all > self.voice_avg { 0.14 } else { 0.035 };
        }
        let relative_db = 10. * (self.music_avg.max(1e-10) / self.voice_avg.max(1e-10)).log10();
        let depth_db = (5.5 + 0.32 * relative_db).clamp(2., 8.);
        Some(1. - 10f32.powf(-depth_db / 20.))
    }
}

pub(crate) struct Ducking {
    enabled: bool,
    detector: Detector,
    gain: f32,
    phase: f64,
    depth: f32,
    target: f32,
    cancelling: bool,
}

impl Default for Ducking {
    fn default() -> Self {
        Self {
            enabled: false,
            detector: Detector::default(),
            gain: 1.,
            phase: 0.,
            depth: 0.,
            target: 0.,
            cancelling: false,
        }
    }
}

impl Ducking {
    pub fn set(&mut self, enabled: bool) {
        if enabled != self.enabled {
            self.enabled = enabled;
            self.cancel();
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn cancel(&mut self) {
        self.detector = Detector::default();
        self.cancelling = true;
    }

    pub fn reset(&mut self) {
        *self = Self {
            enabled: self.enabled,
            ..Self::default()
        };
    }

    pub fn gain(&mut self, mic: Frame, music: Frame) -> f32 {
        if self.enabled {
            if let Some(target) = self.detector.observe(mic, music) {
                if self.phase == 0. {
                    self.depth = target;
                }
                self.target = target;
                self.cancelling = false;
            }
        }
        if self.detector.hold > 0 {
            self.phase = (self.phase + ATTACK).min(1.);
            // Change depth slowly on a sustained phrase. A new phrase with a
            // different level can interrupt recovery without a discontinuity.
            self.depth += (self.target - self.depth) / 7200.;
        } else if self.phase > 0. {
            let step = if self.cancelling { CANCEL } else { RELEASE };
            self.phase = (self.phase - step).max(0.);
        } else {
            self.gain = 1.;
            return self.gain;
        }
        let t = self.phase as f32;
        self.gain = 1. - self.depth * t * t * (3. - 2. * t);
        self.gain
    }

    pub fn reduction_db(&self) -> f32 {
        -20. * self.gain.log10()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mixer;

    fn tone(i: usize, freq: f32) -> f32 {
        (std::f32::consts::TAU * (i % RATE as usize) as f32 * freq / RATE as f32).sin()
    }

    #[test]
    fn relative_levels_drive_depth_and_music_rejoins_smoothly() {
        for (volume, min, max) in [(0.01, 1.98, 2.03), (0.1, 5.45, 5.55), (0.4, 7.95, 8.01)] {
            let mut d = Ducking::default();
            d.set(true);
            let mut previous = 1.;
            let mut depth = 0.;
            for i in 0..3 * RATE as usize {
                let voice = if i < 2 * RATE as usize {
                    0.1 * tone(i, 400.)
                } else {
                    0.
                };
                let k = d.gain([voice; 2], [volume * tone(i, 700.); 2]);
                assert!((k - previous).abs() < 0.00024);
                if i == 2 * RATE as usize {
                    depth = d.reduction_db();
                    assert!((min..=max).contains(&depth), "{volume} => {depth}");
                }
                if i > 2 * RATE as usize + 30 * BLOCK {
                    assert!(k >= previous);
                }
                previous = k;
            }
            assert_eq!(previous, 1.);
            println!("music amp {volume:.2}, voice amp .10: {depth:.3} dB duck");
        }
    }

    #[test]
    fn mid_phrase_fader_changes_track_the_new_ratio_without_steps() {
        let mut d = Ducking::default();
        d.set(true);
        let mut last = 1.;
        for i in 0..6 * RATE as usize {
            let loud = (2 * RATE as usize..4 * RATE as usize).contains(&i);
            let a = if loud { 0.4 } else { 0.01 };
            let k = d.gain([0.1 * tone(i, 400.); 2], [a * tone(i, 700.); 2]);
            if i > RATE as usize {
                assert!((k - last).abs() < 0.00007);
            }
            last = k;
            if i.is_multiple_of(RATE as usize) && i > 0 {
                println!("t={} s depth={:.3} dB", i / RATE as usize, d.reduction_db());
                if i == 3 * RATE as usize {
                    assert!(d.reduction_db() > 7.8);
                }
                if i == RATE as usize || i == 5 * RATE as usize {
                    assert!(d.reduction_db() < 2.18);
                }
            }
        }
    }

    #[test]
    fn smooth_attack_holds_through_short_breaks_and_recovers() {
        let mut duck = Ducking::default();
        duck.set(true);
        let mut previous = 1.;
        for i in 0..200 * BLOCK {
            let tick = i / BLOCK;
            let speaking = tick < 30 || (50..80).contains(&tick);
            let mic = if speaking { 0.08 * tone(i, 290.) } else { 0. };
            let now = duck.gain([mic; 2], [0.09; 2]);
            assert!((0.398..=1.).contains(&now));
            assert!((now - previous).abs() < 0.00024);
            if !(2..170).contains(&tick) {
                assert_eq!(now, 1.);
            }
            if (12..108).contains(&tick) {
                assert!((0.435..0.49).contains(&now), "gain {now}, tick {tick}");
            }
            if tick >= 111 {
                assert!(now >= previous);
            }
            previous = now;
        }
    }

    #[test]
    fn hiss_rumble_clicks_and_silence_do_not_duck_music() {
        let mut duck = Ducking::default();
        duck.set(true);
        let mut rand = 17_u32;
        for i in 0..6 * RATE as usize {
            rand = rand.wrapping_mul(1664525).wrapping_add(1013904223);
            let x = match i / RATE as usize {
                0 => 0.15 * tone(i, 60.),
                1 => 0.001 * tone(i, 250.),
                2 => {
                    if i.is_multiple_of(7 * BLOCK) {
                        1.
                    } else {
                        0.
                    }
                }
                3 => 0.1 * tone(i, 11000.),
                4 => (rand as i32 as f32) * 1e-11,
                _ => 0.,
            };
            assert_eq!(duck.gain([x; 2], [0.09; 2]), 1., "at sample {i}");
        }
    }

    #[test]
    fn quiet_stationary_background_after_speech_does_not_hold_music_down() {
        let mut duck = Ducking::default();
        duck.set(true);
        for i in 0..(4 * RATE as usize) {
            let voice = if i < RATE as usize {
                0.18 * tone(i, 310.)
            } else {
                0.
            };
            let steady = 0.018 * tone(i, 380.);
            duck.gain([voice + steady; 2], [0.2; 2]);
            if i == RATE as usize / 2 {
                assert!(duck.reduction_db() > 5.9);
            }
        }
        assert!(
            duck.reduction_db() < 0.1,
            "residual {:.2} dB",
            duck.reduction_db()
        );
        for i in 0..15 * BLOCK {
            duck.gain([0.08 * tone(i, 240.) + 0.018 * tone(i, 380.); 2], [0.2; 2]);
        }
        assert!(duck.reduction_db() > 5.9);
    }

    #[test]
    fn disable_or_mute_cancels_hold_without_a_gain_step() {
        let mut duck = Ducking::default();
        for mode in 0..2 {
            duck.set(true);
            for i in 0..20 * BLOCK {
                duck.gain([tone(i, 400.) * 0.1; 2], [0.15; 2]);
            }
            assert!(duck.reduction_db() > 6.);
            if mode == 0 {
                duck.cancel();
            } else {
                duck.set(false);
            }
            let mut last = duck.gain;
            for _ in 0..12 * BLOCK {
                let gain = duck.gain([if mode == 0 { 0. } else { 0.1 }; 2], [0.15; 2]);
                assert!(gain >= last && gain - last < 0.00018);
                last = gain;
            }
            assert_eq!(last, 1.);
        }
    }

    #[test]
    fn only_post_fader_mic_triggers_ducking_and_speech_remains_unmodified() {
        for (enabled, mic) in [(false, 100), (true, 0), (true, 100)] {
            let mut mixer = Mixer::default();
            mixer.gains(100, mic);
            mixer.duck_music(enabled);
            mixer.reset();
            let mut block = [[0.; 2]; BLOCK];
            for n in 0..120 {
                for i in 0..BLOCK {
                    mixer.push_app([0.1, 0.]);
                    mixer.push_mic([0., 0.2 * tone(i, 500.)]);
                }
                assert!(!mixer.render(&mut block).limited);
                if n > 12 {
                    for (i, &[app, voice]) in block.iter().enumerate() {
                        if enabled && mic > 0 {
                            assert!((0.052..0.066).contains(&app));
                        } else {
                            assert_eq!(app, 0.1);
                        }
                        assert_eq!(voice, if mic > 0 { 0.2 * tone(i, 500.) } else { 0. });
                    }
                }
            }
            mixer.clear_mic();
            for _ in 0..14 {
                for _ in 0..BLOCK {
                    mixer.push_app([0.1; 2]);
                }
                mixer.render(&mut block);
            }
            assert!(block.iter().all(|v| *v == [0.1; 2]));
            assert_eq!(mixer.ducking_db(), 0.);
        }
    }
}
