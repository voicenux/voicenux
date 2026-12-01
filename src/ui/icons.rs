//! Lucide icons (ISC): plain lines in the text color, for the sidebar, the settings, buttons and
//! menus. Each is SVG path data on a 24 × 24 grid in `data/lucide/icons.tsv`, made by
//! `scripts/fetch-lucide.py`, drawn with 2 pt lines.

use std::collections::HashMap;
use std::sync::OnceLock;

use rune::{El, Icon};

/// Icons for names that are no icon.
const FALLBACK: &str = "sparkles";

fn table() -> &'static HashMap<&'static str, &'static Icon> {
    static T: OnceLock<HashMap<&'static str, &'static Icon>> = OnceLock::new();
    T.get_or_init(|| {
        include_str!("../../data/lucide/icons.tsv")
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|l| {
                let mut cols = l.split('\t');
                let name: &'static str = cols.next()?;
                let stroke = cols.next().unwrap_or("");
                let fill = cols.next().unwrap_or("");
                let mut body = format!(
                    "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"{stroke}\"/></g>"
                );
                if !fill.trim().is_empty() {
                    body.push_str(&format!("<path d=\"{fill}\" fill=\"currentColor\"/>"));
                }
                let body: &'static str = Box::leak(body.into_boxed_str());
                let icon: &'static Icon = Box::leak(Box::new(Icon { name, view: 24.0, body }));
                Some((name, icon))
            })
            .collect()
    })
}

/// The icon by its Lucide name.
pub fn get(name: &str) -> &'static Icon {
    let t = table();
    t.get(name).or_else(|| t.get(FALLBACK)).copied().expect("the fallback icon is there")
}

/// A Lucide icon, `size` points square, in `color`.
pub fn line(name: &str, size: f32, color: rune::Color) -> El {
    rune::icon(get(name), size).color(color)
}

#[cfg(test)]
mod tests {
    #[test]
    fn icons_are_there() {
        for name in ["mic", "volume-2", "flask-conical", "settings", "star", "search", "x"] {
            assert_eq!(super::get(name).name, name);
        }
        assert_eq!(super::get("no such icon").name, super::FALLBACK);
    }
}
