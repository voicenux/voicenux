//! Backups: your voices, sounds and settings in one zip file, to keep or to take to another
//! computer. AI models and the speech model are not in it: Voicenux downloads them again.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::config::{Config, config_dir};

/// What a backup is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    /// Your own voices, changed voices, favorites, folders and your order.
    Voices,
    /// The soundboard: its sounds and their files, folders, stacks and found sounds.
    Sounds,
    /// Everything in Settings, and the shortcuts.
    Settings,
}

impl Part {
    pub const ALL: [Part; 3] = [Part::Voices, Part::Sounds, Part::Settings];
}

/// The file in the zip that says what is in it.
const MANIFEST: &str = "voicenux-backup.toml";
/// Raised only when an older Voicenux can not read a backup any more.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Manifest {
    version: u32,
    /// The Voicenux that made it.
    app: String,
    parts: Vec<Part>,
    #[serde(default)]
    voices: usize,
    #[serde(default)]
    sounds: usize,
}

/// What goes into a backup, taken on the main thread so a thread can write it.
pub struct Snapshot {
    manifest: Manifest,
    /// Files made from what Voicenux holds: the settings, the lists, your voices.
    files: Vec<(String, Vec<u8>)>,
    /// The folder of the sound files, when the sounds go in.
    sounds: Option<PathBuf>,
}

impl Snapshot {
    pub fn new(
        parts: &[Part],
        config: &Config,
        voices: &[crate::voice::Voice],
        library: &crate::soundboard::Library,
        found: &crate::soundboard::found::Found,
    ) -> anyhow::Result<Snapshot> {
        let mut files =
            vec![("config.toml".to_string(), toml::to_string_pretty(&export_config(config, parts))?.into())];
        let own: Vec<_> = voices.iter().filter(|v| !v.builtin).collect();
        if parts.contains(&Part::Voices) {
            for v in &own {
                files.push((format!("voices/{}.toml", v.id), toml::to_string_pretty(v)?.into()));
            }
        }
        let sounds = parts.contains(&Part::Sounds);
        if sounds {
            files.push(("soundboard.toml".into(), toml::to_string_pretty(library)?.into()));
            files.push(("found.toml".into(), toml::to_string_pretty(found)?.into()));
        }
        let manifest = Manifest {
            version: VERSION,
            app: env!("CARGO_PKG_VERSION").into(),
            parts: Part::ALL.into_iter().filter(|p| parts.contains(p)).collect(),
            voices: if parts.contains(&Part::Voices) { own.len() } else { 0 },
            sounds: if sounds { library.sound.len() } else { 0 },
        };
        Ok(Snapshot { manifest, files, sounds: sounds.then(crate::soundboard::dir) })
    }
}

/// Writes the backup to `path`: first next to it, so a backup that fails leaves no broken file.
pub fn write(path: &Path, snap: &Snapshot) -> anyhow::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let result = write_zip(&part, snap).and_then(|_| Ok(std::fs::rename(&part, path)?));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn write_zip(path: &Path, snap: &Snapshot) -> anyhow::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file(MANIFEST, opts)?;
    zip.write_all(toml::to_string_pretty(&snap.manifest)?.as_bytes())?;
    for (name, data) in &snap.files {
        zip.start_file(name, opts)?;
        zip.write_all(data)?;
    }
    if let Some(dir) = &snap.sounds {
        add_dir(&mut zip, dir, "sounds", opts)?;
    }
    zip.finish()?.flush()?;
    Ok(())
}

/// Adds the files of `dir` and its folders, under `name`.
fn add_dir<W: Write + Seek>(
    zip: &mut zip::ZipWriter<W>,
    dir: &Path,
    name: &str,
    opts: zip::write::SimpleFileOptions,
) -> anyhow::Result<()> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
    for e in entries.flatten() {
        let (path, file) = (e.path(), e.file_name().to_string_lossy().to_string());
        let kind = e.file_type()?;
        if kind.is_dir() {
            add_dir(zip, &path, &format!("{name}/{file}"), opts)?;
        } else if kind.is_file() {
            zip.start_file(format!("{name}/{file}"), opts)?;
            std::io::copy(&mut std::fs::File::open(&path)?, zip)?;
        }
    }
    Ok(())
}

/// What a backup file holds, for the dialog that loads it.
#[derive(Clone, Debug)]
pub struct Backup {
    pub path: PathBuf,
    pub parts: Vec<Part>,
    /// The Voicenux that made it.
    pub app: String,
    pub voices: usize,
    pub sounds: usize,
}

/// Reads what is in a backup, without unpacking it.
pub fn read(path: &Path) -> anyhow::Result<Backup> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let m = manifest(&mut zip)?;
    Ok(Backup { path: path.to_path_buf(), parts: m.parts, app: m.app, voices: m.voices, sounds: m.sounds })
}

/// A backup that a newer Voicenux made, which this one can not read.
#[derive(Debug)]
pub struct Newer(pub String);

impl std::fmt::Display for Newer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "made by a newer Voicenux ({})", self.0)
    }
}

impl std::error::Error for Newer {}

fn manifest<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> anyhow::Result<Manifest> {
    let m: Manifest = toml::from_str(&text(zip, MANIFEST)?.context("not a backup of Voicenux")?)?;
    if m.version > VERSION {
        return Err(Newer(m.app).into());
    }
    Ok(m)
}

/// The text of a file in the zip, None when it is not there.
fn text<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> anyhow::Result<Option<String>> {
    let mut f = match zip.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(Some(s))
}

/// Puts the `parts` of the backup in place of what is there now, and gives the settings in
/// it. All of it comes out into a folder of its own first and is checked, so a broken backup
/// changes nothing. Runs on a thread: Voicenux reads it all again after, see
/// `State::restored`.
pub fn unpack(path: &Path, parts: &[Part]) -> anyhow::Result<Config> {
    unpack_into(path, parts, &config_dir())
}

fn unpack_into(path: &Path, parts: &[Part], home: &Path) -> anyhow::Result<Config> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let m = manifest(&mut zip)?;
    let parts: Vec<Part> = parts.iter().copied().filter(|p| m.parts.contains(p)).collect();
    let config: Config = toml::from_str(&text(&mut zip, "config.toml")?.unwrap_or_default())?;
    let new = home.join(".backup-new");
    let old = home.join(".backup-old");
    let _ = std::fs::remove_dir_all(&new);
    let _ = std::fs::remove_dir_all(&old);
    let result = extract(&mut zip, &parts, &new).and_then(|_| check(&new, &parts));
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&new);
        return Err(e);
    }
    std::fs::create_dir_all(&old)?;
    let swap = |name: &str| -> std::io::Result<()> {
        let (here, there) = (home.join(name), new.join(name));
        if here.exists() {
            std::fs::rename(&here, old.join(name))?;
        }
        if there.exists() { std::fs::rename(&there, &here) } else { Ok(()) }
    };
    if parts.contains(&Part::Voices) {
        swap("voices")?;
    }
    if parts.contains(&Part::Sounds) {
        swap("sounds")?;
        swap("soundboard.toml")?;
        swap("found.toml")?;
    }
    let _ = std::fs::remove_dir_all(&new);
    let _ = std::fs::remove_dir_all(&old);
    Ok(config)
}

/// Takes the files of `parts` out of the zip into `to`. Names that would leave it are skipped.
fn extract<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, parts: &[Part], to: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to)?;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let Some(name) = f.enclosed_name() else { continue };
        let top = name.components().next().map(|c| c.as_os_str().to_string_lossy().to_string()).unwrap_or_default();
        let wanted = match top.as_str() {
            "voices" => parts.contains(&Part::Voices),
            "sounds" | "soundboard.toml" | "found.toml" => parts.contains(&Part::Sounds),
            _ => false,
        };
        if !wanted || f.is_dir() {
            continue;
        }
        let out = to.join(&name);
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::io::copy(&mut f, &mut std::fs::File::create(&out)?)?;
    }
    Ok(())
}

/// The lists in the backup can be read.
fn check(dir: &Path, parts: &[Part]) -> anyhow::Result<()> {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    if parts.contains(&Part::Sounds) {
        toml::from_str::<crate::soundboard::Library>(&read("soundboard.toml")).context("soundboard.toml")?;
        toml::from_str::<crate::soundboard::found::Found>(&read("found.toml")).context("found.toml")?;
    }
    if parts.contains(&Part::Voices)
        && let Ok(entries) = std::fs::read_dir(dir.join("voices"))
    {
        for e in entries.flatten() {
            let text = std::fs::read_to_string(e.path())?;
            toml::from_str::<crate::voice::Voice>(&text)
                .with_context(|| e.file_name().to_string_lossy().to_string())?;
        }
    }
    Ok(())
}

/// The settings for a backup: only those of `parts`, the rest as new.
fn export_config(c: &Config, parts: &[Part]) -> Config {
    let mut out = Config::default();
    if parts.contains(&Part::Settings) {
        settings(&mut out, c);
    }
    if parts.contains(&Part::Voices) {
        voice_fields(&mut out, c);
    }
    if parts.contains(&Part::Sounds) {
        sound_fields(&mut out, c);
    }
    out
}

/// Takes the settings of `parts` from a backup. A microphone or headphones this computer does
/// not have (`inputs`, `outputs`) are left as they are.
pub fn take(to: &mut Config, from: &Config, parts: &[Part], inputs: &[String], outputs: &[String]) {
    if parts.contains(&Part::Settings) {
        let (input, output) = (to.input.clone(), to.output.clone());
        settings(to, from);
        if from.input.as_ref().is_some_and(|i| !inputs.contains(i)) {
            to.input = input;
        }
        if from.output.as_ref().is_some_and(|o| !outputs.contains(o)) {
            to.output = output;
        }
    }
    if parts.contains(&Part::Voices) {
        voice_fields(to, from);
    }
    if parts.contains(&Part::Sounds) {
        sound_fields(to, from);
    }
}

/// Everything of Settings: all but the voices, the soundboard and what belongs to this
/// computer.
fn settings(to: &mut Config, from: &Config) {
    let mine = to.clone();
    *to = from.clone();
    voice_fields(to, &mine);
    sound_fields(to, &mine);
    // The window, the welcome and the microphone that was the default before stay.
    to.width = mine.width;
    to.height = mine.height;
    to.maximized = mine.maximized;
    to.page = mine.page;
    to.previous_default = mine.previous_default;
    to.onboarded = mine.onboarded;
    to.tours = mine.tours;
}

fn voice_fields(to: &mut Config, from: &Config) {
    to.voice = from.voice.clone();
    to.favorites = from.favorites.clone();
    to.voice_folders = from.voice_folders.clone();
    to.voice_folder = from.voice_folder.clone();
    to.voice_order = from.voice_order.clone();
    to.voices_by_name = from.voices_by_name;
    to.tweaks = from.tweaks.clone();
}

fn sound_fields(to: &mut Config, from: &Config) {
    to.sound_volume = from.sound_volume;
    to.sound_mode = from.sound_mode;
    to.sounds_by_name = from.sounds_by_name;
}

/// A name for a new backup, with today's date: "voicenux-backup-2026-12-07.zip".
pub fn file_name() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return "voicenux-backup.zip".into();
    }
    format!("voicenux-backup-{}-{:02}-{:02}.zip", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
}

/// How many bytes the files in `dir` and its folders take.
pub fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => size_of(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soundboard::{Library, found::Found};

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("voicenux-backup-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn settings_stay_out_unless_asked() {
        let c = Config {
            input: Some("usb-mic".into()),
            favorites: vec!["robot".into()],
            sounds_by_name: true,
            width: 2000,
            ..Config::default()
        };
        let only = export_config(&c, &[Part::Voices, Part::Sounds]);
        assert_eq!(only.input, None);
        assert_eq!(only.favorites, ["robot"]);
        assert!(only.sounds_by_name);
        let all = export_config(&c, &Part::ALL);
        assert_eq!(all.input.as_deref(), Some("usb-mic"));
        assert_eq!(all.width, Config::default().width, "the window stays with the computer");
    }

    #[test]
    fn a_microphone_this_computer_lacks_is_left_alone() {
        let backup = Config { input: Some("usb-mic".into()), gate: true, ..Config::default() };
        let mut here = Config { input: Some("laptop-mic".into()), width: 900, ..Config::default() };
        take(&mut here, &backup, &[Part::Settings], &["laptop-mic".into()], &[]);
        assert_eq!(here.input.as_deref(), Some("laptop-mic"));
        assert!(here.gate);
        assert_eq!(here.width, 900);
        take(&mut here, &backup, &[Part::Settings], &["usb-mic".into()], &[]);
        assert_eq!(here.input.as_deref(), Some("usb-mic"));
    }

    #[test]
    fn a_backup_comes_back() {
        let from = home("from");
        let sounds = from.join("sounds");
        std::fs::create_dir_all(sounds.join("found")).unwrap();
        std::fs::write(sounds.join("boom.mp3"), b"boom").unwrap();
        std::fs::write(sounds.join("found/hey.mp3"), b"hey").unwrap();
        let mut voice = crate::voice::builtin().remove(0);
        voice.builtin = false;
        voice.id = "mine".into();
        let config = Config { voice: "mine".into(), gate: true, ..Config::default() };
        let mut snap = Snapshot::new(&Part::ALL, &config, &[voice], &Library::starter(), &Found::default()).unwrap();
        snap.sounds = Some(sounds);
        let zip = from.join("backup.zip");
        write(&zip, &snap).unwrap();
        let b = read(&zip).unwrap();
        assert_eq!(b.parts, Part::ALL);
        assert_eq!((b.voices, b.sounds), (1, Library::starter().sound.len()));

        // Only the sounds: the voices that are there stay.
        let to = home("to");
        std::fs::create_dir_all(to.join("voices")).unwrap();
        std::fs::write(to.join("voices/other.toml"), "").unwrap();
        std::fs::create_dir_all(to.join("sounds")).unwrap();
        std::fs::write(to.join("sounds/old.mp3"), b"old").unwrap();
        let got = unpack_into(&zip, &[Part::Sounds], &to).unwrap();
        assert!(got.gate);
        assert_eq!(std::fs::read(to.join("sounds/found/hey.mp3")).unwrap(), b"hey");
        assert!(!to.join("sounds/old.mp3").exists());
        assert!(to.join("soundboard.toml").exists());
        assert!(to.join("voices/other.toml").exists());
        unpack_into(&zip, &[Part::Voices], &to).unwrap();
        assert!(to.join("voices/mine.toml").exists());
        assert!(!to.join("voices/other.toml").exists());
        assert!(!to.join(".backup-new").exists() && !to.join(".backup-old").exists());

        // Something else than a backup changes nothing.
        std::fs::write(from.join("not.zip"), b"nope").unwrap();
        assert!(unpack_into(&from.join("not.zip"), &Part::ALL, &to).is_err());
        assert!(to.join("voices/mine.toml").exists());
        let _ = std::fs::remove_dir_all(&from);
        let _ = std::fs::remove_dir_all(&to);
    }
}
