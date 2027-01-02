<p align="center"><img src="docs/pictures/logo.png" width="96" alt=""></p>
<h1 align="center">HussEcho</h1>
<p align="center"><b>Press one key and the last moments of your game become a clip.</b><br>Free and open source, for Windows 10 and 11. No account, no ads, no tracking.</p>
<p align="center"><a href="../../releases/latest/download/HussEcho-Setup.exe"><b>⬇ Download HussEcho-Setup.exe</b></a></p>

![The library: every clip, sorted into a folder per game](docs/pictures/library.png)

## Install

1. Download **[HussEcho-Setup.exe](../../releases/latest/download/HussEcho-Setup.exe)** (about 127 MB) and open it.
2. If Windows says it protected your PC, click **More info**, then **Run anyway**. That shows up because the installer isn't signed with a paid certificate.
3. Click through and start HussEcho. It asks a few questions the first time, then keeps recording in the background.
4. Press **Alt + F10** when something good happens: the last 30 seconds are saved as a clip. You can change the key and the length.

It installs just for you and needs no admin rights. Remove it any time in Windows Settings > Apps. Your clips stay.

## What it does

### Every monitor in one clip
Tick the monitors you want and each one is saved as its own picture inside the clip. Watch any of them afterwards, keep only the ones you want, or copy several side by side. Each monitor can have its own quality.

![The player with the monitor map on the right](docs/pictures/player.png)

### Turn sounds up or down after the fact
Game, voice chat, browser, music and your mic are recorded separately, so you can change the volume of each while you watch and when you copy the clip.

### Your camera on your clips
Switch it on with **Shift + F8** or in the recording menu, and your camera is saved with each clip as its own picture. Drag it where you want afterwards, make it bigger or smaller, pick a shape and a border, remove your background, or take it off again. It is off every time HussEcho starts, until you switch it on.

### Your keys on your clips
See which keys you pressed while you watch a clip. Drag them where you want, change their size, or save a copy with them in the picture for your friends. Only game keys (W A S D, Space, Shift, 1-5, the mouse buttons and a few more) are noted, only while a game is in front and its chat is closed, and they stay on your PC with the clip. Switch it off in **Settings > Hotkeys > Show keys on clips**.

### Home shows what's new
Your new clips, edits you left half done, clips from this day in earlier years, and your games. Don't want it? Switch it off and HussEcho opens with your library.

![Home with the newest clips](docs/pictures/home.png)

### Your look
Flat, Glass or Light, in your own colours, with your own picture behind it if you like. The sidebar can shrink to its icons.

![Appearance: theme, colours, buttons and corners](docs/pictures/look.png)

### Editor built in
Trim, cut out parts (most trims take under a second), add text and captions, join clips into one video, or make a GIF.

![Picking clips for a new edit](docs/pictures/editor.png)

### And the rest
- **Light on your PC**: your graphics card does the recording, and the app is written in Rust.
- **Copy for Discord**: shrinks a clip to fit the upload limit, ready to paste.
- **Folders per game**, with the game's icon. Give any folder your own icon with a right-click.
- **Import** your old clips from Medal and other clip apps, with their dates and folders.
- **Your own cloud**: back clips up to a NAS folder, Google Drive or a server of yours. Nothing is uploaded unless you connect one.
- **Admin games**: can run as administrator so your clip key works in those too.

## Good to know

- When there is a new version, HussEcho shows a pop-up. Click **Install**, then **Restart**, or **Done** to get it at the next start (up to version 1.1.1: click **Restart HussEcho**). It can also do that alone while you are away: **Settings > App Settings > Update by itself**. Version 1.0.0 can't do this yet, so download the new installer once.
- Only one can record at a time, so close the original Echo first if you have it. They share the same settings and clip library.
- The games in the pictures are made up for this page.

## Credits and licence

HussEcho is Huss's own version of **[Echo](https://github.com/Resister0/echoclip)**, the open-source clip recorder by its original makers, who did most of the work here. It is based on Echo 2.0.68 and changed since December 2026. It isn't made or supported by them, so please don't send them HussEcho problems. Their readme is in [README-ECHO.md](README-ECHO.md).

What's different: clips with every monitor, quality per monitor, a new look and name, a folder as the cloud, many fixes ([FIXLOG.md](FIXLOG.md)), and everything that talks to the original's servers is switched off (accounts, Community, share links, statistics).

**Open source. Download it, use it, change it, share it, build your own version from it.** The licence is the GNU GPL, version 3 or later ([LICENSE](LICENSE)): if you share your own version, share its source too and keep the credits. No warranty. The installer also contains FFmpeg, mpv, rclone and the Vulkan loader.

Building it yourself: `setup.cmd` once, then `build.cmd`. The installer comes from `packaging/windows/build.sh`.
