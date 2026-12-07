//! Backups in Settings: your voices, sounds and settings saved in one zip file, and loaded back.
//! The work runs on a thread; a note says when it is done.

use std::path::PathBuf;

use rune::{El, FileDialogOptions, Tx, col, row, text};

use super::Ui;
use super::dialogs::Dialog;
use super::theme::{Pal, ty};
use super::widgets::{self, Kind};
use crate::backup::{Backup, Part};
use crate::i18n::{fill, t};
use crate::state::Change;

/// What goes into a new backup.
pub struct Save {
    pub parts: Vec<Part>,
}

/// A backup file was picked: what of it to load.
pub struct Load {
    pub backup: Backup,
    pub parts: Vec<Part>,
}

pub fn open_save(s: &mut Ui) {
    s.open_dialog(Dialog::SaveBackup(Save { parts: Part::ALL.to_vec() }));
}

/// Picks a backup file, then asks what of it to load.
pub fn pick(tx: &mut Tx) {
    let options = FileDialogOptions { title: t("Load a backup").to_string(), ..Default::default() }
        .filter(t("Backups of Voicenux"), &["zip"]);
    tx.open_file(options, |s: &mut Ui, result, _tx: &mut Tx| {
        let Ok(Some(path)) = result else { return };
        match crate::backup::read(&path) {
            Ok(backup) => {
                let parts = backup.parts.clone();
                s.open_dialog(Dialog::LoadBackup(Load { backup, parts }));
            }
            Err(e) => {
                log::warn!("not a backup: {}: {e}", path.display());
                s.toast(if e.downcast_ref::<crate::backup::Newer>().is_some() {
                    t("This backup is from a newer Voicenux. Update Voicenux first.").to_string()
                } else {
                    fill(t("{} is not a backup of Voicenux"), &[&file_name(&path)])
                });
            }
        }
    });
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().to_string()
}

/// What each part is, for the switches.
fn about(part: Part) -> (&'static str, &'static str, &'static str) {
    match part {
        Part::Voices => ("mic-vocal", t("Voices"), t("Your own voices, changed voices, favorites and folders.")),
        Part::Sounds => {
            ("volume-2", t("Soundboard"), t("All sounds of the soundboard, with folders, stacks and cuts."))
        }
        Part::Settings => {
            ("settings", t("Settings"), t("Microphone, headphones, look, shortcuts and everything else in Settings."))
        }
    }
}

/// Switches for the parts in `offered`, on for those in `on`. A press flips one in the dialog
/// on top.
fn switches(p: &Pal, offered: &[Part], on: &[Part], counts: impl Fn(Part) -> String) -> El {
    let rows = offered
        .iter()
        .map(|&part| {
            let (icon, title, sub) = about(part);
            let count = counts(part);
            let sub = if count.is_empty() { sub.to_string() } else { format!("{count} · {sub}") };
            let key = format!("backup-{part:?}").to_lowercase();
            widgets::setting(
                p,
                key.clone(),
                Some(icon),
                title,
                &sub,
                widgets::switch(p, format!("{key}-switch"), on.contains(&part), title)
                    .on_press(move |s: &mut Ui| flip(s, part)),
            )
        })
        .collect();
    widgets::group(p, "backup-parts", rows)
}

fn flip(s: &mut Ui, part: Part) {
    let parts = match s.dialogs.last_mut() {
        Some(Dialog::SaveBackup(d)) => &mut d.parts,
        Some(Dialog::LoadBackup(d)) => &mut d.parts,
        _ => return,
    };
    match parts.iter().position(|p| *p == part) {
        Some(i) => {
            parts.remove(i);
        }
        None => parts.push(part),
    }
}

/// Text, then the buttons at the end: the bottom of a dialog.
fn footer(p: &Pal, note: &str, cancel: El, go: El) -> El {
    row()
        .w_full()
        .px(20.0)
        .py(14.0)
        .gap(12.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], p.line)
        .child(text(note.to_string()).font(ty::SMALL).color(p.dim).grow(1.0).wrap())
        .child(cancel)
        .child(go)
}

fn go_button(p: &Pal, key: &str, icon: &str, label: &str, ready: bool) -> El {
    let b = widgets::button(p, key.to_string(), Some(icon), label, Kind::Primary);
    if ready { b.default_button() } else { b.opacity(0.5).disabled(true) }
}

pub fn save_view(s: &Ui, p: &Pal, d: &Save, key: &str, max_h: f32) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let st = &s.st;
    let own = st.voices.borrow().iter().filter(|v| !v.builtin).count();
    let sounds = st.library.borrow().sound.len();
    let bytes = crate::backup::size_of(&crate::soundboard::dir());
    let counts = move |part: Part| match part {
        Part::Voices => match own {
            0 => t("None of your own").to_string(),
            1 => t("1 of your own").to_string(),
            n => fill(t("{} of your own"), &[&n.to_string()]),
        },
        Part::Sounds => {
            let n = match sounds {
                1 => t("1 sound").to_string(),
                n => fill(t("{} sounds"), &[&n.to_string()]),
            };
            format!("{n}, {}", super::ai::size(bytes.max(1_000_000)))
        }
        Part::Settings => String::new(),
    };
    let body = col()
        .w_full()
        .px(22.0)
        .pb(18.0)
        .gap(14.0)
        .child(text(t("Keep it safe, or load it on another computer.").to_string()).font(ty::BODY).color(p.dim).wrap())
        .child(switches(p, &Part::ALL, &d.parts, counts));
    let ready = !d.parts.is_empty();
    let button = go_button(p, "backup-save", "download", t("Save…"), ready);
    let button = if ready { button.on_press_tx(|s: &mut Ui, tx: &mut Tx| save(s, tx)) } else { button };
    widgets::dialog_frame(
        p,
        key,
        520.0,
        max_h,
        true,
        col().w_full().child(widgets::dialog_title(p, t("Save a backup"), close)).child(body).child(footer(
            p,
            t("AI voices and speech recognition are not in it. They download again."),
            widgets::button(p, "backup-cancel", None, t("Cancel"), Kind::Normal).on_press(close),
            button,
        )),
        close,
    )
}

/// Asks where to save, then writes the backup on a thread.
fn save(s: &mut Ui, tx: &mut Tx) {
    let Some(Dialog::SaveBackup(d)) = s.dialogs.last() else { return };
    let parts = d.parts.clone();
    let options = FileDialogOptions {
        title: t("Save a backup").to_string(),
        file_name: Some(crate::backup::file_name()),
        ..Default::default()
    }
    .filter(t("Backups of Voicenux"), &["zip"]);
    tx.save_file(options, move |s: &mut Ui, result, _tx: &mut Tx| {
        let Ok(Some(mut path)) = result else { return };
        if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")) {
            path.as_mut_os_string().push(".zip");
        }
        if matches!(s.dialogs.last(), Some(Dialog::SaveBackup(_))) {
            s.close_dialog();
        }
        let file = file_name(&path);
        let snap = match s.st.backup(&parts) {
            Ok(snap) => snap,
            Err(e) => {
                log::warn!("could not make a backup: {e}");
                s.toast(fill(t("Could not save {}"), &[&file]));
                return;
            }
        };
        s.toast(t("Saving the backup…"));
        run(
            &s.st,
            move || crate::backup::write(&path, &snap),
            move |st, result| {
                let text = match result {
                    Ok(()) => fill(t("Saved {}"), &[&file]),
                    Err(e) => {
                        log::warn!("could not save the backup: {e}");
                        fill(t("Could not save {}"), &[&file])
                    }
                };
                st.notify(Change::Notice(text));
            },
        );
    });
}

pub fn load_view(p: &Pal, d: &Load, key: &str, max_h: f32) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let b = &d.backup;
    let (voices, sounds) = (b.voices, b.sounds);
    let counts = move |part: Part| match part {
        Part::Voices => match voices {
            0 => t("None of your own").to_string(),
            1 => t("1 of your own").to_string(),
            n => fill(t("{} of your own"), &[&n.to_string()]),
        },
        Part::Sounds => match sounds {
            1 => t("1 sound").to_string(),
            n => fill(t("{} sounds"), &[&n.to_string()]),
        },
        Part::Settings => String::new(),
    };
    let body = col()
        .w_full()
        .px(22.0)
        .pb(18.0)
        .gap(14.0)
        .child(
            text(fill(t("{}, made with Voicenux {}."), &[&file_name(&b.path), &b.app]))
                .font(ty::BODY)
                .color(p.dim)
                .wrap(),
        )
        .child(switches(p, &b.parts, &d.parts, counts));
    let ready = !d.parts.is_empty();
    let load = go_button(p, "backup-load", "upload", t("Load"), ready);
    let load = if ready { load.on_press(load_now) } else { load };
    widgets::dialog_frame(
        p,
        key,
        520.0,
        max_h,
        true,
        col().w_full().child(widgets::dialog_title(p, t("Load a backup"), close)).child(body).child(footer(
            p,
            t("What you pick takes the place of what you have now."),
            widgets::button(p, "backup-cancel", None, t("Cancel"), Kind::Normal).on_press(close),
            load,
        )),
        close,
    )
}

/// Unpacks the backup on a thread, then Voicenux takes it in.
fn load_now(s: &mut Ui) {
    let Some(Dialog::LoadBackup(d)) = s.dialogs.last() else { return };
    let (path, parts): (PathBuf, Vec<Part>) = (d.backup.path.clone(), d.parts.clone());
    s.close_dialog();
    s.toast(t("Loading the backup…"));
    let unpack = parts.clone();
    run(
        &s.st,
        move || crate::backup::unpack(&path, &unpack),
        move |st, result| match result {
            Ok(config) => {
                st.restored(config, &parts);
                st.notify(Change::Notice(t("The backup is loaded").to_string()));
            }
            Err(e) => {
                log::warn!("could not load the backup: {e}");
                st.notify(Change::Notice(t("Could not load the backup").to_string()));
            }
        },
    );
}

/// Runs `work` on a thread of its own and hands its result to `done` on the UI thread.
fn run<T: Send + 'static>(
    st: &crate::state::St,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&crate::state::St, T) + 'static,
) {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(work());
    });
    let weak = std::rc::Rc::downgrade(st);
    crate::exec::spawn(async move {
        let Ok(result) = rx.recv().await else { return };
        if let Some(st) = weak.upgrade() {
            done(&st, result);
        }
    });
}
