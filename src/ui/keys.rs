//! Shortcuts for voices and sounds: press keys, the desktop confirms them.

use rune::{El, Key, KeyEvent};

use super::Ui;
use super::dialogs::Dialog;
use super::theme::Pal;
use super::widgets::{self, Kind};
use crate::i18n::t;
use crate::shortcuts;
use crate::state::St;

/// What a shortcut id is bound to: the desktop's name for it, or the keys we asked for. The
/// desktop's answer wins, since it may keep other keys than we asked for, or none.
pub fn shown(st: &St, id: &str) -> Option<String> {
    if let Some(b) = st.keys.borrow().bound.get(id) {
        return Some(b.clone()).filter(|s| !s.is_empty());
    }
    st.config.borrow().shortcuts.get(id).map(|k| shortcuts::pretty(k))
}

/// A button that shows the shortcut of `id` ("voice:robot", "sound:coin") and changes it.
pub fn button(s: &Ui, p: &Pal, id: &str, what: &str) -> El {
    let text = shown(&s.st, id);
    let (id, what) = (id.to_string(), what.to_string());
    widgets::button(
        p,
        format!("keys-{id}"),
        Some("keyboard"),
        text.as_deref().unwrap_or(t("Add shortcut")),
        Kind::Normal,
    )
    .h(42.0)
    .on_press(move |s: &mut Ui| record(s, &id, &what))
}

/// A shortcut being recorded.
pub struct Recording {
    pub id: String,
    pub what: String,
    /// The keys pressed, in the portal's syntax.
    pub picked: Option<String>,
    /// The desktop's keys ("" for none) when it has saved this shortcut and can show its
    /// settings. Then only they change the keys, so the dialog records nothing.
    pub saved: Option<String>,
}

pub fn record(s: &mut Ui, id: &str, what: &str) {
    if s.st.keys.borrow().unavailable {
        s.toast(t("Your desktop has no global shortcuts"));
        return;
    }
    let saved = s.st.keys.borrow().bound.get(id).cloned().filter(|_| shortcuts::has_settings(&s.st.keys));
    s.open_dialog(Dialog::Shortcut(Recording { id: id.to_string(), what: what.to_string(), picked: None, saved }));
}

/// Saves the keys, or removes them with None, and binds them again: the desktop may ask.
pub fn apply(st: &St, id: &str, keys: Option<String>) {
    st.update(|c| match &keys {
        Some(k) => {
            c.shortcuts.insert(id.to_string(), k.clone());
        }
        None => {
            c.shortcuts.remove(id);
        }
    });
    shortcuts::rebind(st, &st.keys);
}

/// The XKB name of a key, as the shortcut portal wants it: "v", "1", "F5", "Left".
pub fn xkb_name(ev: &KeyEvent) -> Option<String> {
    Some(match &ev.key {
        Key::Command(' ') => "space".into(),
        Key::Command(c) => c.to_ascii_lowercase().to_string(),
        Key::Text(s) => {
            let c = s.chars().next()?;
            if c == ' ' { "space".into() } else { c.to_lowercase().to_string() }
        }
        Key::Function(n) => format!("F{n}"),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "Page_Up".into(),
        Key::PageDown => "Page_Down".into(),
        Key::Insert => "Insert".into(),
        Key::Delete => "Delete".into(),
        Key::Backspace => "BackSpace".into(),
        Key::Enter => "Return".into(),
        Key::Tab => "Tab".into(),
        Key::Pause => "Pause".into(),
        Key::PrintScreen => "Print".into(),
        _ => return None,
    })
}

/// A key press as the portal's trigger, like "CTRL+ALT+v".
pub fn trigger(ev: &KeyEvent) -> Option<String> {
    let name = xkb_name(ev)?;
    let m = ev.mods;
    shortcuts::trigger(&name, m.ctrl, m.alt, m.shift, m.logo)
}
