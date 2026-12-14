//! The dialogs. Each is one value in `Ui::dialogs`; the top one takes the keys. A click next to
//! a dialog closes it, unless it would lose something.

use rune::{Cx, El, Key, KeyEvent, TextEdit, Tx, col, el, row, text};

use super::board::Shelf;
use super::theme::{Pal, ty};
use super::widgets::{self, Kind, dialog_frame, dialog_title};
use super::{Ui, icons, keys, pics};
use crate::i18n::{fill, t};

pub enum Dialog {
    Help,
    About,
    Discord,
    /// An app wants to control Voicenux.
    ApiAsk(crate::api::Peer),
    Welcome(super::onboarding::Welcome),
    FolderName(FolderName),
    Shortcut(keys::Recording),
    Ai(super::ai::Offer),
    FindVoices(Box<super::find_voices::FindVoices>),
    Trim(Box<super::trim::Trim>),
    Stack(Box<super::stack::Stack>),
    Picture(super::emoji_picker::Picker),
    SoundEdit(super::soundboard::SoundEdit),
    /// The effects to add to a voice of your own, by its id.
    Effects(String),
    Confirm(Confirm),
    SaveBackup(super::backup::Save),
    LoadBackup(super::backup::Load),
}

/// A question with a red answer, like removing the AI engine.
pub struct Confirm {
    pub title: String,
    pub text: String,
    pub yes: String,
    pub run: std::rc::Rc<dyn Fn(&mut Ui)>,
}

/// The name of a new folder, or a new name for one.
pub struct FolderName {
    pub shelf: Shelf,
    /// The folder renamed, None for a new one.
    pub old: Option<String>,
    pub name: TextEdit,
    pub error: Option<String>,
}

impl FolderName {
    pub fn new_folder(shelf: Shelf) -> FolderName {
        let mut name = TextEdit::new(t("New folder"));
        name.focused = true;
        name.set_selection(0, name.text.len());
        FolderName { shelf, old: None, name, error: None }
    }

    pub fn rename(shelf: Shelf, old: &str) -> FolderName {
        let mut name = TextEdit::new(old);
        name.focused = true;
        name.set_selection(0, name.text.len());
        FolderName { shelf, old: Some(old.to_string()), name, error: None }
    }
}

/// A dialog went away, by a button or a click next to it.
pub fn closed(s: &mut Ui, d: Dialog) {
    match d {
        // Not answered is no answer: the app may ask again.
        Dialog::ApiAsk(peer) => crate::api::answer(&s.st, &peer, None),
        Dialog::Discord => {
            if !s.st.config.borrow().discord_tip {
                s.st.update(|c| c.discord_tip = true);
            }
        }
        Dialog::Welcome(w) => super::onboarding::closed(s, w),
        Dialog::Trim(tr) => super::trim::closed(s, *tr),
        Dialog::Stack(sk) => super::stack::closed(s, *sk),
        Dialog::Picture(_) => s.pics.drop_small(),
        Dialog::FindVoices(_) => s.st.stop_preview(),
        Dialog::SoundEdit(e) => super::soundboard::edit_closed(s, e),
        _ => {}
    }
}

/// Keys for the top dialog. Escape closes most of them.
pub fn on_key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match s.dialogs.last_mut() {
        Some(Dialog::Shortcut(r)) => {
            if matches!(ev.key, Key::Escape) && !(ev.mods.ctrl || ev.mods.alt || ev.mods.shift || ev.mods.logo) {
                s.close_dialog();
                return true;
            }
            if r.saved.is_none()
                && let Some(tr) = keys::trigger(ev)
            {
                r.picked = Some(tr);
            }
            true
        }
        Some(Dialog::Trim(_)) => super::trim::on_key(s, ev, tx),
        Some(Dialog::Stack(_)) => super::stack::on_key(s, ev, tx),
        Some(Dialog::Welcome(_)) => false,
        Some(_) if matches!(ev.key, Key::Escape) => {
            s.close_dialog();
            true
        }
        _ => false,
    }
}

pub fn view(s: &Ui, cx: &mut Cx<Ui>, p: &Pal, d: &Dialog, i: usize, size: (f32, f32)) -> El {
    let key = format!("dialog-{i}");
    let close = |s: &mut Ui| s.close_dialog();
    match d {
        Dialog::Help => dialog_frame(
            p,
            &key,
            560.0,
            size.1 * 0.9,
            true,
            col().w_full().child(dialog_title(p, t("Keyboard shortcuts"), close)).child(
                col()
                    .w_full()
                    .max_h(size.1 * 0.9 - 80.0)
                    .scroll(rune::ScrollSpec::default())
                    .child(super::help::view(s, p)),
            ),
            close,
        ),
        Dialog::About => dialog_frame(p, &key, 520.0, size.1 * 0.9, true, about(s, p), close),
        Dialog::Discord => dialog_frame(p, &key, 480.0, size.1 * 0.9, true, discord(p), close),
        Dialog::ApiAsk(peer) => dialog_frame(p, &key, 460.0, size.1 * 0.9, false, api_ask(p, peer), |_s: &mut Ui| {}),
        Dialog::FolderName(f) => dialog_frame(p, &key, 420.0, size.1 * 0.9, true, folder_name(p, f), close),
        Dialog::Shortcut(r) => dialog_frame(p, &key, 420.0, size.1 * 0.9, true, shortcut(p, r), close),
        Dialog::Confirm(c) => dialog_frame(p, &key, 420.0, size.1 * 0.9, true, confirm(p, c), close),
        Dialog::Welcome(w) => super::onboarding::view(s, cx, p, w, &key),
        Dialog::Ai(o) => super::ai::view(s, cx, p, o, &key),
        Dialog::FindVoices(f) => super::find_voices::view(s, cx, p, f, &key, size),
        Dialog::Trim(tr) => super::trim::view(s, cx, p, tr, &key, size),
        Dialog::Stack(sk) => super::stack::view(s, cx, p, sk, &key, size),
        Dialog::Picture(pk) => super::emoji_picker::view(s, cx, p, pk, &key),
        Dialog::SoundEdit(e) => super::soundboard::edit_view(s, p, e, &key, size.1 * 0.9),
        Dialog::Effects(id) => super::voicelab::effects_view(s, p, id, &key, size.1 * 0.9),
        Dialog::SaveBackup(d) => super::backup::save_view(s, p, d, &key, size.1 * 0.9),
        Dialog::LoadBackup(d) => super::backup::load_view(p, d, &key, size.1 * 0.9),
    }
}

/// About Voicenux: the logo, the version, links and who to thank.
fn about(s: &Ui, p: &Pal) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let mut links = row().gap(10.0).mt(10.0).flex_wrap().justify_center();
    for (i, (pic, label, url)) in [
        ("globe", t("Website"), "https://github.com/voicenux/voicenux"),
        ("bug", t("Report a bug"), "https://github.com/voicenux/voicenux/issues"),
        ("coffee", t("Buy me a coffee"), super::sidebar::KOFI),
    ]
    .into_iter()
    .enumerate()
    {
        links = links.child(
            widgets::button(p, format!("about-link-{i}"), Some(pic), label, Kind::Normal)
                .help(url.to_string())
                .on_press_tx(move |_s: &mut Ui, tx: &mut Tx| {
                    let _ = tx.open_url(url);
                }),
        );
    }
    let mut credits = col().w_full().gap(6.0).padding(16.0);
    for (title, names) in [
        (t("Pictures"), vec!["Fluent Emoji by Microsoft (MIT)", "Lucide (ISC)"]),
        (
            t("Thanks to"),
            vec!["Freeverb by Jezar at Dreampoint", "RNNoise by Xiph.Org", "Symphonia", "Rune by Anomaly"],
        ),
    ] {
        credits = credits
            .child(text(title.to_string()).font(ty::HEADING).color(p.text))
            .child(text(names.join(" · ")).font(ty::SMALL).color(p.dim).wrap());
    }
    credits = credits.child(
        text(fill(t("Free software under the {} license."), &["BSD-3-Clause"])).font(ty::SMALL).color(p.faint).mt(4.0),
    );
    col()
        .w_full()
        .child(
            row()
                .w_full()
                .justify_end()
                .px(12.0)
                .pt(12.0)
                .child(widgets::icon_button(p, "about-close", "x", t("Close")).on_press(close)),
        )
        .child(
            col()
                .w_full()
                .px(28.0)
                .pb(26.0)
                .gap(8.0)
                .items_center()
                .child(pics::logo(&s.pics, 96.0))
                .child(text("Voicenux").font(ty::BIG).color(p.text))
                .child(
                    el().h(22.0)
                        .px(10.0)
                        .radius(11.0)
                        .center()
                        .fill(p.accent.alpha(0.16))
                        .child(text(env!("CARGO_PKG_VERSION")).font(ty::NUMBER).color(p.accent_text)),
                )
                .child(
                    text(t("Change your voice in real time, in any app. Made for Linux and PipeWire.").to_string())
                        .font(ty::BODY)
                        .color(p.dim)
                        .wrap()
                        .align(rune::Align::Center)
                        .max_w(360.0),
                )
                .child(text(fill(t("Made by {}"), &["Felitendo"])).font(ty::SMALL).color(p.faint))
                .child(links)
                .child(widgets::glass(p, 16.0).w_full().mt(14.0).child(credits)),
        )
}

/// Why friends may not hear the soundboard in Discord, and how to fix it.
fn discord(p: &Pal) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let mut steps = col().w_full().gap(12.0).mt(4.0);
    for (pic, step) in [
        ("waves", t("Set Noise Suppression to None.")),
        ("sliders-horizontal", t("Turn off Echo Cancellation, Automatic Gain Control and Advanced Voice Activity.")),
        (
            "mic",
            t(
                "Use Push to Talk, or turn off Automatically determine input sensitivity and move its slider far to the left.",
            ),
        ),
    ] {
        steps = steps.child(
            row()
                .w_full()
                .gap(12.0)
                .items_start()
                .child(icons::line(pic, 16.0, p.accent_text).mt(2.0))
                .child(text(step).font(ty::BODY).color(p.text).wrap().grow(1.0)),
        );
    }
    col()
        .w_full()
        .child(dialog_title(p, t("Sounds in Discord"), close))
        .child(
            col()
                .w_full()
                .px(22.0)
                .pb(22.0)
                .gap(12.0)
                .child(
                    text(t("Discord removes sounds that are not speech, so your friends may not hear the soundboard. In Discord, open Settings, then Voice & Video:").to_string())
                        .font(ty::BODY)
                        .color(p.dim)
                        .wrap(),
                )
                .child(steps)
                .child(row().w_full().justify_end().mt(8.0).child(widgets::button(p, "discord-ok", None, t("Got it"), Kind::Primary).default_button().on_press(close))),
        )
}

/// May this app control Voicenux? The buttons answer; it does not close otherwise.
fn api_ask(p: &Pal, peer: &crate::api::Peer) -> El {
    let title = if peer.name.is_empty() {
        t("Allow an unknown app to control Voicenux?").to_string()
    } else {
        fill(t("Allow {} to control Voicenux?"), &[&peer.name])
    };
    let answer = |yes: bool| {
        move |s: &mut Ui| {
            if let Some(Dialog::ApiAsk(peer)) = s.dialogs.pop() {
                crate::api::answer(&s.st, &peer, Some(yes));
            }
        }
    };
    let mut body = col()
        .w_full()
        .px(24.0)
        .pt(24.0)
        .pb(22.0)
        .gap(12.0)
        .items_center()
        .child(icons::line("plug", 34.0, p.accent_text))
        .child(text(title).font(ty::TITLE).color(p.text).wrap().align(rune::Align::Center))
        .child(
            text(t("The app could change your voice and play sounds into your microphone. You can take it back in Settings, under Other apps.").to_string())
                .font(ty::BODY)
                .color(p.dim)
                .wrap()
                .align(rune::Align::Center),
        );
    if !peer.key.is_empty() {
        body = body.child(
            text(peer.key.clone())
                .font(ty::SMALL)
                .color(p.faint)
                .wrap_anywhere()
                .selectable(true)
                .align(rune::Align::Center),
        );
        let file = peer.file.clone();
        if std::path::Path::new(&file).exists() {
            body = body.child(
                widgets::button(p, "ask-folder", Some("folder-open"), t("Open folder"), Kind::Flat)
                    .h(30.0)
                    .on_press_tx(move |_s: &mut Ui, tx: &mut Tx| {
                        if let Some(dir) = std::path::Path::new(&file).parent() {
                            let _ = tx.open_path(dir);
                        }
                    }),
            );
        }
    }
    body.child(
        row()
            .w_full()
            .gap(10.0)
            .mt(8.0)
            .child(
                widgets::button(p, "ask-deny", None, t("Do not allow"), Kind::Normal).grow(1.0).on_press(answer(false)),
            )
            .child(
                widgets::button(p, "ask-allow", None, t("Allow"), Kind::Primary)
                    .grow(1.0)
                    .default_button()
                    .on_press(answer(true)),
            ),
    )
}

/// The name field of the folder dialog.
fn folder_edit(s: &mut Ui) -> &mut TextEdit {
    let f = s.dialogs.iter_mut().rev().find_map(|d| match d {
        Dialog::FolderName(f) => Some(f),
        _ => None,
    });
    &mut f.expect("the folder dialog is open").name
}

fn folder_name(p: &Pal, f: &FolderName) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let title = if f.old.is_some() { t("Rename folder") } else { t("New folder") };
    fn done(s: &mut Ui, _tx: &mut Tx) {
        let Some(Dialog::FolderName(f)) = s.dialogs.last_mut() else { return };
        let name = f.name.text.trim().to_string();
        if name.is_empty() {
            return;
        }
        let (shelf, old) = (f.shelf, f.old.clone());
        let st = s.st.clone();
        match old {
            Some(old) => {
                if !shelf.rename_folder(&st, &old, &name) {
                    if let Some(Dialog::FolderName(f)) = s.dialogs.last_mut() {
                        f.error = Some(fill(t("There is a folder called “{}” already"), &[&name]));
                    }
                    return;
                }
            }
            None => {
                let made = shelf.add_folder(&st, &name);
                // The picked tiles go into the new folder.
                let board = match shelf {
                    Shelf::Voices => &mut s.voices.board,
                    Shelf::Sounds => &mut s.sounds.board,
                };
                let ids = board.in_order(&st, shelf);
                if !ids.is_empty() {
                    shelf.move_to_folder(&st, &ids, Some(&made));
                    board.picks.clear();
                }
            }
        }
        s.dialogs.pop();
    }
    let input = widgets::input(p, &f.name, ty::BODY)
        .key("folder-name-field")
        .single_line()
        .label(t("Folder name").to_string())
        .placeholder(t("Folder name").to_string(), p.faint)
        .color(p.text)
        .w_full()
        .on_edit(folder_edit)
        .on_input_change(|s: &mut Ui, _tx: &mut Tx| {
            if let Some(Dialog::FolderName(f)) = s.dialogs.last_mut() {
                f.error = None;
            }
        })
        .on_submit(done);
    let mut body = col().w_full().px(22.0).pb(22.0).gap(12.0).child(
        row()
            .w_full()
            .h(42.0)
            .px(12.0)
            .center_y()
            .radius(12.0)
            .fill(p.well)
            .border(1.0, p.accent.alpha(0.7))
            .child(input),
    );
    if let Some(e) = &f.error {
        body = body.child(text(e.clone()).font(ty::SMALL).color(p.danger));
    }
    body = body.child(
        row()
            .w_full()
            .gap(10.0)
            .justify_end()
            .child(widgets::button(p, "folder-cancel", None, t("Cancel"), Kind::Normal).on_press(close))
            .child(
                widgets::button(
                    p,
                    "folder-ok",
                    None,
                    if f.old.is_some() { t("Rename") } else { t("Create") },
                    Kind::Primary,
                )
                .on_press_tx(done),
            ),
    );
    col().w_full().child(dialog_title(p, title, close)).child(body)
}

fn shortcut(p: &Pal, r: &keys::Recording) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let (hint, shown, empty, ok) = match &r.saved {
        // The desktop keeps the keys it saved: only its settings change them.
        Some(saved) => (
            t("Your desktop has saved this shortcut, so you change its keys in your desktop's settings."),
            Some(saved.clone()).filter(|k| !k.is_empty()),
            t("Not set"),
            widgets::button(p, "keys-settings", None, t("Change in settings"), Kind::Primary).on_press(|s: &mut Ui| {
                s.close_dialog();
                crate::shortcuts::open_settings(&s.st.keys);
            }),
        ),
        None => {
            let save = widgets::button(p, "keys-save", None, t("Save"), Kind::Primary);
            let save = match &r.picked {
                Some(_) => save.on_press(|s: &mut Ui| {
                    if let Some(Dialog::Shortcut(r)) = s.dialogs.pop() {
                        keys::apply(&s.st, &r.id, r.picked);
                    }
                }),
                None => save.opacity(0.45).disabled(true),
            };
            (
                t("Press the keys you want, for example Ctrl+Alt+1."),
                r.picked.as_deref().map(crate::shortcuts::pretty),
                t("Waiting for keys…"),
                save,
            )
        }
    };
    col()
        .w_full()
        .child(dialog_title(p, &fill(t("Shortcut for {}"), &[&r.what]), close))
        .child(
            col()
                .w_full()
                .px(24.0)
                .pb(22.0)
                .gap(14.0)
                .items_center()
                .child(text(hint.to_string()).font(ty::BODY).color(p.dim).wrap())
                .child(
                    el().w_full()
                        .h(70.0)
                        .center()
                        .radius(16.0)
                        .fill(p.well)
                        .border(1.0, if shown.is_some() { p.accent.alpha(0.6) } else { p.line })
                        .child(match &shown {
                            Some(k) => widgets::keycaps(p, k).scale(1.3),
                            None => text(empty.to_string()).font(ty::HEADING).color(p.faint),
                        }),
                )
                .child(
                    row()
                        .gap(10.0)
                        .child(widgets::button(p, "keys-remove", None, t("Remove"), Kind::Normal).on_press(
                            |s: &mut Ui| {
                                if let Some(Dialog::Shortcut(r)) = s.dialogs.pop() {
                                    keys::apply(&s.st, &r.id, None);
                                }
                            },
                        ))
                        .child(ok),
                ),
        )
        .focusable(true)
}

fn confirm(p: &Pal, c: &Confirm) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let run = c.run.clone();
    col().w_full().child(dialog_title(p, &c.title, close)).child(
        col()
            .w_full()
            .px(22.0)
            .pb(22.0)
            .gap(16.0)
            .child(text(c.text.clone()).font(ty::BODY).color(p.dim).wrap())
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .justify_end()
                    .child(widgets::button(p, "confirm-cancel", None, t("Cancel"), Kind::Normal).on_press(close))
                    .child(widgets::button(p, "confirm-yes", None, &c.yes, Kind::Danger).on_press(
                        move |s: &mut Ui| {
                            s.dialogs.pop();
                            run(s);
                        },
                    )),
            ),
    )
}
