//! Files built into the program: pictures of voices and sounds, the emoji of the picture picker
//! and the logo. `build.rs` makes the table.

use std::collections::HashMap;
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/files.rs"));

fn table() -> &'static HashMap<&'static str, &'static [u8]> {
    static T: OnceLock<HashMap<&'static str, &'static [u8]>> = OnceLock::new();
    T.get_or_init(|| FILES.iter().copied().collect())
}

/// A file by its path under `data/`, like `icons/cat.png` or `logo.svg`.
pub fn get(path: &str) -> Option<&'static [u8]> {
    table().get(path).copied()
}

/// The PNG of a picture by name: a voice or sound picture, else any other emoji.
pub fn picture(name: &str) -> Option<&'static [u8]> {
    get(&format!("icons/{name}.png")).or_else(|| get(&format!("emoji/{name}.png")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn pictures_are_built_in() {
        assert!(super::get("logo.svg").is_some());
        assert!(super::picture("baby").is_some());
    }
}
