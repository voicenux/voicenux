//! Settings. They live in `~/.config/voicenux/config.toml`, but people change them in the
//! app, never in the file.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::soundboard::PlayMode;
use crate::voice::BlockDef;

pub fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("voicenux")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Selected voice.
    pub voice: String,
    pub voice_on: bool,
    pub hear_myself: bool,
    pub background: bool,
    /// Node name of the microphone, None for the system default.
    pub input: Option<String>,
    /// Record from EasyEffects when it works on the same microphone.
    pub easyeffects: bool,
    /// Node name of the headphones for "Hear myself", None for the system default.
    pub output: Option<String>,
    pub input_gain_db: f32,
    pub mic_volume_db: f32,
    pub monitor_volume: f32,
    pub noise_suppression: bool,
    pub gate: bool,
    pub gate_db: f32,
    pub low_latency: bool,
    pub hear_sounds: bool,
    /// A short sound in your headphones when a switch turns on or off.
    pub switch_sounds: bool,
    /// How loud those are, 0 to 1. Half is a little quieter than the sounds of the soundboard.
    pub switch_volume: f32,
    pub sound_volume: f32,
    /// What a click on a sound does, for the sounds without a mode of their own.
    pub sound_mode: PlayMode,
    /// The soundboard shows its sounds by name, not in the order you gave them.
    pub sounds_by_name: bool,
    /// Others do not hear you while a sound of the soundboard plays.
    pub mute_for_sounds: bool,
    pub favorites: Vec<String>,
    /// Voice folders by name, in the order of their tiles.
    pub voice_folders: Vec<String>,
    /// The folder of each voice that is in one, by voice id.
    pub voice_folder: BTreeMap<String, String>,
    /// Your own order of the voices, once you moved one. Until then: favorites, your own voices,
    /// then the built-in ones.
    pub voice_order: Vec<String>,
    /// The voice page shows the voices by name, not in your order.
    pub voices_by_name: bool,
    /// Changed settings of built-in voices, by voice id.
    pub tweaks: BTreeMap<String, Vec<BlockDef>>,
    /// Shortcuts by action name, in the portal's trigger syntax ("CTRL+ALT+v").
    pub shortcuts: BTreeMap<String, String>,
    /// The user has set up shortcuts once, so they are bound at every start.
    pub shortcuts_on: bool,
    pub close_to_tray: bool,
    /// A plain one-color tray icon instead of the blue logo. It had another name up to 0.5,
    /// when it was off by default, so older settings take the new default.
    pub tray_plain: bool,
    /// The sidebar shows a button to buy me a coffee.
    pub coffee: bool,
    /// AI voices run on the processor, for computers without a graphics card for the AI.
    pub ai_cpu: bool,
    pub autostart: bool,
    /// "system", "light" or "dark".
    pub appearance: String,
    pub onboarded: bool,
    /// Pages that showed their tips, see `ui::tour`.
    pub tours: Vec<String>,
    pub default_mic: bool,
    /// The microphone that was the default before Voicenux took over.
    pub previous_default: Option<String>,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    /// The page the window showed last.
    pub page: String,
    /// How Find sounds sorts: "suggested", "views", "likes", "newest" or "az".
    pub sound_sort: String,
    /// How loud Find sounds plays them.
    pub find_volume: f32,
    /// Other apps on this computer may control Voicenux, see `src/api.rs`.
    pub api: bool,
    /// Only apps you allowed may: Voicenux asks the first time an app wants to.
    pub api_ask: bool,
    /// The apps you allowed.
    pub api_apps: Vec<ApiApp>,
    /// The voice changes while you drag a slider of it, not only when you let go.
    pub live_sliders: bool,
    /// The mouse wheel moves the slider under the pointer.
    pub wheel_sliders: bool,
    /// Random voice picks out of your favorites.
    pub random_favorites: bool,
    /// The voice page shows Random voice.
    pub random_voice_button: bool,
    /// The note that Discord may filter out sounds was read.
    pub discord_tip: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            voice: "baby".into(),
            voice_on: true,
            hear_myself: false,
            background: true,
            input: None,
            easyeffects: true,
            output: None,
            input_gain_db: 0.0,
            mic_volume_db: 0.0,
            monitor_volume: 0.8,
            noise_suppression: false,
            gate: false,
            gate_db: -50.0,
            low_latency: false,
            hear_sounds: true,
            switch_sounds: true,
            switch_volume: 0.5,
            sound_volume: 0.8,
            sound_mode: PlayMode::Restart,
            sounds_by_name: false,
            mute_for_sounds: false,
            favorites: Vec::new(),
            voice_folders: Vec::new(),
            voice_folder: BTreeMap::new(),
            voice_order: Vec::new(),
            voices_by_name: false,
            tweaks: BTreeMap::new(),
            shortcuts: BTreeMap::new(),
            shortcuts_on: false,
            close_to_tray: true,
            tray_plain: true,
            coffee: true,
            ai_cpu: false,
            autostart: false,
            appearance: "system".into(),
            onboarded: false,
            tours: Vec::new(),
            default_mic: false,
            previous_default: None,
            width: 1180,
            height: 760,
            maximized: false,
            page: "voices".into(),
            sound_sort: "suggested".into(),
            find_volume: 0.5,
            api: true,
            api_ask: true,
            api_apps: Vec::new(),
            live_sliders: true,
            wheel_sliders: true,
            random_favorites: false,
            random_voice_button: true,
            discord_tip: false,
        }
    }
}

/// An app you allowed to control Voicenux, see `api::Peer`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApiApp {
    /// The program, and the script when it is one.
    pub key: String,
    /// What Settings shows.
    pub name: String,
}

impl Config {
    pub fn path() -> PathBuf {
        config_dir().join("config.toml")
    }

    pub fn load() -> Self {
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => Self::parse(&text),
            Err(_) => Self::default(),
        }
    }

    fn parse(text: &str) -> Self {
        let mut c: Self = toml::from_str(text).unwrap_or_else(|e| {
            log::warn!("config.toml is broken, using defaults: {e}");
            Self::default()
        });
        // 0.3.0 kept an app once more for every click on Allow.
        let mut seen = HashSet::new();
        c.api_apps.retain(|a| seen.insert(a.key.clone()));
        c
    }

    pub fn save(&self) {
        let dir = config_dir();
        let tmp = dir.join("config.toml.tmp");
        let result = std::fs::create_dir_all(&dir)
            .map_err(anyhow::Error::from)
            .and_then(|_| Ok(toml::to_string_pretty(self)?))
            .and_then(|text| Ok(std::fs::write(&tmp, text)?))
            .and_then(|_| Ok(std::fs::rename(&tmp, Self::path())?));
        if let Err(e) = result {
            log::error!("could not save settings: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut c = Config::default();
        c.favorites.push("robot".into());
        c.tweaks.insert("baby".into(), vec![BlockDef::new("pitch")]);
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), c);
    }

    #[test]
    fn old_files_still_load() {
        let c: Config = toml::from_str("voice = \"robot\"\nunknown = 1\n").unwrap();
        assert_eq!(c.voice, "robot");
        assert!(c.voice_on);
        // On, but an app still needs your OK.
        assert!(c.api && c.api_ask);
        // The plain tray icon was off by default up to 0.5, and every file kept that.
        assert!(Config::parse("tray_mono = false\n").tray_plain);
    }

    #[test]
    fn an_app_is_allowed_once() {
        let app = "[[api_apps]]\nkey = \"/usr/bin/curl\"\nname = \"curl\"\n\n";
        assert_eq!(Config::parse(&app.repeat(3)).api_apps.len(), 1);
    }
}
