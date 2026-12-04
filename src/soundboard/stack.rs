//! Stacks: sounds made of other sounds, one after another and over each other, like clips on the
//! timeline of a video editor. A stack plays as one sound: its parts are mixed into one first.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{RATE, SoundData};

/// The most lanes a stack has: sounds that play at the same time.
pub const LANES: u32 = 6;

/// One sound in a stack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// The sound it plays, by id.
    pub sound: String,
    /// Its lane, from the top. Clips on other lanes play at the same time.
    #[serde(default)]
    pub lane: u32,
    /// When it starts in the stack, in seconds.
    #[serde(default)]
    pub at: f32,
    /// The part of the sound it plays, in seconds of all of it.
    #[serde(default)]
    pub from: f32,
    pub to: f32,
    #[serde(default = "super::full")]
    pub volume: f32,
}

impl Clip {
    pub fn len(&self) -> f32 {
        (self.to - self.from).max(0.0)
    }

    /// When it ends in the stack.
    pub fn end(&self) -> f32 {
        self.at + self.len()
    }

    /// Whether it plays at some time in `at..end` on `lane`.
    pub fn overlaps(&self, lane: u32, at: f32, end: f32) -> bool {
        self.lane == lane && self.at < end - 1e-4 && self.end() > at + 1e-4
    }
}

/// When the last clip ends.
pub fn length(clips: &[Clip]) -> f32 {
    clips.iter().map(Clip::end).fold(0.0, f32::max)
}

/// Mixes the clips into one sound. Each takes the audio of all of its sound, see
/// [`super::load`], and cuts its part out of it, with soft cuts. Ten minutes at most.
pub fn mix(parts: &[(&Clip, &SoundData)]) -> SoundData {
    const MAX: usize = RATE as usize * 600;
    let frame = |s: f32| ((s.max(0.0) * RATE as f32).round() as usize).min(MAX);
    let len = parts.iter().map(|(c, _)| frame(c.end())).max().unwrap_or(0);
    let mut frames = vec![[0.0f32; 2]; len];
    for (clip, data) in parts {
        let part = super::trim(data, clip.from, Some(clip.to));
        let start = frame(clip.at);
        for (out, f) in frames[start.min(len)..].iter_mut().zip(&part.frames) {
            out[0] += f[0] * clip.volume;
            out[1] += f[1] * clip.volume;
        }
    }
    SoundData { frames }
}

/// Loads the sounds of a stack and mixes them. Sounds that do not load are left out, with a
/// note in the log. Fails only when none loads.
pub fn render(parts: &[(Clip, super::Sound)]) -> anyhow::Result<Arc<SoundData>> {
    let mut loaded: HashMap<&str, Arc<SoundData>> = HashMap::new();
    let mut error = None;
    for (_, sound) in parts {
        if loaded.contains_key(sound.id.as_str()) {
            continue;
        }
        match super::load(sound) {
            Ok(d) => {
                loaded.insert(&sound.id, d);
            }
            Err(e) => {
                log::warn!("could not load {} for a stack: {e}", sound.id);
                error = Some(e);
            }
        }
    }
    if loaded.is_empty()
        && let Some(e) = error
    {
        return Err(e);
    }
    let mixed: Vec<(&Clip, &SoundData)> =
        parts.iter().filter_map(|(c, s)| Some((c, &**loaded.get(s.id.as_str())?))).collect();
    Ok(Arc::new(mix(&mixed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(lane: u32, at: f32, from: f32, to: f32) -> Clip {
        Clip { sound: "a".into(), lane, at, from, to, volume: 1.0 }
    }

    #[test]
    fn mixes_after_and_over_each_other() {
        let one = SoundData { frames: vec![[0.25, 0.25]; RATE as usize] };
        let (a, b, c) = (clip(0, 0.0, 0.0, 0.5), clip(0, 1.0, 0.0, 1.0), clip(1, 0.25, 0.5, 1.0));
        let parts = [(&a, &one), (&b, &one), (&c, &one)];
        let out = mix(&parts);
        assert_eq!(out.frames.len(), RATE as usize * 2);
        let at = |s: f32| out.frames[(s * RATE as f32) as usize][0];
        assert!((at(0.1) - 0.25).abs() < 1e-6, "only the first");
        assert!((at(0.4) - 0.5).abs() < 1e-6, "the first and the one over it");
        assert!((at(0.6) - 0.25).abs() < 1e-6, "only the one over it");
        assert_eq!(at(0.8), 0.0, "a gap");
        assert!((at(1.5) - 0.25).abs() < 1e-6, "the second");
        // Quieter clips are quieter.
        let soft = Clip { volume: 0.5, ..a.clone() };
        assert!((mix(&[(&soft, &one)]).frames[100][0] - 0.125).abs() < 1e-6);
        assert!(mix(&[]).frames.is_empty());
    }

    #[test]
    fn clips_know_where_they_are() {
        let c = clip(1, 2.0, 0.5, 1.5);
        assert_eq!((c.len(), c.end()), (1.0, 3.0));
        assert!(c.overlaps(1, 2.5, 4.0));
        assert!(!c.overlaps(0, 2.5, 4.0), "another lane");
        assert!(!c.overlaps(1, 3.0, 4.0), "right after it");
        assert!(!c.overlaps(1, 0.0, 2.0), "right before it");
        assert_eq!(length(&[c, clip(0, 0.0, 0.0, 4.0)]), 4.0);
        assert_eq!(length(&[]), 0.0);
    }
}
