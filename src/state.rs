//! What the app knows and does, apart from how it looks. Widgets call into this and
//! subscribe to changes.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::audio::easyeffects::Use as EasyEffects;
use crate::audio::{Ctl, Device, Engine, Event, RtCmd};
use crate::backup::Part;
use crate::config::Config;
use crate::soundboard::stack::Clip;
use crate::soundboard::{self, Library, PlayMode, SoundData};
use crate::voice::{self, BlockDef, Voice};

/// The realtime id of a preview. Pads count up from 1, so they never get it.
const PREVIEW: u32 = u32::MAX;
/// The realtime id of the sounds of the switches.
const CUE: u32 = u32::MAX - 1;
/// How loud the sounds of the switches are at full volume in Settings, whatever the soundboard
/// volume is.
const CUE_GAIN: f32 = 0.5;
/// How long an app may listen to you at most. Then others hear you again.
const LISTEN_MAX: std::time::Duration = std::time::Duration::from_secs(15);

/// A voice of your own that was deleted, kept with where it was for Undo.
struct GoneVoice {
    token: u64,
    voice: Voice,
    favorite: Option<usize>,
    folder: Option<String>,
    order: Option<usize>,
    /// It was the voice in use.
    current: bool,
}

/// A removed sound, kept with where it was for Undo.
struct GoneSound {
    token: u64,
    pos: usize,
    sound: soundboard::Sound,
}

/// An app listens to your microphone, see [`State::listen`].
struct Listening {
    ring: rtrb::Consumer<f32>,
    heard: Vec<f32>,
    rate: u32,
    /// Moves what was heard out of the ring. None once it ended by itself.
    timer: Option<crate::exec::SourceId>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Another voice was picked.
    Voice,
    /// Settings of a voice changed (tweaks, Voicelab edits).
    VoiceEdited(String),
    /// The list of voices changed (custom voice added or removed).
    Voices,
    Favorites,
    /// Voice changer, hear myself, background or mute.
    Toggles,
    Devices,
    Users,
    Sounds,
    /// Voice folders, or your order of the voices.
    VoiceShelf,
    /// Sounds were removed, with the text for the note. They can come back until it is gone.
    SoundRemoved {
        token: u64,
        ids: Vec<String>,
        title: String,
    },
    /// Voices came in from files, see [`State::import_voices`].
    VoicesImported(Vec<String>),
    /// Voices of your own were deleted, the same way as [`Change::SoundRemoved`].
    VoicesRemoved {
        token: u64,
        ids: Vec<String>,
        title: String,
    },
    Settings,
    /// The engine is up, or failed with a message.
    Engine(Option<String>),
    /// Something changed without a click, worth a short note (shortcut, tray, command line).
    Notice(String),
    /// The API for other apps started, stopped, failed or got a client.
    Api,
    /// An AI voice was picked that is not downloaded yet: the window offers the download.
    AiMissing(String),
    /// An app wants to control Voicenux: the window asks you, see `api::answer`.
    ApiAsk(crate::api::Peer),
}

/// How the API for other apps is doing, for Settings.
#[derive(Clone, Debug, Default)]
pub struct ApiStatus {
    pub running: bool,
    /// Why it could not start.
    pub error: Option<String>,
    /// Apps connected over WebSocket.
    pub clients: usize,
}

pub struct State {
    pub keys: crate::shortcuts::Handle,
    pub config: RefCell<Config>,
    pub voices: RefCell<Vec<Voice>>,
    pub library: RefCell<Library>,
    /// Sounds apps found for a key of their own. Not on the soundboard.
    pub found: RefCell<soundboard::found::Found>,
    pub engine: Engine,
    pub inputs: RefCell<Vec<Device>>,
    pub outputs: RefCell<Vec<Device>>,
    pub active_input: RefCell<Option<Device>>,
    pub active_output: RefCell<Option<Device>>,
    pub users: RefCell<Vec<String>>,
    pub easyeffects: Cell<EasyEffects>,
    pub muted: Cell<bool>,
    listening: RefCell<Option<Listening>>,
    /// What an app heard until its time ran out, with the rate, kept for when it asks.
    heard: RefCell<Option<(Vec<f32>, u32)>>,
    pub ready: Cell<bool>,
    /// A tray icon is there to bring the window back.
    pub tray: Cell<bool>,
    /// Starter sounds are downloading.
    fetching: Cell<bool>,
    /// The last try to download them left some out, likely for being offline.
    starters_failed: Cell<bool>,
    pub api: RefCell<ApiStatus>,
    pub error: RefCell<Option<String>>,
    listeners: RefCell<Vec<Listener>>,
    sounds: RefCell<HashMap<String, Arc<SoundData>>>,
    /// Sounds that decode on a thread of their own, to play when they are done.
    loading: RefCell<HashSet<String>>,
    sound_ids: RefCell<HashMap<String, u32>>,
    /// How long each sound that was played lasts, in seconds, and how often it started, for
    /// the progress on its pad.
    lengths: RefCell<HashMap<String, f32>>,
    starts: RefCell<HashMap<String, u32>>,
    /// Removed sounds and where they were, kept for Undo. Their files go when the note goes.
    trash: RefCell<Vec<GoneSound>>,
    /// Deleted voices of your own, kept for Undo while the note is up.
    voice_trash: RefCell<Vec<GoneVoice>>,
    /// Each deletion gets a fresh token so an old Undo note never clears a newer delete.
    trash_gen: Cell<u64>,
    save_source: RefCell<Option<crate::exec::SourceId>>,
}

pub type St = Rc<State>;
type Listener = Rc<dyn Fn(&Change)>;

/// Whether there are sounds and every one is paused, see [`State::playing_progress`].
pub fn all_paused(playing: &[(String, f32, bool)]) -> bool {
    !playing.is_empty() && playing.iter().all(|(.., paused)| *paused)
}

impl State {
    pub fn new() -> St {
        let mut config = Config::load();
        crate::ai::set_cpu(config.ai_cpu);
        let (tx, rx) = async_channel::unbounded();
        let engine = Engine::start(tx, config.low_latency);
        let mut voices = voice::builtin();
        voices.extend(voice::load_custom(&voice::custom_dir()));
        // A voice can go away in an update: then start with the first one.
        if !voices.iter().any(|v| v.id == config.voice) {
            config.voice = voices[0].id.clone();
        }
        // The model of a voice found online goes with the last voice that used it.
        let tweaked = config.tweaks.values().map(|blocks| Voice { blocks: blocks.clone(), ..voices[0].clone() });
        let used: Vec<&'static crate::ai::Model> = voices
            .iter()
            .cloned()
            .chain(tweaked)
            .flat_map(|v| v.block_values())
            .filter(|b| b.kind == "ai")
            .filter_map(|b| crate::ai::model(*b.values.first()? as usize))
            .collect();
        std::thread::spawn(move || crate::ai::install::forget_unused(&used));
        let st = Rc::new(State {
            keys: Rc::default(),
            config: RefCell::new(config),
            voices: RefCell::new(voices),
            library: RefCell::new(Library::load()),
            found: RefCell::new(soundboard::found::Found::load()),
            engine,
            inputs: RefCell::default(),
            outputs: RefCell::default(),
            active_input: RefCell::default(),
            active_output: RefCell::default(),
            users: RefCell::default(),
            easyeffects: Cell::default(),
            muted: Cell::new(false),
            listening: RefCell::default(),
            heard: RefCell::default(),
            ready: Cell::new(false),
            tray: Cell::new(false),
            fetching: Cell::new(false),
            starters_failed: Cell::new(false),
            api: RefCell::default(),
            error: RefCell::default(),
            listeners: RefCell::default(),
            sounds: RefCell::default(),
            loading: RefCell::default(),
            sound_ids: RefCell::default(),
            lengths: RefCell::default(),
            starts: RefCell::default(),
            trash: RefCell::default(),
            voice_trash: RefCell::default(),
            trash_gen: Cell::default(),
            save_source: RefCell::default(),
        });
        st.push_all();
        let weak = Rc::downgrade(&st);
        crate::exec::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                let Some(st) = weak.upgrade() else { break };
                st.on_event(ev);
            }
        });
        st
    }

    /// Sends every setting to the engine, at start.
    fn push_all(&self) {
        let c = self.config.borrow().clone();
        if !self.playable(&c.voice) {
            let fallback = self
                .voices
                .borrow()
                .iter()
                .find(|v| self.playable(&v.id))
                .map(|v| v.id.clone())
                .unwrap_or_else(|| "baby".into());
            self.config.borrow_mut().voice = fallback;
        }
        self.send_voice();
        let e = &self.engine;
        e.send(Ctl::Input(c.input.clone()));
        e.send(Ctl::Output(c.output.clone()));
        e.send(Ctl::EasyEffects(c.easyeffects));
        e.rt(RtCmd::VoiceOn(c.voice_on));
        e.rt(RtCmd::HearMyself(c.hear_myself));
        e.rt(RtCmd::Background(c.background));
        e.rt(RtCmd::HearSounds(c.hear_sounds));
        e.rt(RtCmd::MuteForSounds(c.mute_for_sounds));
        e.rt(RtCmd::InputGain(c.input_gain_db));
        e.rt(RtCmd::MicVolume(c.mic_volume_db));
        e.rt(RtCmd::MonitorVolume(c.monitor_volume));
        e.rt(RtCmd::SoundVolume(c.sound_volume));
        e.rt(RtCmd::Denoise(c.noise_suppression));
        e.rt(RtCmd::Gate(c.gate.then_some(c.gate_db)));
    }

    fn on_event(self: &Rc<Self>, ev: Event) {
        match ev {
            Event::Ready => {
                self.ready.set(true);
                *self.error.borrow_mut() = None;
                if self.config.borrow().default_mic {
                    let prev = self.config.borrow().previous_default.clone();
                    self.engine.send(Ctl::DefaultMic { on: true, previous: prev });
                }
                self.notify(Change::Engine(None));
            }
            Event::Failed(msg) => {
                *self.error.borrow_mut() = Some(msg.clone());
                self.notify(Change::Engine(Some(msg)));
            }
            Event::Devices { inputs, outputs } => {
                *self.inputs.borrow_mut() = inputs;
                *self.outputs.borrow_mut() = outputs;
                self.notify(Change::Devices);
            }
            Event::Active { input, output } => {
                *self.active_input.borrow_mut() = input;
                *self.active_output.borrow_mut() = output;
                self.notify(Change::Devices);
            }
            Event::Users(users) => {
                *self.users.borrow_mut() = users;
                self.notify(Change::Users);
            }
            Event::EasyEffects(u) => {
                self.easyeffects.set(u);
                self.notify(Change::Devices);
            }
            Event::DefaultMic { previous, .. } => {
                if previous.is_some() {
                    self.config.borrow_mut().previous_default = previous;
                    self.save_later();
                }
            }
        }
    }

    /// Closing the window keeps Voicenux running only when the tray can bring it back.
    pub fn runs_in_tray(&self) -> bool {
        self.config.borrow().close_to_tray && self.tray.get()
    }

    pub fn subscribe(&self, f: impl Fn(&Change) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(f));
    }

    pub fn notify(&self, change: Change) {
        // Copy the list, a listener may subscribe while we go through it.
        let list: Vec<_> = self.listeners.borrow().clone();
        for l in list {
            l(&change);
        }
    }

    /// Saves the settings a moment later, so dragging a slider does not write on every step.
    pub fn save_later(self: &Rc<Self>) {
        if self.save_source.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = crate::exec::timeout(std::time::Duration::from_millis(600), move || {
            if let Some(st) = weak.upgrade() {
                st.save_source.borrow_mut().take();
                st.config.borrow().save();
            }
        });
        *self.save_source.borrow_mut() = Some(id);
    }

    pub fn save_now(&self) {
        if let Some(id) = self.save_source.borrow_mut().take() {
            id.remove();
        }
        self.config.borrow().save();
    }

    // Backups

    /// What goes into a backup of `parts`, see [`crate::backup`].
    pub fn backup(&self, parts: &[Part]) -> anyhow::Result<crate::backup::Snapshot> {
        crate::backup::Snapshot::new(
            parts,
            &self.config.borrow(),
            &self.voices.borrow(),
            &self.library.borrow(),
            &self.found.borrow(),
        )
    }

    /// A backup was unpacked: Voicenux reads its voices and sounds again, and takes the settings
    /// of `parts` from `backup`.
    pub fn restored(self: &Rc<Self>, backup: Config, parts: &[Part]) {
        self.stop_sounds();
        self.stop_preview();
        // Undo of a removal would delete files the backup brought back.
        self.trash.borrow_mut().clear();
        self.voice_trash.borrow_mut().clear();
        if parts.contains(&Part::Sounds) {
            *self.library.borrow_mut() = Library::load();
            *self.found.borrow_mut() = soundboard::found::Found::load();
            self.sounds.borrow_mut().clear();
            self.lengths.borrow_mut().clear();
            self.starts.borrow_mut().clear();
        }
        if parts.contains(&Part::Voices) {
            let mut voices = voice::builtin();
            voices.extend(voice::load_custom(&voice::custom_dir()));
            *self.voices.borrow_mut() = voices;
        }
        let names = |list: &RefCell<Vec<Device>>| list.borrow().iter().map(|d| d.name.clone()).collect::<Vec<_>>();
        let (inputs, outputs) = (names(&self.inputs), names(&self.outputs));
        let before = self.config.borrow().clone();
        self.update(|c| crate::backup::take(c, &backup, parts, &inputs, &outputs));
        let c = self.config.borrow().clone();
        crate::ai::set_cpu(c.ai_cpu);
        // Also picks another voice when this one is gone or can not run here.
        self.push_all();
        if c.autostart != before.autostart {
            crate::app::set_autostart(self, c.autostart);
        }
        if c.shortcuts_on && (c.shortcuts != before.shortcuts || !before.shortcuts_on) {
            crate::shortcuts::rebind(self, &self.keys);
        }
        if parts.contains(&Part::Sounds) {
            self.fetch_starters();
        }
        for change in
            [Change::Voices, Change::VoiceShelf, Change::Favorites, Change::Sounds, Change::Voice, Change::Toggles]
        {
            self.notify(change);
        }
    }

    // Voices

    /// A voice with the user's changes applied.
    pub fn voice(&self, id: &str) -> Option<Voice> {
        let mut v = self.voices.borrow().iter().find(|v| v.id == id)?.clone();
        if let Some(blocks) = self.config.borrow().tweaks.get(id)
            && blocks.len() == v.blocks.len()
            && blocks.iter().zip(&v.blocks).all(|(a, b)| a.kind == b.kind)
        {
            v.blocks = blocks.clone();
        }
        Some(v)
    }

    pub fn current(&self) -> Voice {
        let id = self.config.borrow().voice.clone();
        self.voice(&id).or_else(|| self.voices.borrow().first().cloned()).expect("there are always voices")
    }

    pub fn is_tweaked(&self, id: &str) -> bool {
        self.config.borrow().tweaks.contains_key(id)
    }

    /// A built-in voice as it comes, without your changes. None for your own voices.
    pub fn original(&self, id: &str) -> Option<Voice> {
        self.voices.borrow().iter().find(|v| v.id == id && v.builtin).cloned()
    }

    fn send_voice(&self) {
        let v = self.current();
        self.engine.send(Ctl::Voice(v.block_values()));
    }

    /// Whether the AI model of voice `id` cannot play yet. Then it says why, or offers the
    /// download.
    fn ai_blocked(self: &Rc<Self>, id: &str, model: &crate::ai::Model) -> bool {
        if !crate::ai::usable() {
            let text =
                crate::i18n::t("AI voices need an NVIDIA or AMD graphics card, or Run on the processor in Settings.");
            self.notify(Change::Notice(text.into()));
            return true;
        }
        if !crate::ai::ready(model) {
            self.notify(Change::AiMissing(id.to_string()));
            return true;
        }
        false
    }

    /// After an edit of voice `id` that had the AI model `before`: a new model that cannot play
    /// yet says so right away.
    pub fn ai_edited(self: &Rc<Self>, id: &str, before: Option<&'static crate::ai::Model>) {
        let Some(v) = self.voice(id) else { return };
        let Some(model) = crate::ai::model_of(&v.block_values()) else { return };
        if !before.is_some_and(|b| std::ptr::eq(b, model)) {
            self.ai_blocked(id, model);
        }
    }

    pub fn set_voice(self: &Rc<Self>, id: &str) -> bool {
        let Some(v) = self.voice(id) else { return false };
        // Also for the voice in use: an AI voice can be missing since the last start.
        if let Some(model) = crate::ai::model_of(&v.block_values())
            && self.ai_blocked(id, model)
        {
            return false;
        }
        if self.config.borrow().voice == id && self.ready.get() {
            if !self.config.borrow().voice_on {
                self.set_voice_on(true);
            }
            return true;
        }
        self.config.borrow_mut().voice = id.to_string();
        self.send_voice();
        if !self.config.borrow().voice_on {
            self.set_voice_on(true);
        }
        self.save_later();
        self.notify(Change::Voice);
        true
    }

    /// Whether a voice can play right away: AI voices need their download. Random and next voice
    /// skip the others, so they never open the download dialog.
    fn playable(&self, id: &str) -> bool {
        self.voice(id).is_some_and(|v| {
            crate::ai::model_of(&v.block_values()).is_none_or(|m| crate::ai::usable() && crate::ai::ready(m))
        })
    }

    /// Whether Discord, or an app for it like Vesktop, hears the Voicenux Microphone.
    pub fn discord_listens(&self) -> bool {
        const APPS: &[&str] = &["discord", "vesktop", "webcord", "legcord", "armcord", "equibop"];
        self.users.borrow().iter().any(|u| {
            let u = u.to_lowercase();
            APPS.iter().any(|a| u.contains(a))
        })
    }

    /// Uses a random voice out of all voices, or out of your favorites. False when there was none
    /// to pick: favorites need another one than the voice in use.
    pub fn random_voice(self: &Rc<Self>, favorites: bool) -> bool {
        let current = self.config.borrow().voice.clone();
        let pool: Vec<String> = if favorites {
            self.config.borrow().favorites.clone()
        } else {
            self.voices.borrow().iter().map(|v| v.id.clone()).collect()
        };
        let pool: Vec<&String> = pool.iter().filter(|id| **id != current && self.playable(id)).collect();
        if pool.is_empty() {
            return false;
        }
        let pick = crate::exec::random_below(pool.len());
        let id = pool[pick].clone();
        self.set_voice(&id);
        true
    }

    /// Next or previous voice in the list (favorites first if there are any).
    pub fn step_voice(self: &Rc<Self>, forward: bool) -> bool {
        let favs = self.config.borrow().favorites.clone();
        let list: Vec<String> =
            if favs.is_empty() { self.voices.borrow().iter().map(|v| v.id.clone()).collect() } else { favs };
        if list.is_empty() {
            return false;
        }
        let current = self.config.borrow().voice.clone();
        let pos = list.iter().position(|id| *id == current).unwrap_or(0) as i64;
        let len = list.len() as i64;
        let step = if forward { 1 } else { -1 };
        let next =
            (1..=len).map(|i| list[(pos + i * step).rem_euclid(len) as usize].clone()).find(|id| self.playable(id));
        match next {
            Some(id) => self.set_voice(&id),
            None => false,
        }
    }

    /// Changes one setting of a voice. Built-in voices remember it as a tweak.
    pub fn set_param(self: &Rc<Self>, id: &str, block: usize, key: &str, value: f32) {
        let Some(mut v) = self.voice(id) else { return };
        let before = crate::ai::model_of(&v.block_values());
        let Some(b) = v.blocks.get_mut(block) else { return };
        b.set(key, value);
        let spec = crate::dsp::blocks::find(&b.kind);
        let index = spec.and_then(|s| s.param_index(key));
        self.store_blocks(&v);
        if id == self.config.borrow().voice
            && let Some(index) = index
        {
            let value = spec.unwrap().params[index].clamp(value);
            // The realtime side only plays a background that is decoded already.
            if spec.unwrap().kind == "ambience" && index == 0 {
                crate::dsp::ambience::load(value as usize);
            }
            let rt_block = v.blocks[..block].iter().filter(|b| crate::dsp::blocks::find(&b.kind).is_some()).count();
            self.engine.rt(RtCmd::Param { block: rt_block as u16, index: index as u16, value });
        }
        self.notify(Change::VoiceEdited(id.to_string()));
        self.ai_edited(id, before);
    }

    fn store_blocks(self: &Rc<Self>, v: &Voice) {
        let builtin = self.voices.borrow().iter().find(|x| x.id == v.id).map(|x| x.builtin).unwrap_or(false);
        if builtin {
            let original = self.voices.borrow().iter().find(|x| x.id == v.id).unwrap().blocks.clone();
            let mut c = self.config.borrow_mut();
            // Settings moved back to how the voice comes are no change.
            if original.len() == v.blocks.len() && original.iter().zip(&v.blocks).all(|(a, b)| a.same_as(b)) {
                c.tweaks.remove(&v.id);
            } else {
                c.tweaks.insert(v.id.clone(), v.blocks.clone());
            }
            drop(c);
            self.save_later();
        } else {
            if let Some(x) = self.voices.borrow_mut().iter_mut().find(|x| x.id == v.id) {
                x.blocks = v.blocks.clone();
            }
            if let Err(e) = voice::save_custom(&voice::custom_dir(), v) {
                log::error!("could not save voice {}: {e}", v.id);
            }
        }
    }

    pub fn reset_voice(self: &Rc<Self>, id: &str) {
        self.config.borrow_mut().tweaks.remove(id);
        self.save_later();
        if id == self.config.borrow().voice {
            self.send_voice();
        }
        self.notify(Change::VoiceEdited(id.to_string()));
    }

    /// Saves a voice from Voicelab: new or changed blocks, name, icon.
    pub fn save_custom(self: &Rc<Self>, v: Voice) {
        if let Err(e) = voice::save_custom(&voice::custom_dir(), &v) {
            log::error!("could not save voice {}: {e}", v.id);
        }
        let mut list = self.voices.borrow_mut();
        let added = match list.iter_mut().find(|x| x.id == v.id) {
            Some(x) => {
                *x = v.clone();
                false
            }
            None => {
                list.push(v.clone());
                true
            }
        };
        drop(list);
        if v.id == self.config.borrow().voice {
            self.send_voice();
        }
        self.notify(if added { Change::Voices } else { Change::VoiceEdited(v.id.clone()) });
    }

    fn next_trash(&self) -> u64 {
        let t = self.trash_gen.get().wrapping_add(1);
        self.trash_gen.set(t);
        t
    }

    /// Deletes voices of your own, with one note for all of them. Undo brings them back.
    pub fn delete_customs(self: &Rc<Self>, ids: &[String]) {
        let token = self.next_trash();
        let mut gone = Vec::new();
        for id in ids {
            let Some(voice) = self.voice(id).filter(|v| !v.builtin) else { continue };
            voice::delete_custom(&voice::custom_dir(), id);
            self.voices.borrow_mut().retain(|v| v.id != *id);
            let mut c = self.config.borrow_mut();
            let favorite = c.favorites.iter().position(|f| f == id);
            let order = c.voice_order.iter().position(|o| o == id);
            c.favorites.retain(|f| f != id);
            c.voice_order.retain(|o| o != id);
            let folder = c.voice_folder.remove(id);
            gone.push(GoneVoice { token, voice, favorite, folder, order, current: c.voice == *id });
        }
        let title = match gone.as_slice() {
            [] => return,
            [g] => crate::i18n::fill(crate::i18n::t("Removed {}"), &[&g.voice.name]),
            _ => crate::i18n::fill(crate::i18n::t("Removed {} voices"), &[&gone.len().to_string()]),
        };
        let ids: Vec<String> = gone.iter().map(|g| g.voice.id.clone()).collect();
        let current = gone.iter().any(|g| g.current);
        self.voice_trash.borrow_mut().extend(gone);
        if current {
            self.config.borrow_mut().voice = "baby".into();
            self.send_voice();
            self.notify(Change::Voice);
        }
        self.save_later();
        self.notify(Change::Voices);
        self.notify(Change::VoicesRemoved { token, ids, title });
    }

    /// Brings back a deleted voice of your own, where it was.
    pub fn undo_delete_voice(self: &Rc<Self>, token: u64, id: &str) {
        let Some(i) = self.voice_trash.borrow().iter().position(|g| g.token == token && g.voice.id == id) else {
            return;
        };
        let g = self.voice_trash.borrow_mut().remove(i);
        {
            let mut c = self.config.borrow_mut();
            if let Some(i) = g.favorite {
                let i = i.min(c.favorites.len());
                c.favorites.insert(i, g.voice.id.clone());
            }
            if let Some(i) = g.order {
                let i = i.min(c.voice_order.len());
                c.voice_order.insert(i, g.voice.id.clone());
            }
            if let Some(folder) = g.folder
                && c.voice_folders.contains(&folder)
            {
                c.voice_folder.insert(g.voice.id.clone(), folder);
            }
        }
        self.save_custom(g.voice.clone());
        // Back in use only when no other voice was picked since.
        if g.current && self.config.borrow().voice == "baby" {
            self.config.borrow_mut().voice = g.voice.id.clone();
            self.send_voice();
            self.notify(Change::Voice);
        }
        self.save_later();
        self.notify(Change::Favorites);
        self.notify(Change::VoiceShelf);
    }

    /// Brings back the voice deleted last. False when there is none.
    pub fn undo_last_voice_delete(self: &Rc<Self>) -> bool {
        let last = self.voice_trash.borrow().last().map(|g| (g.token, g.voice.id.clone()));
        match last {
            Some((token, id)) => {
                self.undo_delete_voice(token, &id);
                true
            }
            None => false,
        }
    }

    /// Removes a voice of your own without a note and without Undo: one that was never usable.
    pub fn drop_voice(self: &Rc<Self>, id: &str) {
        if !self.voice(id).is_some_and(|v| !v.builtin) {
            return;
        }
        voice::delete_custom(&voice::custom_dir(), id);
        self.voices.borrow_mut().retain(|v| v.id != id);
        let mut c = self.config.borrow_mut();
        c.favorites.retain(|f| f != id);
        c.voice_order.retain(|o| o != id);
        c.voice_folder.remove(id);
        drop(c);
        self.save_later();
        self.notify(Change::Voices);
    }

    /// The Undo for a deleted voice is gone.
    pub fn forget_voice(&self, token: u64, id: &str) {
        self.voice_trash.borrow_mut().retain(|g| !(g.token == token && g.voice.id == id));
    }

    /// An id for a new voice. Not one of a deleted voice either, while Undo can bring it back.
    fn free_voice_id(&self, name: &str) -> String {
        let voices = self.voices.borrow();
        let trash = self.voice_trash.borrow();
        let taken: Vec<&str> =
            voices.iter().map(|v| v.id.as_str()).chain(trash.iter().map(|g| g.voice.id.as_str())).collect();
        voice::new_id(name, &taken)
    }

    /// Adds voices from files that others made, each with a new id.
    pub fn import_voices(self: &Rc<Self>, paths: &[std::path::PathBuf]) {
        let mut added = Vec::new();
        let mut failed = Vec::new();
        for path in paths {
            // A voice is a few lines: a big file is something else.
            let read = match std::fs::metadata(path) {
                Ok(m) if m.len() > 1_000_000 => Err(anyhow::anyhow!("too big")),
                _ => std::fs::read_to_string(path).map_err(anyhow::Error::from),
            };
            match read.and_then(|text| voice::from_file(&text)) {
                Ok(mut v) => {
                    v.id = self.free_voice_id(&v.name);
                    added.push(v.id.clone());
                    self.save_custom(v);
                }
                Err(e) => {
                    log::warn!("could not import {}: {e}", path.display());
                    failed.push(path.file_name().unwrap_or_default().to_string_lossy().to_string());
                }
            }
        }
        if !failed.is_empty() {
            let text = crate::i18n::fill(crate::i18n::t("Could not add {}"), &[&failed.join(", ")]);
            self.notify(Change::Notice(text));
        }
        if !added.is_empty() {
            self.notify(Change::VoicesImported(added));
        }
    }

    /// Writes a voice to a file, to give to others.
    pub fn export_voice(&self, id: &str, path: &std::path::Path) -> anyhow::Result<()> {
        let v = self.voice(id).ok_or_else(|| anyhow::anyhow!("no voice {id}"))?;
        std::fs::write(path, voice::to_file(&v)?)?;
        Ok(())
    }

    /// Adds files from a drop: voices to Voicelab, the rest to the soundboard.
    pub fn import_files(self: &Rc<Self>, paths: Vec<std::path::PathBuf>) {
        let (voices, sounds): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| voice::is_voice_file(p));
        if !voices.is_empty() {
            self.import_voices(&voices);
        }
        if !sounds.is_empty() {
            self.import_sounds(sounds);
        }
    }

    /// A copy of any voice as a new custom voice.
    pub fn duplicate(self: &Rc<Self>, id: &str) -> Option<Voice> {
        let src = self.voice(id)?;
        let name = if src.builtin {
            crate::i18n::fill(crate::i18n::t("My {}"), &[&crate::i18n::t_dyn(&src.name)])
        } else {
            crate::i18n::fill(crate::i18n::t("{} copy"), &[&src.name])
        };
        let v = Voice {
            id: self.free_voice_id(&name),
            name,
            icon: src.icon.clone(),
            category: "custom".into(),
            description: String::new(),
            blocks: src.blocks.clone(),
            builtin: false,
        };
        self.save_custom(v.clone());
        Some(v)
    }

    pub fn new_custom(self: &Rc<Self>) -> Voice {
        let name = crate::i18n::t("New voice").to_string();
        let v = Voice {
            id: self.free_voice_id(&name),
            name,
            icon: "sparkles".into(),
            category: "custom".into(),
            description: String::new(),
            blocks: vec![BlockDef::new("pitch")],
            builtin: false,
        };
        self.save_custom(v.clone());
        v
    }

    /// A voice for a model found on Hugging Face, not saved yet: the download dialog saves it.
    pub fn found_voice(&self, source: &crate::ai::Source, icon: &str) -> Voice {
        let mut ai = BlockDef::new("ai");
        ai.params.insert("model".into(), source.to_value());
        let name = if source.name.is_empty() { source.repo.clone() } else { source.name.clone() };
        Voice {
            id: self.free_voice_id(&name),
            name,
            icon: icon.into(),
            category: "custom".into(),
            description: source.repo.clone(),
            blocks: vec![ai],
            builtin: false,
        }
    }

    /// The voices in the order the voice page shows them: by name, in your order, or favorites
    /// first in the order you starred them, then your own voices, then the built-in ones.
    pub fn voices_shown(&self) -> Vec<String> {
        let c = self.config.borrow();
        voice::shown_order(&self.voices.borrow(), &c.favorites, &c.voice_order, c.voices_by_name, |v| {
            crate::i18n::t_dyn(&v.name)
        })
    }

    pub fn voice_folder(&self, id: &str) -> Option<String> {
        self.config.borrow().voice_folder.get(id).cloned()
    }

    fn voice_shelf_changed(self: &Rc<Self>) {
        self.save_later();
        self.notify(Change::VoiceShelf);
    }

    /// Makes a voice folder, with a number after the name when it is taken. Gives back its name.
    pub fn add_voice_folder(self: &Rc<Self>, name: &str) -> String {
        let name = {
            let mut c = self.config.borrow_mut();
            let name = crate::order::free_name(&c.voice_folders, name);
            c.voice_folders.push(name.clone());
            name
        };
        self.voice_shelf_changed();
        name
    }

    /// False when the new name is empty or another folder has it.
    pub fn rename_voice_folder(self: &Rc<Self>, old: &str, new: &str) -> bool {
        let new = new.trim();
        {
            let mut c = self.config.borrow_mut();
            if new.is_empty() || (new != old && c.voice_folders.iter().any(|f| f == new)) {
                return false;
            }
            for f in c.voice_folders.iter_mut().filter(|f| *f == old) {
                *f = new.to_string();
            }
            for f in c.voice_folder.values_mut().filter(|f| *f == old) {
                *f = new.to_string();
            }
            for g in self.voice_trash.borrow_mut().iter_mut() {
                if g.folder.as_deref() == Some(old) {
                    g.folder = Some(new.to_string());
                }
            }
        }
        self.voice_shelf_changed();
        true
    }

    /// Removes a voice folder. Its voices stay, in no folder.
    pub fn remove_voice_folder(self: &Rc<Self>, name: &str) {
        {
            let mut c = self.config.borrow_mut();
            c.voice_folders.retain(|f| f != name);
            c.voice_folder.retain(|_, f| f != name);
        }
        self.voice_shelf_changed();
    }

    pub fn move_voice_folder(self: &Rc<Self>, name: &str, target: &str, after: bool) {
        crate::order::move_one(&mut self.config.borrow_mut().voice_folders, name, target, after);
        self.voice_shelf_changed();
    }

    /// Puts voices in a folder, or in none.
    pub fn voices_to_folder(self: &Rc<Self>, ids: &[String], folder: Option<&str>) {
        {
            let mut c = self.config.borrow_mut();
            for id in ids {
                match folder {
                    Some(f) => c.voice_folder.insert(id.clone(), f.to_string()),
                    None => c.voice_folder.remove(id),
                };
            }
        }
        self.voice_shelf_changed();
    }

    /// Moves voices next to another one, together and in the order they had. From then on the
    /// voice page keeps your order.
    pub fn move_voices(self: &Rc<Self>, ids: &[String], target: &str, after: bool) {
        let mut order = self.voices_shown();
        crate::order::move_group(&mut order, |s| s.as_str(), ids, target, after);
        self.config.borrow_mut().voice_order = order;
        self.voice_shelf_changed();
    }

    /// Shows the voices by name, or in your order again. Your order stays as it is.
    pub fn set_voices_by_name(self: &Rc<Self>, on: bool) {
        self.config.borrow_mut().voices_by_name = on;
        self.voice_shelf_changed();
    }

    /// Makes all these voices favorites, or none of them.
    pub fn set_favorites(self: &Rc<Self>, ids: &[String], on: bool) {
        {
            let mut c = self.config.borrow_mut();
            for id in ids {
                let has = c.favorites.contains(id);
                if on && !has {
                    c.favorites.push(id.clone());
                } else if !on && has {
                    c.favorites.retain(|f| f != id);
                }
            }
        }
        self.save_later();
        self.notify(Change::Favorites);
    }

    pub fn is_favorite(&self, id: &str) -> bool {
        self.config.borrow().favorites.iter().any(|f| f == id)
    }

    pub fn toggle_favorite(self: &Rc<Self>, id: &str) {
        {
            let mut c = self.config.borrow_mut();
            if let Some(pos) = c.favorites.iter().position(|f| f == id) {
                c.favorites.remove(pos);
            } else {
                c.favorites.push(id.to_string());
            }
        }
        self.save_later();
        self.notify(Change::Favorites);
    }

    // Toggles

    pub fn set_voice_on(self: &Rc<Self>, on: bool) {
        let was = std::mem::replace(&mut self.config.borrow_mut().voice_on, on);
        self.engine.rt(RtCmd::VoiceOn(on));
        self.cue(was, on);
        self.save_later();
        self.notify(Change::Toggles);
    }

    pub fn set_hear_myself(self: &Rc<Self>, on: bool) {
        let was = std::mem::replace(&mut self.config.borrow_mut().hear_myself, on);
        self.engine.rt(RtCmd::HearMyself(on));
        self.cue(was, on);
        self.save_later();
        self.notify(Change::Toggles);
    }

    pub fn set_background(self: &Rc<Self>, on: bool) {
        let was = std::mem::replace(&mut self.config.borrow_mut().background, on);
        self.engine.rt(RtCmd::Background(on));
        self.cue(was, on);
        self.save_later();
        self.notify(Change::Toggles);
    }

    pub fn set_muted(&self, on: bool) {
        let was = self.muted.replace(on);
        self.engine.rt(RtCmd::Mute(on));
        // Muted is the microphone going off.
        self.cue(!was, !on);
        self.notify(Change::Toggles);
    }

    /// A short sound in your headphones when a switch turned on or off, unless that is off in
    /// Settings. Only you hear it, like a preview.
    fn cue(&self, was: bool, on: bool) {
        if was != on && self.config.borrow().switch_sounds {
            self.play_cue(on);
        }
    }

    /// The sound of a switch turning on or off, at its volume in Settings. Only you hear it.
    pub fn play_cue(&self, on: bool) {
        let Some([on_cue, off_cue, _]) = soundboard::cues() else { return };
        self.play_feedback(if on { on_cue } else { off_cue });
    }

    /// Two short sounds going up, when a shortcut, the tray or an app changed the voice: so you
    /// know it worked, even in a game. Unless the switch sounds are off in Settings.
    pub fn voice_cue(&self) {
        let Some([_, _, voice]) = soundboard::cues() else { return };
        if self.config.borrow().switch_sounds {
            self.play_feedback(voice);
        }
    }

    fn play_feedback(&self, data: &Arc<SoundData>) {
        let c = self.config.borrow();
        // Previews play at the soundboard volume: make up for it.
        let volume = c.switch_volume * CUE_GAIN / c.sound_volume.max(0.1);
        self.engine.rt(RtCmd::Play { id: CUE, data: data.clone(), volume, restart: true, preview: true });
    }

    /// An app listens to your microphone, like to find a sound by what you say. Others do not
    /// hear you meanwhile, sounds of the soundboard still play. Ends after 15 s at most.
    pub fn listen(self: &Rc<Self>) {
        if self.is_listening() {
            return;
        }
        self.heard.take();
        let rate = match self.engine.meters.rate.load(std::sync::atomic::Ordering::Relaxed) {
            0 => 48000,
            rate => rate,
        };
        // A second fits, it is emptied 20 times a second.
        let (ring, rx) = rtrb::RingBuffer::new(rate as usize);
        self.engine.rt(RtCmd::Listen(Some(ring)));
        let started = std::time::Instant::now();
        let weak = Rc::downgrade(self);
        let timer = crate::exec::interval(std::time::Duration::from_millis(50), move || {
            let Some(st) = weak.upgrade() else { return false };
            if let Some(l) = st.listening.borrow_mut().as_mut() {
                l.take_in();
                if started.elapsed() < LISTEN_MAX {
                    return true;
                }
                l.timer = None;
            }
            if let Some(mut l) = st.listening.take() {
                st.engine.rt(RtCmd::Listen(None));
                l.take_in();
                // Store what was heard before notifying listeners so callers can read it right away.
                st.heard.replace(Some((l.heard, l.rate)));
                st.notify(Change::Toggles);
            }
            false
        });
        self.listening.replace(Some(Listening { ring: rx, heard: Vec::new(), rate, timer: Some(timer) }));
        crate::speech::prepare();
        soundboard::online::refresh_favorites();
        self.notify(Change::Toggles);
    }

    pub fn is_listening(&self) -> bool {
        self.listening.borrow().is_some()
    }

    /// Stops listening: others hear you again. Gives what was heard and its rate, also when the
    /// time ran out before.
    pub fn stop_listening(&self) -> Option<(Vec<f32>, u32)> {
        let Some(mut l) = self.listening.take() else { return self.heard.take() };
        if let Some(timer) = l.timer.take() {
            timer.remove();
        }
        self.engine.rt(RtCmd::Listen(None));
        l.take_in();
        self.notify(Change::Toggles);
        Some((l.heard, l.rate))
    }

    // Settings

    pub fn update(self: &Rc<Self>, f: impl FnOnce(&mut Config)) {
        let before = self.config.borrow().clone();
        f(&mut self.config.borrow_mut());
        let c = self.config.borrow().clone();
        let e = &self.engine;
        if c.input != before.input {
            e.send(Ctl::Input(c.input.clone()));
        }
        if c.output != before.output {
            e.send(Ctl::Output(c.output.clone()));
        }
        if c.easyeffects != before.easyeffects {
            e.send(Ctl::EasyEffects(c.easyeffects));
        }
        if c.input_gain_db != before.input_gain_db {
            e.rt(RtCmd::InputGain(c.input_gain_db));
        }
        if c.mic_volume_db != before.mic_volume_db {
            e.rt(RtCmd::MicVolume(c.mic_volume_db));
        }
        if c.monitor_volume != before.monitor_volume {
            e.rt(RtCmd::MonitorVolume(c.monitor_volume));
        }
        if c.sound_volume != before.sound_volume {
            e.rt(RtCmd::SoundVolume(c.sound_volume));
        }
        if c.hear_sounds != before.hear_sounds {
            e.rt(RtCmd::HearSounds(c.hear_sounds));
        }
        if c.mute_for_sounds != before.mute_for_sounds {
            e.rt(RtCmd::MuteForSounds(c.mute_for_sounds));
        }
        if c.noise_suppression != before.noise_suppression {
            e.rt(RtCmd::Denoise(c.noise_suppression));
        }
        if c.gate != before.gate || c.gate_db != before.gate_db {
            e.rt(RtCmd::Gate(c.gate.then_some(c.gate_db)));
        }
        if c.low_latency != before.low_latency {
            e.send(Ctl::LowLatency(c.low_latency));
        }
        if c.default_mic != before.default_mic {
            e.send(Ctl::DefaultMic { on: c.default_mic, previous: c.previous_default.clone() });
        }
        self.save_later();
        self.notify(Change::Settings);
    }

    // Soundboard

    fn sound_rt_id(&self, id: &str) -> u32 {
        let mut ids = self.sound_ids.borrow_mut();
        let next = ids.len() as u32 + 1;
        *ids.entry(id.to_string()).or_insert(next)
    }

    pub fn sound_id_of(&self, rt: u32) -> Option<String> {
        self.sound_ids.borrow().iter().find(|(_, v)| **v == rt).map(|(k, _)| k.clone())
    }

    /// Decodes a sound on a thread of its own and plays it when it is done. Decoding takes a
    /// moment, and on the main thread the window would stutter.
    fn load_and_play(self: &Rc<Self>, sound: soundboard::Sound, mode: PlayMode) {
        if !self.loading.borrow_mut().insert(sound.id.clone()) {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        let parts = self.stack_parts(&sound);
        std::thread::spawn({
            let sound = sound.clone();
            move || {
                let data = match parts {
                    Some(parts) => soundboard::stack::render(&parts),
                    None => soundboard::load(&sound).map(|d| soundboard::playable(&sound, d)),
                };
                let _ = tx.send_blocking(data);
            }
        });
        let weak = Rc::downgrade(self);
        crate::exec::spawn(async move {
            let Ok(data) = rx.recv().await else { return };
            let Some(st) = weak.upgrade() else { return };
            st.loading.borrow_mut().remove(&sound.id);
            let data = match data {
                Ok(d) => d,
                Err(e) => return st.sound_failed(&sound, e),
            };
            // Removed or cut again while it decoded: this audio is not the sound any more.
            let Some(now) = st.sound(&sound.id).filter(|n| n.same_audio(&sound)) else { return };
            st.sounds.borrow_mut().insert(now.id.clone(), data.clone());
            st.start_sound(&now, data, mode);
        });
    }

    /// The clips of a stack with the sounds they play, without the ones that are gone. None for
    /// a sound of its own.
    fn stack_parts(&self, sound: &soundboard::Sound) -> Option<Vec<(Clip, soundboard::Sound)>> {
        let lib = self.library.borrow();
        let clips = sound.stack.as_ref()?;
        Some(
            clips
                .iter()
                .filter_map(|c| Some((c.clone(), lib.find(&c.sound).filter(|s| !s.is_stack())?.clone())))
                .collect(),
        )
    }

    /// Adds a stack of these clips to a folder, and gives its id.
    pub fn add_stack(&self, name: &str, icon: &str, clips: Vec<Clip>, folder: Option<String>) -> String {
        let id = {
            let trash = self.trash.borrow();
            let extra: Vec<&str> = trash.iter().map(|g| g.sound.id.as_str()).collect();
            let mut lib = self.library.borrow_mut();
            let folder = folder.filter(|f| lib.folders.contains(f));
            let id = lib.add_stack(name, icon, clips, &extra).id;
            if let Some(s) = lib.sound.iter_mut().find(|s| s.id == id) {
                s.folder = folder;
            }
            lib.save();
            id
        };
        self.notify(Change::Sounds);
        id
    }

    /// Stacks mix their sounds again the next time they play, after one of them went or came
    /// back.
    fn forget_stacks(&self) {
        let lib = self.library.borrow();
        let mut cache = self.sounds.borrow_mut();
        cache.retain(|id, _| !lib.find(id).is_some_and(|s| s.is_stack()));
    }

    fn sound_failed(self: &Rc<Self>, sound: &soundboard::Sound, e: anyhow::Error) {
        log::warn!("could not load sound {}: {e}", sound.id);
        let name = crate::i18n::t_dyn(&sound.name);
        let waits = sound.builtin.as_deref().and_then(soundboard::starter::find).is_some_and(|b| !b.downloaded());
        let text = if waits {
            let failed = self.starters_failed.get();
            self.fetch_starters();
            if failed {
                crate::i18n::t("{} is not downloaded yet. Are you online?")
            } else {
                crate::i18n::t("{} is still downloading. Try again in a moment.")
            }
        } else {
            crate::i18n::t("Could not play {}")
        };
        self.notify(Change::Notice(crate::i18n::fill(text, &[&name])));
    }

    fn start_sound(&self, sound: &soundboard::Sound, data: Arc<SoundData>, mode: PlayMode) {
        self.lengths.borrow_mut().insert(sound.id.clone(), data.frames.len() as f32 / soundboard::RATE as f32);
        *self.starts.borrow_mut().entry(sound.id.clone()).or_default() += 1;
        self.engine.rt(RtCmd::Play {
            id: self.sound_rt_id(&sound.id),
            data,
            volume: sound.volume,
            restart: mode != PlayMode::Overlap,
            preview: false,
        });
    }

    /// How a click on a sound plays it.
    pub fn sound_mode(&self) -> PlayMode {
        self.config.borrow().sound_mode
    }

    /// What a click on a sound does.
    pub fn set_sound_mode(self: &Rc<Self>, mode: PlayMode) {
        self.update(|c| c.sound_mode = mode);
        self.notify(Change::Sounds);
    }

    pub fn is_playing(&self, id: &str) -> bool {
        let rt = self.sound_ids.borrow().get(id).copied();
        rt.is_some_and(|rt| self.engine.meters.playing().iter().any(|(p, ..)| *p == rt))
    }

    pub fn play_sound(self: &Rc<Self>, id: &str) {
        self.play_sound_as(id, self.sound_mode());
    }

    /// Plays a sound the way `mode` says, whatever the soundboard is set to. For other apps, like
    /// a Stream Deck key that always plays on top.
    pub fn play_sound_as(self: &Rc<Self>, id: &str, mode: PlayMode) {
        let Some(sound) = self.sound(id) else { return };
        self.use_found(id);
        let rt = self.sound_rt_id(id);
        let playing = self.is_playing(id);
        if playing && mode == PlayMode::Toggle {
            self.engine.rt(RtCmd::Stop(rt));
            return;
        }
        let cached = self.sounds.borrow().get(id).cloned();
        match cached {
            Some(data) => self.start_sound(&sound, data, mode),
            None => self.load_and_play(sound, mode),
        }
    }

    pub fn stop_sounds(&self) {
        self.engine.rt(RtCmd::StopAll);
    }

    /// Holds the sounds that play where they are, or lets them go on from there. A sound that
    /// starts meanwhile plays as usual.
    pub fn pause_sounds(&self, on: bool) {
        self.engine.rt(RtCmd::PauseSounds(on));
    }

    /// Whether there are paused sounds and no other plays: then the pause key lets them go on.
    pub fn sounds_paused(&self) -> bool {
        all_paused(&self.playing_progress())
    }

    pub fn stop_sound(&self, id: &str) {
        let rt = self.sound_rt_id(id);
        self.engine.rt(RtCmd::Stop(rt));
    }

    /// Stars a sound, or takes the star away. Favorites come first on the soundboard.
    pub fn toggle_sound_favorite(&self, id: &str) {
        {
            let mut lib = self.library.borrow_mut();
            let Some(s) = lib.sound.iter_mut().find(|s| s.id == id) else { return };
            s.favorite = !s.favorite;
            lib.save();
        }
        self.notify(Change::Sounds);
    }

    /// The sounds that play right now, also the paused ones.
    pub fn playing_sounds(&self) -> Vec<String> {
        self.playing_ids(|_| true)
    }

    /// The sounds that are paused right now.
    pub fn paused_sounds(&self) -> Vec<String> {
        self.playing_ids(|paused| paused)
    }

    fn playing_ids(&self, keep: impl Fn(bool) -> bool) -> Vec<String> {
        let mut ids: Vec<String> =
            self.playing_progress().into_iter().filter(|(.., paused)| keep(*paused)).map(|(id, ..)| id).collect();
        ids.dedup();
        ids
    }

    /// The sounds that play right now, with how far each one is, from 0 to 1, and whether it is
    /// paused. A sound that plays more than once comes once per copy, the newest last.
    pub fn playing_progress(&self) -> Vec<(String, f32, bool)> {
        let mut v: Vec<(String, f32, bool)> = self
            .engine
            .meters
            .playing()
            .into_iter()
            .filter_map(|(rt, p, paused)| Some((self.sound_id_of(rt)?, p.clamp(0.0, 1.0), paused)))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        v
    }

    /// How long a sound that was played lasts, in seconds.
    pub fn sound_length(&self, id: &str) -> Option<f32> {
        self.lengths.borrow().get(id).copied()
    }

    /// How often a sound started playing in this run.
    pub fn sound_starts(&self, id: &str) -> u32 {
        self.starts.borrow().get(id).copied().unwrap_or(0)
    }

    /// Plays a sound in the headphones only, to listen before adding or cutting it.
    pub fn preview(&self, data: Arc<SoundData>, volume: f32) {
        self.engine.rt(RtCmd::Play { id: PREVIEW, data, volume, restart: true, preview: true });
    }

    /// How loud Find sounds plays them, at once for the one you hear.
    pub fn set_find_volume(self: &Rc<Self>, volume: f32) {
        self.config.borrow_mut().find_volume = volume;
        self.save_later();
        self.engine.rt(RtCmd::SoundVolumeOf { id: PREVIEW, volume });
    }

    pub fn stop_preview(&self) {
        self.engine.rt(RtCmd::Stop(PREVIEW));
    }

    /// How far the preview has played, from 0 to 1. None when it does not play.
    pub fn preview_progress(&self) -> Option<f32> {
        // Right after a restart, the old one still fades out: the new one is the one further back.
        self.engine.meters.playing().into_iter().filter(|(id, ..)| *id == PREVIEW).map(|(_, p, _)| p).reduce(f32::min)
    }

    /// All of a sound, without its cut, for the trim editor.
    pub fn sound_uncut(&self, id: &str) -> Option<Arc<SoundData>> {
        let sound = self.library.borrow().find(id)?.clone();
        soundboard::load(&sound).map_err(|e| log::warn!("could not load sound {id}: {e}")).ok()
    }

    /// Adds a sound found online. It plays leveled, like in Find sounds.
    /// A sound of the soundboard, or one an app found.
    pub fn sound(&self, id: &str) -> Option<soundboard::Sound> {
        let on_board = self.library.borrow().find(id).cloned();
        on_board.or_else(|| self.found.borrow().find(id).cloned())
    }

    /// Keeps a sound an app found on MyInstants, from `source` there, off the soundboard. Gives
    /// its id.
    pub fn keep_found(&self, name: &str, ext: &str, data: &[u8], icon: &str, source: &str) -> anyhow::Result<String> {
        let (sound, gone) = self.found.borrow_mut().add(name, ext, data, icon, source)?;
        self.found.borrow().save();
        for s in gone {
            self.sounds.borrow_mut().remove(&s.id);
        }
        Ok(sound.id)
    }

    /// Adds a sound found on MyInstants, from `source` there.
    pub fn add_found(&self, name: &str, ext: &str, data: &[u8], icon: &str, source: &str) -> anyhow::Result<()> {
        {
            let trash = self.trash.borrow();
            let extra: Vec<&str> = trash.iter().map(|g| g.sound.id.as_str()).collect();
            let mut lib = self.library.borrow_mut();
            let id = lib.add_bytes(name, ext, data, icon, &extra)?.id;
            if let Some(s) = lib.sound.iter_mut().find(|s| s.id == id) {
                s.level = true;
                s.source = Some(source.to_string());
            }
            lib.save();
        }
        self.notify(Change::Sounds);
        Ok(())
    }

    /// The sound from this file on MyInstants: on the soundboard (a starter sound too), or one an
    /// app found before. That one counts as used.
    pub fn sound_from(&self, source: &str) -> Option<String> {
        let starter = |id: &str| soundboard::starter::find(id).is_some_and(|b| b.url() == source);
        let on_board = self
            .library
            .borrow()
            .sound
            .iter()
            .find(|s| s.source.as_deref() == Some(source) || s.builtin.as_deref().is_some_and(starter))
            .map(|s| s.id.clone());
        if on_board.is_some() {
            return on_board;
        }
        let id = self.found.borrow().with_source(source).map(|s| s.id.clone())?;
        self.use_found(&id);
        Some(id)
    }

    /// Names speech recognition should expect, the likeliest first: your voices, or the sounds of
    /// your soundboard in turn with the ones most people play on MyInstants.
    pub fn names_to_hear(&self, voices: bool) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        let mut add = |name: &str| {
            if !names.iter().any(|n| crate::names::same_name(n, name)) {
                names.push(name.to_string());
            }
        };
        if voices {
            for v in self.voices.borrow().iter() {
                crate::i18n::every_language(&v.name).into_iter().for_each(&mut add);
            }
            return names;
        }
        let mine: Vec<String> =
            self.library.borrow().sound.iter().map(|s| crate::i18n::t_dyn(&s.name).to_string()).collect();
        let popular = soundboard::online::favorites();
        for i in 0..mine.len().max(popular.len()) {
            mine.get(i).into_iter().chain(popular.get(i)).for_each(|n| add(n));
        }
        names
    }

    /// The sound you have with this name: on the soundboard, in English or in the language of the
    /// app, or one an app found before. That one counts as used.
    pub fn sound_named(&self, name: &str) -> Option<String> {
        let on_board = self
            .library
            .borrow()
            .sound
            .iter()
            .find(|s| {
                crate::names::same_name(&s.name, name) || crate::names::same_name(&crate::i18n::t_dyn(&s.name), name)
            })
            .map(|s| s.id.clone());
        if on_board.is_some() {
            return on_board;
        }
        let id =
            self.found.borrow().sound.iter().find(|s| crate::names::same_name(&s.name, name)).map(|s| s.id.clone())?;
        self.use_found(&id);
        Some(id)
    }

    /// A sound an app found was used: it goes last when old ones have to go.
    fn use_found(&self, id: &str) {
        if self.found.borrow_mut().used(id) {
            self.found.borrow().save();
        }
    }

    pub fn update_sound(&self, sound: soundboard::Sound) {
        let rt = self.sound_rt_id(&sound.id);
        self.engine.rt(RtCmd::SoundVolumeOf { id: rt, volume: sound.volume });
        {
            let mut lib = self.library.borrow_mut();
            if let Some(s) = lib.sound.iter_mut().find(|s| s.id == sound.id) {
                // A new cut or fade needs the audio cut again, a changed stack mixed again.
                if !s.same_audio(&sound) {
                    self.sounds.borrow_mut().remove(&sound.id);
                }
                // The star is set on the pad, not in the editor, which may hold an older copy.
                let favorite = s.favorite;
                *s = sound;
                s.favorite = favorite;
            }
            lib.save();
        }
        self.notify(Change::Sounds);
    }

    /// Volume of one sound, live and without redrawing the soundboard.
    pub fn set_sound_volume(&self, id: &str, volume: f32) {
        let rt = self.sound_rt_id(id);
        self.engine.rt(RtCmd::SoundVolumeOf { id: rt, volume });
        let mut lib = self.library.borrow_mut();
        if let Some(s) = lib.sound.iter_mut().find(|s| s.id == id) {
            s.volume = volume;
        }
        lib.save();
    }

    /// Adds audio files one after the other, on a thread of their own: checking and copying
    /// takes a moment each, and the window stays smooth. Each one shows up when it is in.
    pub fn import_sounds(self: &Rc<Self>, paths: Vec<std::path::PathBuf>) {
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            for p in paths {
                let r = soundboard::copy_in(&p);
                if tx.send_blocking((p, r)).is_err() {
                    break;
                }
            }
        });
        let weak = Rc::downgrade(self);
        crate::exec::spawn(async move {
            let mut failed = Vec::new();
            while let Ok((path, r)) = rx.recv().await {
                let Some(st) = weak.upgrade() else { return };
                match r {
                    Ok((file, name)) => {
                        let trash = st.trash.borrow();
                        let extra: Vec<&str> = trash.iter().map(|g| g.sound.id.as_str()).collect();
                        let mut lib = st.library.borrow_mut();
                        lib.add_file(file, &name, crate::ui::emoji::guess(&name).unwrap_or("loudspeaker"), &extra);
                        lib.save();
                        drop(lib);
                        drop(trash);
                        st.notify(Change::Sounds);
                    }
                    Err(e) => {
                        log::warn!("could not import {}: {e}", path.display());
                        failed.push(path.file_name().unwrap_or_default().to_string_lossy().to_string());
                    }
                }
            }
            if let Some(st) = weak.upgrade()
                && !failed.is_empty()
            {
                let text = crate::i18n::fill(crate::i18n::t("Could not add {}"), &[&failed.join(", ")]);
                st.notify(Change::Notice(text));
            }
        });
    }

    /// Removes a sound. [`State::undo_remove`] brings it back, until [`State::forget_removed`].
    pub fn remove_sound(&self, id: &str) {
        self.remove_sounds(&[id.to_string()]);
    }

    /// Removes sounds with one note for all of them. Undo brings them all back.
    pub fn remove_sounds(&self, ids: &[String]) {
        let token = self.next_trash();
        let mut gone = Vec::new();
        {
            let mut lib = self.library.borrow_mut();
            for id in ids {
                self.engine.rt(RtCmd::Stop(self.sound_rt_id(id)));
                self.sounds.borrow_mut().remove(id);
                if let Some((pos, sound)) = lib.take(id) {
                    gone.push((id.clone(), crate::i18n::t_dyn(&sound.name)));
                    self.trash.borrow_mut().push(GoneSound { token, pos, sound });
                }
            }
            lib.save();
        }
        self.forget_stacks();
        let title = match gone.as_slice() {
            [] => return,
            [(_, name)] => crate::i18n::fill(crate::i18n::t("Removed {}"), &[name]),
            _ => crate::i18n::fill(crate::i18n::t("Removed {} sounds"), &[&gone.len().to_string()]),
        };
        self.notify(Change::Sounds);
        self.notify(Change::SoundRemoved { token, ids: gone.into_iter().map(|(id, _)| id).collect(), title });
    }

    /// Makes a folder, with a number after the name when it is taken. Gives back its name.
    pub fn add_folder(&self, name: &str) -> String {
        let name = {
            let mut lib = self.library.borrow_mut();
            let name = lib.free_folder_name(name);
            lib.folders.push(name.clone());
            lib.save();
            name
        };
        self.notify(Change::Sounds);
        name
    }

    /// False when the new name is empty or another folder has it.
    pub fn rename_folder(&self, old: &str, new: &str) -> bool {
        let done = {
            let mut lib = self.library.borrow_mut();
            let done = lib.rename_folder(old, new);
            if done {
                let new = new.trim();
                for g in self.trash.borrow_mut().iter_mut() {
                    if g.sound.folder.as_deref() == Some(old) {
                        g.sound.folder = Some(new.to_string());
                    }
                }
            }
            lib.save();
            done
        };
        self.notify(Change::Sounds);
        done
    }

    /// Removes a folder. Its sounds stay on the soundboard.
    pub fn remove_folder(&self, name: &str) {
        {
            let mut lib = self.library.borrow_mut();
            lib.remove_folder(name);
            lib.save();
        }
        self.notify(Change::Sounds);
    }

    /// Moves a folder before or after another one.
    pub fn move_folder(&self, name: &str, target: &str, after: bool) {
        {
            let mut lib = self.library.borrow_mut();
            lib.move_folder(name, target, after);
            lib.save();
        }
        self.notify(Change::Sounds);
    }

    /// Puts sounds in a folder, or in none.
    pub fn move_to_folder(&self, ids: &[String], folder: Option<&str>) {
        {
            let mut lib = self.library.borrow_mut();
            for s in lib.sound.iter_mut().filter(|s| ids.contains(&s.id)) {
                s.folder = folder.map(String::from);
            }
            lib.save();
        }
        self.notify(Change::Sounds);
    }

    pub fn undo_remove(&self, token: u64, id: &str) {
        let Some(i) = self.trash.borrow().iter().position(|g| g.token == token && g.sound.id == id) else { return };
        let mut g = self.trash.borrow_mut().remove(i);
        {
            let mut lib = self.library.borrow_mut();
            if lib.find(&g.sound.id).is_some() {
                return;
            }
            if g.sound.folder.as_ref().is_some_and(|f| !lib.folders.contains(f)) {
                g.sound.folder = None;
            }
            let pos = g.pos.min(lib.sound.len());
            lib.sound.insert(pos, g.sound);
            lib.save();
        }
        self.forget_stacks();
        self.notify(Change::Sounds);
    }

    /// Brings back the sound removed last. False when there is none.
    pub fn undo_last_remove(&self) -> bool {
        let last = self.trash.borrow().last().map(|g| (g.token, g.sound.id.clone()));
        match last {
            Some((token, id)) => {
                self.undo_remove(token, &id);
                true
            }
            None => false,
        }
    }

    /// The Undo for a removed sound is gone: so is its file.
    pub fn forget_removed(&self, token: u64, id: &str) {
        let gone: Vec<_> = {
            let mut trash = self.trash.borrow_mut();
            let (gone, keep) = trash.drain(..).partition(|g| g.token == token && g.sound.id == id);
            *trash = keep;
            gone
        };
        for g in gone {
            soundboard::delete_file(&g.sound);
        }
    }

    /// Deletes the files of all removed sounds, when the app quits.
    pub fn empty_trash(&self) {
        for g in self.trash.borrow_mut().drain(..) {
            soundboard::delete_file(&g.sound);
        }
    }

    /// Moves a sound before or after another one.
    pub fn move_sound(&self, id: &str, target: &str, after: bool) {
        {
            let mut lib = self.library.borrow_mut();
            lib.move_next_to(id, target, after);
            lib.save();
        }
        self.notify(Change::Sounds);
    }

    /// Moves sounds next to another one, together and in the order they had.
    pub fn move_sounds(&self, ids: &[String], target: &str, after: bool) {
        {
            let mut lib = self.library.borrow_mut();
            lib.move_group(ids, target, after);
            lib.save();
        }
        self.notify(Change::Sounds);
    }

    /// Moves a sound one place left or right.
    pub fn shift_sound(&self, id: &str, right: bool) {
        let target = {
            let lib = self.library.borrow();
            let Some(pos) = lib.sound.iter().position(|s| s.id == id) else { return };
            let to = if right { pos + 1 } else { pos.wrapping_sub(1) };
            match lib.sound.get(to) {
                Some(s) => s.id.clone(),
                None => return,
            }
        };
        self.move_sound(id, &target, right);
    }

    /// Sorts the soundboard by name, as the user reads them.
    /// Shows the soundboard by name, or in your own order again. Your order stays as it is.
    pub fn set_sounds_by_name(self: &Rc<Self>, on: bool) {
        self.update(|c| c.sounds_by_name = on);
        self.notify(Change::Sounds);
    }

    /// The sounds in the order the soundboard shows them.
    /// The sounds in the order of the soundboard: by name, or yours with the favorites first.
    pub fn sounds_shown(&self) -> Vec<soundboard::Sound> {
        let mut sounds = self.library.borrow().sound.clone();
        if self.config.borrow().sounds_by_name {
            sounds.sort_by_cached_key(|s| crate::i18n::t_dyn(&s.name).to_lowercase());
        } else {
            // Stable: in your order among themselves.
            sounds.sort_by_key(|s| !s.favorite);
        }
        sounds
    }

    pub fn restore_starter_sounds(self: &Rc<Self>) {
        {
            let mut lib = self.library.borrow_mut();
            let mut trash = self.trash.borrow_mut();
            for s in Library::starter().sound {
                trash.retain(|g| g.sound.id != s.id);
                if lib.find(&s.id).is_none() {
                    lib.sound.push(s);
                }
            }
            lib.save();
        }
        self.notify(Change::Sounds);
        self.fetch_starters();
    }

    /// Downloads the starter sounds on the soundboard that this computer does not have yet, a
    /// few at a time. Offline it tries again at the next start, or when one is played.
    pub fn fetch_starters(self: &Rc<Self>) {
        if self.fetching.get() {
            return;
        }
        let lib = self.library.borrow();
        let missing: Vec<&'static soundboard::starter::Builtin> = lib
            .sound
            .iter()
            .filter_map(|s| s.builtin.as_deref().and_then(soundboard::starter::find))
            .filter(|b| !b.downloaded())
            .collect();
        if missing.is_empty() {
            return;
        }
        self.fetching.set(true);
        let queue = Arc::new(std::sync::Mutex::new(missing));
        let (tx, rx) = async_channel::unbounded::<bool>();
        for _ in 0..4 {
            let (queue, tx) = (queue.clone(), tx.clone());
            std::thread::spawn(move || {
                while let Some(b) = queue.lock().ok().and_then(|mut q| q.pop()) {
                    let _ = tx.send_blocking(b.fetch().is_ok());
                }
            });
        }
        drop(tx);
        let weak = Rc::downgrade(self);
        crate::exec::spawn(async move {
            let (mut got, mut failed) = (0, 0);
            while let Ok(ok) = rx.recv().await {
                if ok { got += 1 } else { failed += 1 }
            }
            let Some(st) = weak.upgrade() else { return };
            st.fetching.set(false);
            st.starters_failed.set(failed > 0);
            log::info!("downloaded {got} starter sounds, {failed} failed");
            if got > 0 {
                st.notify(Change::Sounds);
            }
        });
    }
}

impl Listening {
    /// Moves what came in out of the ring.
    fn take_in(&mut self) {
        let n = self.ring.slots();
        if let Ok(chunk) = self.ring.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            self.heard.extend_from_slice(a);
            self.heard.extend_from_slice(b);
            chunk.commit_all();
        }
    }
}
