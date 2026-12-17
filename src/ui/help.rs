//! The list of keyboard shortcuts, opened with F1 or Ctrl+?.

use rune::{El, col, row, text};

use super::Ui;
use super::icons;
use super::theme::{Pal, ty};
use super::widgets;
use crate::i18n::{t, t_dyn};

/// A part of the list: its icon, its title, and its keys with what they do.
type Section = (&'static str, &'static str, Vec<(&'static str, &'static str)>);

/// The keys of the app, by where they work. A key like "Ctrl+T" shows as two key caps.
pub fn sections() -> Vec<Section> {
    vec![
        (
            "keyboard",
            t("Everywhere"),
            vec![
                ("Ctrl+F", t("Search")),
                ("Ctrl+1 … 4", t("Go to a page")),
                ("Ctrl+T", t("Voice changer on or off")),
                ("Ctrl+H", t("Hear myself on or off")),
                ("Ctrl+B", t("Background on or off")),
                ("Ctrl+M", t("Mute the microphone")),
                ("Ctrl+P", t("Pause or resume sounds")),
                ("Ctrl+R", t("Random voice")),
                ("Ctrl+Shift+R", t("Random favorite")),
                ("Ctrl+,", t("Settings")),
                ("F1", t("This list")),
                ("Ctrl+W", t("Close the window")),
                ("Ctrl+Q", t("Quit")),
            ],
        ),
        (
            "mic",
            t("Voices"),
            vec![
                ("↑ ↓ ← →", t("Move between voices")),
                ("Enter", t("Use the voice")),
                ("Del", t("Delete a voice of your own")),
                ("Menu", t("More for a voice, or right-click it")),
                ("A … Z", t("Type anywhere to search")),
            ],
        ),
        (
            "volume-2",
            t("Soundboard"),
            vec![
                ("Enter", t("Play the sound")),
                ("Esc", t("Stop all sounds")),
                ("Del", t("Remove the sound")),
                ("Alt+← →", t("Move the sound")),
                ("Ctrl+O", t("Add sounds")),
            ],
        ),
        (
            "audio-lines",
            t("Sound editor"),
            vec![
                ("Spacebar", t("Listen or pause")),
                ("← →", t("Move the playhead, Shift for 1 s, Ctrl for 0.01 s")),
                ("Home End", t("Jump to the start or end")),
                ("+ −", t("Zoom in or out, also Ctrl with the wheel")),
                ("0", t("Show all of the sound")),
                ("I O", t("Set start and end at the playhead")),
                ("Ctrl+Z", t("Undo, Ctrl+Shift+Z redoes")),
                ("Ctrl+S", t("Save")),
            ],
        ),
        (
            "chart-gantt",
            t("Stack"),
            vec![
                ("Spacebar", t("Listen or pause")),
                ("← →", t("Move the playhead, Shift for 1 s, Ctrl for 0.01 s")),
                ("Alt+← →", t("Move the sound")),
                ("Alt", t("Move freely")),
                ("S", t("Split at the playhead")),
                ("Ctrl+D", t("Duplicate")),
                ("Del", t("Remove")),
                ("+ −", t("Zoom in or out, also Ctrl with the wheel")),
                ("Ctrl+Z", t("Undo, Ctrl+Shift+Z redoes")),
                ("Ctrl+S", t("Save")),
            ],
        ),
    ]
}

/// A key as German keyboards print it, like "Strg" for Ctrl. Only names of keys: a letter like
/// "B" stays, even where the same text is a note with another name.
fn key_name(key: &str) -> String {
    match key {
        "Ctrl" | "Spacebar" | "Home" | "End" | "Del" | "Menu" => t_dyn(key),
        _ => key.to_string(),
    }
}

/// Keys as key caps: "+" joins keys pressed together, a space parts keys that do the same.
fn caps(p: &Pal, keys: &str) -> El {
    let mut r = row().gap(4.0).center_y();
    for (i, alt) in keys.split(' ').enumerate() {
        if i > 0 {
            r = r.child(text(" ").font(ty::SMALL));
        }
        for (j, k) in alt.split('+').enumerate() {
            if j > 0 {
                r = r.child(text("+").font(ty::SMALL).color(p.faint));
            }
            r = r.child(widgets::keycap(p, &key_name(k)));
        }
    }
    r
}

pub fn view(_s: &Ui, p: &Pal) -> El {
    let mut body = col().w_full().px(22.0).pb(22.0).gap(16.0);
    for (icon, title, keys) in sections() {
        let mut list = col().w_full().gap(2.0);
        for (k, what) in keys {
            list = list.child(
                row()
                    .w_full()
                    .h(34.0)
                    .gap(10.0)
                    .center_y()
                    .child(text(what).font(ty::BODY).color(p.text).grow(1.0).wrap())
                    .child(caps(p, k)),
            );
        }
        body = body.child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(icons::line(icon, 16.0, p.accent_text))
                        .child(widgets::heading(p, title)),
                )
                .child(widgets::glass(p, 14.0).w_full().px(14.0).py(6.0).child(list)),
        );
    }
    body
}
