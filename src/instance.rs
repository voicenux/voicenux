//! One Voicenux at a time. The first one listens on a socket; a later `voicenux toggle` or
//! `voicenux voice robot` hands its command to it and prints what it answers.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// A command from a later start.
#[derive(Serialize, Deserialize)]
struct Request {
    args: Vec<String>,
    /// Lets the window take the focus on Wayland.
    token: Option<String>,
}

/// What the running Voicenux says back.
#[derive(Serialize, Deserialize, Default)]
pub struct Reply {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Reply {
    pub fn error(code: i32, err: impl Into<String>) -> Self {
        Self { code, out: String::new(), err: err.into() }
    }
}

fn path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    // Each start of a Flatpak gets a sandbox of its own: only this folder is shared among them.
    let dir = match std::env::var_os("FLATPAK_ID") {
        Some(id) => dir.join("app").join(id),
        None => dir.join("voicenux"),
    };
    dir.join("instance")
}

/// Hands the command to a running Voicenux. None when none runs: this one is the first.
pub fn forward(args: &[String]) -> Option<i32> {
    let mut stream = UnixStream::connect(path()).ok()?;
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok().or_else(|| std::env::var("DESKTOP_STARTUP_ID").ok());
    let req = serde_json::to_string(&Request { args: args.to_vec(), token }).ok()?;
    stream.write_all(req.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let reply: Reply = serde_json::from_str(&line).unwrap_or_default();
    print!("{}", reply.out);
    eprint!("{}", reply.err);
    Some(reply.code)
}

/// A command that came in, with the way to answer it.
pub struct Incoming {
    pub args: Vec<String>,
    pub token: Option<String>,
    pub reply: std::sync::mpsc::Sender<Reply>,
}

/// Listens for later starts. Each command goes to `handle` on the listening thread, which
/// passes it to the window's thread and waits for the answer.
pub fn listen(handle: impl Fn(Incoming) + Send + 'static) -> std::io::Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Left over from a Voicenux that crashed: nobody answers there.
    if UnixStream::connect(&p).is_err() {
        let _ = std::fs::remove_file(&p);
    }
    let listener = UnixListener::bind(&p)?;
    std::thread::Builder::new().name("instance".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let Ok(mut reader) = stream.try_clone().map(BufReader::new) else { continue };
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let Ok(req) = serde_json::from_str::<Request>(&line) else { continue };
            let (tx, rx) = std::sync::mpsc::channel();
            handle(Incoming { args: req.args, token: req.token, reply: tx });
            let reply = rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| Reply::error(1, ""));
            let mut stream = stream;
            if let Ok(text) = serde_json::to_string(&reply) {
                let _ = stream.write_all(text.as_bytes());
                let _ = stream.write_all(b"\n");
            }
        }
    })?;
    Ok(())
}

/// Takes the socket away when Voicenux quits.
pub fn release() {
    let _ = std::fs::remove_file(path());
}
