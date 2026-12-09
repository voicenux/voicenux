# CLAUDE.md

## Style

- Keep everything short: replies, explanations, comments, docs.
- Use simple English: short sentences, common words.
- Avoid em dashes (—). Do not just swap them for "-" either. Rewrite the sentence instead, for
  example with a comma, a colon, brackets or two sentences.

## Commits

- English only.
- Conventional Commits prefix: `feat:`, `fix:`, `chore:`, `docs:`, `refactor:`, `ci:`, `build:`, `test:`.
- Subject as short as possible. Imperative, lowercase, no trailing period.
- Body only when something genuinely cannot be inferred from the diff.
- Never add `Co-Authored-By`, "Generated with" or any other AI attribution to commits or PR descriptions.
- Do not commit or push before I have checked the changes locally and said they are fine. Then
  commit and push. Several attempts at the same thing make one commit, and attempts that did not
  work make none. Different things done in one session get a commit each. This also goes for
  releases and tags.

## Project

- Rust with Rune (anomalyco/rune) for the window. Rune is pre-release: `Cargo.toml` pins one
  commit of its `dev` branch, for `rune`, `rune-notify` and every `[patch.crates-io]` line Rune's
  README asks for. Bump them all together. App ID `io.github.voicenux.Voicenux`. Do not change
  it: the desktop file, the Wayland app id, the shortcut portal and the tray all hang on it.
- The UI is `src/ui/`: Rune hands one `Ui` to `view` and to every handler, and `State` (`st` in
  it) is the app. Changes of `st` go into a queue that `ui::poll` takes in each turn. There is no
  GLib: `src/exec.rs` runs futures and timers on the UI thread from `poll`, threads wake the
  window with `exec::wake`. `src/instance.rs` keeps one Voicenux: a later `voicenux toggle` hands
  its command over a socket in `$XDG_RUNTIME_DIR`. `src/res.rs` holds the pictures built in.
- `src/dsp/` is the sound: every effect is an `Effect`. It runs on PipeWire's realtime thread, so
  `process` never allocates, locks, frees, logs or does file I/O. Allocate in `new`. New things
  reach the realtime side through `RtCmd`, old ones leave through `Trash` (`src/audio/rt.rs`).
- An effect is a `BlockSpec` in `src/dsp/blocks.rs`. The order of `params` is the index its
  `set_param` gets, so change both together. `.main()` puts a setting on the voice page; keep
  that to the 1 to 3 settings people understand. Everything shows in Voicelab anyway.
- Voices are in `data/voices.toml`. `Chain::build_leveled` measures every voice and brings it to
  the loudness of the dry voice, so do not add gain blocks to fix levels.
- `src/audio/graph.rs` owns the PipeWire connection: a `pw_filter` (`voicenux_engine`), the virtual
  source `voicenux_mic` and the links between them, the microphone and the headphones. pipewire-rs
  has no filter yet, `src/audio/filter.rs` wraps the C API.
- AI voices (`src/ai`, `src/dsp/ai.rs`, `data/ai/helper.py`) run RVC models in a Python helper,
  installed with one click into `~/.local/share/voicenux/ai` (uv, Python 3.11, PyTorch for CUDA
  12.6). The `ai` effect only moves samples through lock-free rings; the bridge thread talks to
  the helper over stdin and stdout. They want an NVIDIA card, or an AMD one: `ai::card` reads the
  chips from `/sys/class/kfd` and picks PyTorch for ROCm 7.2 (RX 6000 on; some pass as a close
  relative with `HSA_OVERRIDE_GFX_VERSION`). AMD is untested on real hardware. The setting
  "Run on the processor" (`ai_cpu`, or `VOICENUX_AI_CPU=1` for tests) installs a smaller PyTorch
  and runs them on the processor with bigger blocks and more delay. The helper warms a model up when it loads and
  picks the block size from how fast it renders. Blocks under 120 ms, or HuBERT without the
  mirrored window ends, make a held "aaa" jump between vowels. Models are pinned to a Hugging Face commit in
  `ai::MODELS`, with the character's typical pitch (the helper moves yours there, `key` only
  shifts from it) and whether to use the index. Only fictional characters, no real people as
  themselves. **Find AI voices** (`ai::hub`, `ui/find_voices.rs`) searches Hugging Face for more.
  Such a voice keeps its `ai::Source` (repo, commit, file) in its `model`, gets a number after
  `MODELS` while Voicenux runs, and asks how high it is (`height`), since its pitch is unknown.
  The helper's `unpack` takes the model out of a zip and loads it `weights_only`.
- `src/api.rs` lets other apps control Voicenux (WebSocket and HTTP on 127.0.0.1:41967, on by
  default, but each app needs your OK first). Keep `API.md` in step with it. Raise `VERSION` there only for changes that break clients.
- `src/speech.rs` turns what you say into text, for apps (API `listen`, `transcribe`) and for the
  microphone in Find sounds, which only fills in the search: Whisper base in plain Rust with candle,
  on the processor. Voicenux downloads the model the first time (290 MB, pinned to a commit) into
  the data folder; Settings shows it and can remove it. `find-voice` matches names with
  `src/names.rs`, in every language. While an app listens, others do not hear you (`quiet`
  in `src/audio/rt.rs`). `find-sound` picks the sound with the most likes on MyInstants and
  keeps it off the soundboard (`src/soundboard/found.rs`, the last 50 used).
- `src/backup.rs` puts voices, sounds and settings into one zip (Settings → Backup) and loads it
  back. AI models and the speech model stay out, they download again.
- Users never touch a config file. Every option has a place in the app, `src/config.rs` only
  stores it. Options for tinkerers and experiments are switches in **Advanced settings**
  (`src/ui/advanced.rs`, like the flags of a browser): one line in `FLAGS` each, not in Settings.
- Everything a user can read comes in English, German, Spanish, French, Brazilian Portuguese,
  Italian, Polish, Russian and Turkish. Write the English text in the code and wrap it in `t()`
  (from `src/i18n.rs`), then add the text to every `po/*.po`. Names from data (voices, effects,
  sounds) go through `t_dyn()`. `make check` fails when a text is missing in a language. Talk to
  the user as a friend: "du" in German, "tu" in French and so on.
- Pictures are Fluent Emoji 3D (MIT) in `data/icons`. Add new ones to `scripts/fetch-icons.sh` and
  run `make icons`. Never draw own pictures for voices or sounds. The AI voices have Fluent
  pictures in the colors of the character, made by `scripts/character-icons.py`. All other emoji
  are in `data/emoji`, small, for the picture picker; `data/emoji.tsv` has their names in every
  language for the search. `make emoji` makes both again; run it after `make icons`.
- The sidebar, the settings and the list of keys use Lucide icons (ISC) instead: plain lines in
  the text color, made by `ui::icons::line`. Colored tiles behind them were tried and dropped.
  They are paths in `data/lucide/icons.tsv`, made Rune icons by `ui/icons.rs`. Add new ones to `NAMES` in
  `scripts/fetch-lucide.py` and run `make lucide`.
- Look: colorful and Voicemod-like is wanted: the Fluent Emoji 3D pictures, the blue gradient
  (deep blue to cyan), glow and lively animations. A flat libadwaita look, a game-icons look and
  a violet to pink gradient were tried and dropped again. No wiggle animations. Do not redesign
  without being asked.
- The building blocks are in `ui/widgets.rs` (buttons, pills, switches, sliders, the search
  field, menus, dialogs, notes) and the colors in `ui/theme.rs`. Use them, not new looks. Text
  fields are `widgets::input`: Rune's caret does not blink, so it is hidden and `widgets::caret`
  draws one that fades.
- Motion lives in `theme::motion` (springs, page and card transitions, the grid wave);
  `widgets::lift` grows cards under the pointer. Give siblings keys when a child may come
  before them, or they fade in again. Rune plays the exit of what is removed, not of what is in
  it: put the transition on the outer element. Check motion with Rune's `--strip` frames.
- The tool row of a page keeps its free end for dragging the window (`window_drag`). Page tools
  like the search (`widgets::search_field`) sit at the start, in line with the page below; a tool
  is a button with a label, not a bare icon, where there is room.
- Menus are drawn in the window (`widgets::open_menu`): they pop open, and a click next to one
  still does what it hits, like on other desktops. Right-click menus open at the pointer. Each
  dialog is one `ui::dialogs::Dialog`; a click next to it closes it, a dialog that would lose
  something passes `click_outside: false` to `widgets::dialog_frame`.
- Rune draws a frame only when `poll` says something changed: return true only then. Text fields
  of dialogs bind with `on_edit(fn)`, a plain function that finds its dialog anywhere in the
  stack: Rune calls it too when another dialog opens on top and takes the focus.
- Background sounds are real recordings: CC0 loops from Freesound in `data/ambience`, built into the
  app and listed in its `SOURCES.md`. `scripts/ambience.sh` cuts and levels them; add new ones
  there. Sounds made in code were tried and dropped: they sounded fake. Starter sounds come from
  MyInstants, as I asked: `src/soundboard/starter.rs` only has their links. Voicenux downloads them
  on the first start that is online and levels them when it loads them. Never put such clips in the
  repo. A new starter pack raises `PACK`, so older soundboards get the new sounds. **Find sounds**
  (`src/soundboard/online.rs`) searches MyInstants too. It reads the search page, and the page of
  each sound for its likes, since MyInstants has no API.
- The sounds of the switches (voice changer, hear myself, background, mute, and a voice picked by
  a shortcut) are Kenney's Interface Sounds (CC0) in `data/feedback`, made by
  `scripts/feedback.sh`. They play like a preview: only in your headphones, never into the
  Voicenux Microphone.

## Tests

- `make check` runs the unit tests: every effect, every voice (level and NaN), the texts in every language.
- `make e2e` runs `tests/e2e/run.py` against the real PipeWire graph: a fake microphone, test
  tones, and checks of what comes out of the Voicenux Microphone. Quit Voicenux first.
- `voicenux --headless <voice> [mic]` runs only the engine, good for poking at the graph with
  `pw-link -l` and `pw-record --target voicenux_mic`.
- Never test with injected input (XTest, ydotool, remote desktop portal). Drive the app with its
  own commands instead: `voicenux open <page>`, `voicenux voice <id>`, `voicenux sound <id>`.
- `voicenux --dialog keys|about|discord|trim:SOUND|stack:SOUND|find:WORDS|find-voices:WORDS|tour:PAGE:STEP|welcome:STEP`
  opens a dialog, the MyInstants or Hugging Face search or the tips of a page from one step on, in
  the running Voicenux, for screenshots.
- Rune renders without a window: `voicenux --snap file.png --scene voices|soundboard|voicelab|settings|advanced|keys|about|discord|welcome|tips|ask|stack --size 1180x760 --at 1`
  (pictures decode in the first second). `--script file.json` clicks and types, `--tree` dumps
  the elements. It starts a `State` of its own: give it a private `HOME` and `XDG_*`, and no
  PipeWire (`unshare -rnmpf`), so it touches neither your config nor the real graph.
- A real window for screenshots: Voicenux in `kwin_wayland --virtual` with its own `dbus-daemon`,
  PipeWire and `XDG_RUNTIME_DIR`, and `spectacle -b -n -f -o file.png`. `LANGUAGE=en` for English.
  A fake microphone fed by `pw-play` makes the meters move. Round the corners and add a shadow
  with ImageMagick for the README.

## Releases

Releases look like the ones of face-unlock and big projects such as Immich.
`.github/release-notes.sh <tag>` builds the notes: the entry from `CHANGELOG.md` (welcome and
highlights), a support section, every commit since the last release sorted by its prefix with
author and link, and the full changelog link. So commit subjects end up in public: keep them clear.
The `release` workflow builds packages for Debian 13, Ubuntu 26.04, Fedora and Arch, a Flatpak and an AppImage
(`packaging/`, see its README), tries each one, and attaches them to the release.

1. Read `git log <last tag>..HEAD` and pick the version: only fixes → patch, something new → minor,
   something that breaks or needs the user to act → major.
2. Take the README screenshots again of every screen that changed since the last tag, and add
   ones for new UI (`docs: new screenshots`).
3. Bump `version` in `Cargo.toml`, add the release to `data/io.github.voicenux.Voicenux.metainfo.xml`
   and the entry at the top of `CHANGELOG.md`, in one commit (`chore: 0.2.0`).
4. Push, then push the tag: `git tag v0.2.0 && git push origin main v0.2.0`. The `release` workflow
   stops before building when the tag and `Cargo.toml` disagree or the entry is missing.

A minor or major release (has `### Highlights`, gets a heading and the support section):

```markdown
## v0.2.0

_2026-11-02_

Welcome to Voicenux `v0.2.0`! One or two sentences on what this release is about.

<p align="center">
  <img width="720" alt="What the picture shows" src="https://raw.githubusercontent.com/voicenux/voicenux/v0.2.0/res/<file>.png">
</p>

### 🚨 Breaking changes

- Only if there are any: what changed, and what the user has to do.

### Highlights

- First highlight, a few words
```

The picture is optional: a README screenshot of what is new. The highlights stay a plain list.
A patch release is just a sentence or two, for example: "A small patch. Find sounds loads again."
The list of commits follows on its own.

- Write for users: what they notice, not how the code does it. Friendly and simple.
- Commands they type go in backticks, buttons and labels in bold.
- To change an old release: edit its entry, commit, then
  `gh release edit <tag> --title <tag> --notes "$(.github/release-notes.sh <tag>)"`.

## README

- Keep it short, like face-unlock: install as one-liners per distribution (`yay -S voicenux-bin`,
  the apt and dnf repositories), three steps to use it, and the rest in `<details>` blocks with a
  sentence or two and their screenshot.
- New UI (a page, a dialog) gets a screenshot in the README, next to the text about it. A real
  screenshot of it running, in English, in dark mode.
- Screenshots are only made right before a release (see Releases), not after each change. So a
  release never shows an old one.
- Keep the voice list in the README in step with `data/voices.toml`.
