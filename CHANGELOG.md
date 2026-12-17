# Changelog

What each release brings, newest first. The [GitHub releases](https://github.com/voicenux/voicenux/releases) add every commit that went into it.

## v0.6.3

_2026-12-17_

Two new things for the soundboard. **Pause** holds your sounds and **Resume** lets them go on from the same spot: with the new button, Ctrl+P, `voicenux pause` or a global shortcut. And if others should hear only the sound and not you, turn on **Mute my microphone while a sound plays** in Settings.

## v0.6.2

_2026-12-14_

A small patch for shortcuts, mostly on GNOME. **Set up shortcuts** now works after you closed the desktop's dialog, **Change shortcuts** opens GNOME Settings, and the keys show as keycaps. To change the key of a voice or sound that your desktop already saved, Voicenux now takes you to the desktop's settings, and on KDE **Remove** frees the key right away.

## v0.6.1

_2026-12-09_

A small patch. Voicenux no longer closes when you add a voice in **Find AI voices**. And when you pick an AI character in **Voicelab** that is not downloaded yet, it offers the download right away.

## v0.6.0

_2026-12-07_

Welcome to Voicenux `v0.6.0`! A new window that moves more smoothly, a sound editor for the soundboard, and backups of everything you made.

<p align="center">
  <img width="720" alt="The Sound editor for Drum Roll: a blue frame over the waveform, white curves where it fades in and out, a yellow volume line with two points that gets louder, and Speed, Backwards and Reset volume under it" src="https://raw.githubusercontent.com/voicenux/voicenux/v0.6.0/res/editor.png">
</p>

### Highlights

- A new window, made from scratch: faster and smoother, with buttons and cards that bounce when you press them
- The **Sound editor** works like a video editor: cut a sound, fade it in and out, draw its volume, change its speed or play it backwards
- **New stack** puts sounds one after another and over each other, on one button
- **Settings → Backup** saves your voices, sounds and settings in one file. Load it to get them back, or on another computer
- Voicenux as an AppImage, for any distribution
- Drag a voice or sound by its picture, and a line shows where it lands
- Sounds show on their frame how far they played
- Click the soundboard volume to type it
- The plain tray icon is now the default for everyone. The blue logo is still in **Settings**
- A **Donate** button in the sidebar, if you want to support Voicenux. Its × or **Settings** hides it

## v0.5.0

_2026-11-25_

Welcome to Voicenux `v0.5.0`! Find more AI voices on Hugging Face, and share your own voices with friends.

<p align="center">
  <img width="720" alt="Find AI voices: a search for spongebob lists SpongeBob voices from Hugging Face with who made them, their size and likes, a button for their page and a plus to add each" src="https://raw.githubusercontent.com/voicenux/voicenux/v0.5.0/res/find-voices.png">
</p>

### Highlights

- **Find AI voices** on the voice page searches Hugging Face for more. Pick one, say how high it is, and it joins your voices
- **Export** in Voicelab saves a voice as a file. Your friends drop it on Voicenux, or use **Import a voice**
- Delete your own voices right on the voice page, with **Undo** if you change your mind. Their cards now have a mark
- The star next to a voice's name makes it a favorite
- A short sound when a shortcut changes your voice
- Apps like the Stream Deck plugin work without a trip to Settings. Voicenux still asks before each new one
- Lots of fixes for AI voices, the soundboard, the welcome dialog and more

## v0.4.0

_2026-10-30_

Welcome to Voicenux `v0.4.0`! Voicenux now speaks seven more languages, and it understands what you say: search sounds by voice, or let a Stream Deck key find a sound for you.

<p align="center">
  <img width="720" alt="Find sounds next to the soundboard, with a microphone button next to the search field. It lists applause sounds from MyInstants with their likes and views" src="https://raw.githubusercontent.com/voicenux/voicenux/v0.4.0/res/soundboard.png">
</p>

### Highlights

- Voicenux in Spanish, French, Brazilian Portuguese, Italian, Polish, Russian and Turkish
- Say what you look for: the microphone button in **Find sounds** fills in the search
- Apps can find sounds and voices by what you say, like the new **Say a Sound** key of the Stream Deck plugin
- The speech recognition runs on your computer, nothing you say goes online. It downloads the first time you use it, and **Settings** can remove it
- A short sound when you turn the voice changer, **Hear myself**, the background or mute on or off. Only you hear it, and **Settings** has its volume
- Your EasyEffects microphone effects run before the voice without asking. Turn it off in **Advanced settings**

## v0.3.0

_2026-10-27_

Welcome to Voicenux `v0.3.0`! Voicenux now asks before another app may control it, and the soundboard tells you when Discord may filter out your sounds.

<p align="center">
  <img width="720" alt="Allow Voicenux Plugin to control Voicenux?: a dialog with the path of the plugin, Open folder, and Do not allow or Allow" src="https://raw.githubusercontent.com/voicenux/voicenux/v0.3.0/res/ask.png">
</p>

### Highlights

- Voicenux asks before an app, like the Stream Deck plugin or a script, may control it
- A note on the soundboard when Discord may filter out your sounds, with what to change in Discord
- The mouse wheel moves sliders, in round steps, and stops where the voice started out
- You hear a voice change while you drag its slider
- A random favorite: the arrow next to **Random voice**, or `Ctrl+Shift+R`
- Starred sounds come first on the soundboard
- **Advanced settings** for tinkerers, at the bottom of Settings

## v0.2.0

_2026-10-19_

Welcome to Voicenux `v0.2.0`! The AI voices now run on AMD graphics cards too, and the first start asks whether Voicenux should start with your computer. AMD support is brand new, so please tell us in an issue how it works on your card.

### Highlights

- AI voices on AMD graphics cards from the RX 6000 series on. Voicenux finds your card by itself
- The welcome screen asks about **Start with the computer**
- New API actions `sound-restart`, `sound-toggle` and `sound-overlap`, so a Stream Deck key can play a sound its own way

## v0.1.0

_2026-10-18_

Welcome to Voicenux `v0.1.0`, the voice changer for Linux! Change your voice in real time in Discord, games, OBS and any other app.

<p align="center">
  <img width="720" alt="Voicenux with the Baby voice selected: a grid of voice cards, the voice with its pitch settings on the right, and the switches for voice changer, hear myself and background at the bottom" src="https://raw.githubusercontent.com/voicenux/voicenux/v0.1.0/res/voices.png">
</p>

### Highlights

- 59 voices in seven categories, from Baby and Granny to Demon, Robot, Underwater and Auto-Tune
- 10 AI voices like SpongeBob, Darth Vader and GLaDOS, best with an NVIDIA graphics card
- Real recorded background sounds, like rain, a campfire, a stadium crowd or a thunderstorm
- The Voicenux Microphone for Discord, OBS, games and every other app, or as your default microphone
- Hear myself, mute, noise suppression, a noise gate and your EasyEffects before the voice
- A soundboard with starter sounds, folders and your own files: trim them, or find new ones on MyInstants
- Voicelab: build your own voices from 26 effects
- Folders, favorites and drag and drop for voices and sounds
- Global shortcuts, keys in the app, a tray icon, a command line and an API for the Stream Deck
- Tips on the first visit of each page
- English and German
- Packages for Debian 13, Ubuntu 26.04 and Fedora
