//! The Fluent Emoji 3D pictures of voices and sounds, decoded once on Rune's decoder threads.

use std::cell::RefCell;
use std::collections::HashMap;

use rune::{El, Image, ImageCache, el};

#[derive(Default)]
pub struct Pics {
    cache: Option<ImageCache>,
    /// Pictures of voices and sounds, kept.
    big: RefCell<HashMap<String, Image>>,
    /// Small pictures of the picture picker, let go when it closes.
    small: RefCell<HashMap<String, Image>>,
}

impl Pics {
    /// Takes the waker Rune gives at setup: a picture that is done decoding wakes the window.
    pub fn set_waker(&mut self, w: rune::Waker) {
        self.cache = Some(ImageCache::new(w));
    }

    fn cache(&self) -> Option<&ImageCache> {
        self.cache.as_ref()
    }

    fn get(&self, name: &str, small: bool) -> Option<Image> {
        let map = if small { &self.small } else { &self.big };
        if let Some(i) = map.borrow().get(name) {
            return Some(i.clone());
        }
        let bytes = crate::res::picture(name).or_else(|| crate::res::picture("sparkles"))?;
        let cache = self.cache()?;
        let img = if small { cache.load_scaled(bytes, 40.0, 2.0) } else { cache.load(bytes) };
        map.borrow_mut().insert(name.to_string(), img.clone());
        Some(img)
    }

    /// A picture by name, `size` points square.
    pub fn view(&self, name: &str, size: f32) -> El {
        let e = el().size(size, size).a11y_hidden();
        match self.get(name, size <= 44.0 && !crate::res::get(&format!("icons/{name}.png")).is_some()) {
            Some(img) => e.pixels(img.pixels()),
            None => e,
        }
    }

    /// The pictures of the picker go; they come back when it opens again.
    pub fn drop_small(&self) {
        self.small.borrow_mut().clear();
    }
}

/// The logo, `size` points square.
pub fn logo(pics: &Pics, size: f32) -> El {
    thread_local! {
        /// The logo by size: an SVG drawn for each size it shows at, so it stays sharp.
        static LOGO: RefCell<HashMap<u32, Image>> = RefCell::default();
    }
    let e = el().size(size, size).a11y_hidden();
    let Some(cache) = pics.cache() else { return e };
    let img = LOGO.with_borrow_mut(|l| {
        l.entry(size as u32)
            .or_insert_with(|| cache.svg(crate::res::get("logo.svg").unwrap_or_default(), size, 2.0))
            .clone()
    });
    e.pixels(img.pixels())
}
