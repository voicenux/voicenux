//! Builds everything in `data/` that the app shows into the program: a table of file names and
//! their bytes, read by `src/res.rs`.

use std::fmt::Write;

fn main() {
    let out = std::env::var("OUT_DIR").unwrap();
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let mut files: Vec<(String, String)> = vec![
        ("logo.svg".into(), "app/io.github.voicenux.Voicenux.svg".into()),
        ("logo-symbolic.svg".into(), "app/io.github.voicenux.Voicenux-symbolic.svg".into()),
    ];
    // The pictures of voices and sounds, and all other emoji for the picture picker.
    for dir in ["icons", "emoji"] {
        let mut names: Vec<String> = std::fs::read_dir(format!("{root}/data/{dir}"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".png"))
            .collect();
        names.sort();
        files.extend(names.into_iter().map(|n| (format!("{dir}/{n}"), format!("{dir}/{n}"))));
    }
    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (name, path) in &files {
        writeln!(code, "    ({name:?}, include_bytes!({:?})),", format!("{root}/data/{path}")).unwrap();
    }
    code.push_str("];\n");
    std::fs::write(format!("{out}/files.rs"), code).unwrap();
    println!("cargo:rerun-if-changed=data");
    println!("cargo:rerun-if-changed=po");
}
