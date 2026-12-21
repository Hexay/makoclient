//! Sounds that repeat, and change and move while they play.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// How a repeating sound is heard now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub at: Option<[f64; 3]>,
    pub volume: f32,
    pub pitch: f32,
}

#[derive(Debug, Default)]
struct Shared {
    at: [AtomicU64; 3],
    volume: AtomicU32,
    pitch: AtomicU32,
    held: AtomicBool,
    stopped: AtomicBool,
    ended: AtomicBool,
}

impl Shared {
    fn store(&self, tone: Tone) {
        for (slot, value) in self.at.iter().zip(tone.at.unwrap_or_default()) {
            slot.store(value.to_bits(), Ordering::Relaxed);
        }
        self.volume.store(tone.volume.to_bits(), Ordering::Relaxed);
        self.pitch.store(tone.pitch.to_bits(), Ordering::Relaxed);
    }
}

/// A repeating sound. Ends when dropped.
#[derive(Debug)]
pub struct Looped(Arc<Shared>);

impl Looped {
    pub(crate) fn new(tone: Tone) -> (Self, Playing) {
        let shared = Arc::new(Shared::default());
        shared.store(tone);
        (Self(shared.clone()), Playing(shared))
    }

    pub fn set(&self, tone: Tone) {
        self.0.store(tone);
    }

    /// Keeps it silent at its place for as long as the game is paused.
    pub fn hold(&self, held: bool) {
        self.0.held.store(held, Ordering::Relaxed);
    }

    /// Whether it could not be played, or was stopped from outside.
    pub fn ended(&self) -> bool {
        self.0.ended.load(Ordering::Relaxed)
    }
}

impl Drop for Looped {
    fn drop(&mut self) {
        self.0.stopped.store(true, Ordering::Relaxed);
    }
}

/// The side of the mixer. Dropping it tells the owner that the sound ended.
#[derive(Debug)]
pub struct Playing(Arc<Shared>);

impl Playing {
    pub(crate) fn tone(&self) -> Tone {
        let float = |slot: &AtomicU32| f32::from_bits(slot.load(Ordering::Relaxed));
        let at = [0, 1, 2].map(|i| f64::from_bits(self.0.at[i].load(Ordering::Relaxed)));
        Tone {
            at: Some(at),
            volume: float(&self.0.volume),
            pitch: float(&self.0.pitch),
        }
    }

    pub(crate) fn held(&self) -> bool {
        self.0.held.load(Ordering::Relaxed)
    }

    pub(crate) fn stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Relaxed)
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.ended.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::{Category, Volumes};
    use crate::decode::Sample;
    use crate::mixer::{Mixer, Spatial, Voice};

    const TONE: Tone = Tone {
        at: None,
        volume: 0.5,
        pitch: 1.0,
    };

    fn playing(tone: Tone, spatial: Option<Spatial>) -> (Mixer, Looped) {
        let sample = Arc::new(Sample {
            rate: 48_000,
            channels: 1,
            data: vec![16_384; 10],
        });
        let (looped, playing) = Looped::new(tone);
        let voice = Voice::sample(sample, 48_000, 1.0, 1.0, Category::Block, spatial)
            .repeating(playing, [1.0, 1.0]);
        let mut mixer = Mixer::new(48_000, Arc::new(Volumes::default()));
        assert!(mixer.add(voice));
        (mixer, looped)
    }

    fn render(mixer: &mut Mixer) -> Vec<f32> {
        let mut out = vec![0.0; 128];
        mixer.render(&mut out, 2);
        out
    }

    #[test]
    fn it_repeats_without_a_gap_until_dropped() {
        let (mut mixer, looped) = playing(TONE, None);
        let first = render(&mut mixer);
        assert!(first.iter().all(|v| (v - 0.25).abs() < 1e-6));
        drop(looped);
        let fading = render(&mut mixer);
        assert!(fading[0] > 0.0 && fading[127].abs() < 1e-6);
        assert_eq!(mixer.active(), 0);
    }

    #[test]
    fn its_volume_changes_while_it_plays() {
        let (mut mixer, looped) = playing(TONE, None);
        render(&mut mixer);
        looped.set(Tone {
            volume: 1.0,
            ..TONE
        });
        render(&mut mixer);
        assert!((render(&mut mixer)[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn it_moves_and_can_be_heard_from_any_distance() {
        let right = Tone {
            at: Some([-500.0, 0.0, 0.0]),
            ..TONE
        };
        let everywhere = Spatial {
            pos: [0.0; 3],
            range: f32::INFINITY,
        };
        let (mut mixer, looped) = playing(right, Some(everywhere));
        let out = render(&mut mixer);
        assert!(out[1] > 0.2 && out[0].abs() < 1e-6);
        looped.set(Tone {
            at: Some([500.0, 0.0, 0.0]),
            ..TONE
        });
        render(&mut mixer);
        let out = render(&mut mixer);
        assert!(out[0] > 0.2 && out[1].abs() < 1e-6);
    }

    #[test]
    fn it_falls_silent_while_held_and_goes_on_after() {
        let (mut mixer, looped) = playing(TONE, None);
        render(&mut mixer);
        looped.hold(true);
        render(&mut mixer);
        assert!(render(&mut mixer).iter().all(|v| *v == 0.0));
        assert!(!looped.ended());
        looped.hold(false);
        render(&mut mixer);
        assert!((render(&mut mixer)[0] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn the_owner_learns_that_it_was_stopped() {
        let (mut mixer, looped) = playing(TONE, None);
        assert!(!looped.ended());
        mixer.stop_matching(None, None);
        assert!(looped.ended());
    }
}
