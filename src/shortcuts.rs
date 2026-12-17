//! Global shortcuts through the XDG desktop portal, so they work on Wayland too.
//! The desktop shows its own dialog to confirm or change the keys.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ashpd::desktop::global_shortcuts::{BindShortcuts, BindShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut};
use ashpd::desktop::{CreateSessionOptions, ResponseError, Session};
use futures_util::StreamExt;

use crate::i18n::{fill, t, t_dyn};
use crate::state::{Change, St};

/// Actions that can have a shortcut, with the keys we suggest.
pub const ACTIONS: &[(&str, &str, &str)] = &[
    ("voice-toggle", "Voice changer on or off", "CTRL+ALT+V"),
    ("hear-toggle", "Hear myself on or off", "CTRL+ALT+H"),
    ("mute-toggle", "Mute microphone", "CTRL+ALT+M"),
    ("background-toggle", "Background sounds on or off", "CTRL+ALT+B"),
    ("random-voice", "Random voice", "CTRL+ALT+R"),
    ("random-favorite", "Random favorite", "CTRL+SHIFT+ALT+R"),
    ("next-voice", "Next voice", "CTRL+ALT+Right"),
    ("previous-voice", "Previous voice", "CTRL+ALT+Left"),
    ("pause-sounds", "Pause or resume sounds", "CTRL+ALT+P"),
    ("stop-sounds", "Stop all sounds", "CTRL+ALT+S"),
];

#[derive(Default)]
pub struct Shortcuts {
    proxy: Option<Rc<GlobalShortcuts>>,
    session: Option<Rc<Session<GlobalShortcuts>>>,
    /// The session had a bind already.
    used: bool,
    /// What the desktop says each shortcut is bound to, like "Ctrl+Alt+V".
    pub bound: HashMap<String, String>,
    pub unavailable: bool,
}

pub type Handle = Rc<RefCell<Shortcuts>>;

/// The shortcuts to bind, only those whose id passes `keep`, and their ids.
fn wanted(st: &St, keep: impl Fn(&str) -> bool) -> (Vec<String>, Vec<NewShortcut>) {
    let c = st.config.borrow();
    let mut list: Vec<(String, NewShortcut)> = ACTIONS
        .iter()
        .filter(|(id, _, _)| keep(id))
        .map(|(id, desc, keys)| {
            let keys = c.shortcuts.get(*id).map(String::as_str).unwrap_or(keys);
            (id.to_string(), NewShortcut::new(*id, t_dyn(desc)).preferred_trigger(Some(keys)))
        })
        .collect();
    for (id, keys) in c.shortcuts.iter().filter(|(id, _)| id.contains(':') && keep(id)) {
        let (kind, target) = id.split_once(':').unwrap();
        let name = match kind {
            "voice" => {
                st.voices.borrow().iter().find(|v| v.id == target).map(|v| fill(t("Voice: {}"), &[&t_dyn(&v.name)]))
            }
            "sound" => st.library.borrow().find(target).map(|s| fill(t("Sound: {}"), &[&t_dyn(&s.name)])),
            _ => None,
        };
        if let Some(name) = name {
            list.push((id.clone(), NewShortcut::new(id.clone(), name).preferred_trigger(Some(keys.as_str()))));
        }
    }
    list.into_iter().unzip()
}

/// Connects to the portal and binds the shortcuts, if the user has set them up before.
/// `run` gets the id of a shortcut when it is pressed.
pub fn start(st: &St, handle: &Handle, run: Rc<dyn Fn(&str)>) {
    let st = st.clone();
    let handle = handle.clone();
    crate::exec::spawn(async move {
        let _ = ashpd::register_host_app(crate::app::APP_ID.parse().unwrap()).await;
        let proxy = match GlobalShortcuts::new().await {
            Ok(p) => p,
            Err(e) => {
                log::info!("no global shortcuts portal: {e}");
                handle.borrow_mut().unavailable = true;
                st.notify(Change::Settings);
                return;
            }
        };
        let session = match proxy.create_session(CreateSessionOptions::default()).await {
            Ok(s) => s,
            Err(e) => {
                log::warn!("global shortcuts session failed: {e}");
                handle.borrow_mut().unavailable = true;
                st.notify(Change::Settings);
                return;
            }
        };
        let mut activated = match proxy.receive_activated().await {
            Ok(s) => s,
            Err(e) => {
                log::warn!("cannot listen for shortcuts: {e}");
                return;
            }
        };
        if let Ok(mut changed) = proxy.receive_shortcuts_changed().await {
            let (st, handle) = (st.clone(), handle.clone());
            crate::exec::spawn(async move {
                while let Some(ev) = changed.next().await {
                    handle.borrow_mut().bound = bound(ev.shortcuts());
                    st.notify(Change::Settings);
                }
            });
        }
        {
            let mut h = handle.borrow_mut();
            h.proxy = Some(Rc::new(proxy));
            h.session = Some(Rc::new(session));
        }
        if st.config.borrow().shortcuts_on {
            bind(&st, &handle).await;
        }
        while let Some(a) = activated.next().await {
            run(a.shortcut_id());
        }
    });
}

async fn bind(st: &St, handle: &Handle) {
    let (proxy, session) = {
        let h = handle.borrow();
        let (Some(p), Some(s)) = (h.proxy.clone(), h.session.clone()) else { return };
        (p, s)
    };
    let used = std::mem::replace(&mut handle.borrow_mut().used, true);
    let had = handle.borrow().bound.clone();
    let (ids, list) = wanted(st, |_| true);
    // KDE keeps a shortcut that the session no longer asks for, until the session ends. So a
    // removed one needs a new session.
    let mut fresh = used && had.keys().any(|id| !ids.contains(id));
    let mut result = if fresh { bind_new(&proxy, handle, &list).await } else { request(&proxy, &session, &list).await };
    // GNOME binds only once per session and says no to a second time, even after the user
    // closed its dialog. So bind in a new session. (Closing its dialog gives the same answer.)
    if used && !fresh && matches!(result, Err(ashpd::Error::Response(ResponseError::Other))) {
        fresh = true;
        result = bind_new(&proxy, handle, &list).await;
    }
    // Closing the old session dropped its keys. Get them back if the user said no to the new ones.
    if fresh && result.is_err() && !had.is_empty() {
        result = bind_new(&proxy, handle, &wanted(st, |id| had.contains_key(id)).1).await;
    }
    match result {
        Ok(r) => {
            let mut h = handle.borrow_mut();
            h.bound = bound(r.shortcuts());
        }
        Err(e) => log::warn!("binding shortcuts failed: {e}"),
    }
    st.notify(Change::Settings);
}

async fn request(
    proxy: &GlobalShortcuts,
    session: &Session<GlobalShortcuts>,
    list: &[NewShortcut],
) -> ashpd::Result<BindShortcuts> {
    proxy.bind_shortcuts(session, list, None, BindShortcutsOptions::default()).await?.response()
}

/// Closes the session and binds `list` in a new one.
async fn bind_new(proxy: &GlobalShortcuts, handle: &Handle, list: &[NewShortcut]) -> ashpd::Result<BindShortcuts> {
    let old = handle.borrow_mut().session.take();
    if let Some(old) = old {
        let _ = old.close().await;
    }
    let session = Rc::new(proxy.create_session(CreateSessionOptions::default()).await?);
    handle.borrow_mut().session = Some(session.clone());
    request(proxy, &session, list).await
}

fn bound(list: &[Shortcut]) -> HashMap<String, String> {
    list.iter().map(|s| (s.id().to_string(), described(s.trigger_description()))).collect()
}

/// GNOME describes a trigger as "Press <Control><Alt>v", in its own language. That becomes
/// "Ctrl+Alt+V", like the other desktops say it.
fn described(text: &str) -> String {
    let Some(start) = text.find('<') else { return text.to_string() };
    let mut rest = text[start..].split_whitespace().next().unwrap_or("");
    let mut parts = Vec::new();
    while let Some((m, r)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
        parts.push(match m {
            "Control" | "Primary" => "CTRL",
            "Alt" => "ALT",
            "Shift" => "SHIFT",
            "Super" | "Meta" | "Hyper" => "LOGO",
            _ => return text.to_string(),
        });
        rest = r;
    }
    if rest.is_empty() {
        return text.to_string();
    }
    pretty(&format!("{}+{rest}", parts.join("+")))
}

/// Binds again, for example after a voice got a shortcut. The desktop may ask the user.
pub fn rebind(st: &St, handle: &Handle) {
    st.config.borrow_mut().shortcuts_on = true;
    st.save_later();
    let st = st.clone();
    let handle = handle.clone();
    crate::exec::spawn(async move { bind(&st, &handle).await });
}

/// Opens the desktop's own shortcut settings when it has them, otherwise binds again.
pub fn configure(st: &St, handle: &Handle) {
    if handle.borrow().proxy.is_none() {
        return;
    }
    if handle.borrow().bound.is_empty() || !open_settings(handle) {
        rebind(st, handle);
    }
}

/// Whether the desktop can show its own shortcut settings. Once it has saved a shortcut, only
/// they change its keys: the desktop ignores the keys Voicenux asks for then.
pub fn has_settings(handle: &Handle) -> bool {
    handle.borrow().proxy.as_ref().is_some_and(|p| p.version() >= 2 || gnome_settings_found())
}

/// Opens the desktop's own shortcut settings. False when it has none.
pub fn open_settings(handle: &Handle) -> bool {
    let (Some(proxy), Some(session)) = ({
        let h = handle.borrow();
        (h.proxy.clone(), h.session.clone())
    }) else {
        return false;
    };
    if proxy.version() < 2 {
        return gnome_settings();
    }
    crate::exec::spawn(async move {
        if let Err(e) = proxy.configure_shortcuts(&session, None, Default::default()).await {
            log::warn!("cannot open the shortcut settings: {e}");
        }
    });
    true
}

/// GNOME 50 and older cannot open their shortcut settings through the portal, and binding
/// the same keys again shows nothing. Its Settings list them under Apps.
fn gnome_settings_found() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d == "GNOME"))
        && std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("gnome-control-center").is_file()))
}

/// Opens GNOME Settings at the page of Voicenux.
fn gnome_settings() -> bool {
    if !gnome_settings_found() {
        return false;
    }
    match std::process::Command::new("gnome-control-center").args(["applications", crate::app::APP_ID]).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(e) => {
            log::info!("cannot open GNOME Settings: {e}");
            false
        }
    }
}

/// Turns a key press into the portal's trigger syntax, like "CTRL+ALT+v". `name` is the XKB
/// name of the key, like "v", "F5" or "Right".
pub fn trigger(name: &str, ctrl: bool, alt: bool, shift: bool, logo: bool) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    if ctrl {
        parts.push("CTRL".to_string());
    }
    if alt {
        parts.push("ALT".to_string());
    }
    if shift {
        parts.push("SHIFT".to_string());
    }
    if logo {
        parts.push("LOGO".to_string());
    }
    parts.push(name.to_string());
    Some(parts.join("+"))
}

/// "CTRL+ALT+v" to "Ctrl+Alt+V" for display.
pub fn pretty(trigger: &str) -> String {
    trigger
        .split('+')
        .map(|p| match p {
            "CTRL" => "Ctrl".to_string(),
            "ALT" => "Alt".to_string(),
            "SHIFT" => "Shift".to_string(),
            "LOGO" => "Super".to_string(),
            k if k.len() == 1 => k.to_uppercase(),
            k => k.to_string(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_triggers() {
        assert_eq!(pretty("CTRL+ALT+v"), "Ctrl+Alt+V");
        assert_eq!(pretty("LOGO+F5"), "Super+F5");
    }

    #[test]
    fn gnome_descriptions() {
        assert_eq!(described("Press <Control><Alt>v"), "Ctrl+Alt+V");
        assert_eq!(described("Drücke <Shift><Control><Alt>Right oder <Super>x"), "Shift+Ctrl+Alt+Right");
        assert_eq!(described("Ctrl+Alt+V"), "Ctrl+Alt+V");
        assert_eq!(described("Press F5"), "Press F5");
    }
}
