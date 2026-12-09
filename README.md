# VI-Radio
Windows desktop radio and system controls built with Rust and GPUI Kit. The catalog includes 24 stations, local cover artwork, a shared UTC broadcast clock and a local audio library.

## Run on Windows

Extract the Windows ZIP and launch `VI-Radio/vi-radio.exe`. Bundled tools live in `VI-Radio/bin`; the app creates its data folder as `VI-Radio/data` on first launch. Its optional GuguPlayer installer is next to the executable.

## Build from source

Install the Rust MSVC toolchain, Visual Studio C++ Build Tools and the Windows SDK. Put FFmpeg and the standalone `yt-dlp.exe` on PATH. The Windows `curl.exe` handles updates. For the optional GuguPlayer resolver, run `./scripts/install-gugu.ps1` with Python installed. GuguPlayer updates also use Git.

```powershell
cargo build --locked --release --bin vi-radio
cargo build --locked --release --no-default-features --bin vi-radio-audio
cargo run --locked --release --bin vi-radio
```

The second build produces the small `vi-radio-audio.exe` helper next to `vi-radio.exe`; the app uses it so playback never reloads the full UI binary.

Build the compact FFmpeg tools with `bash scripts/build-audio-tools.sh` on Linux (MinGW, make and nasm). Run `./scripts/package.ps1` after a release build to create `target/VI-Radio-Windows-x64.zip`. To package an already compiled Windows binary, pass its path with `-App`. To bundle another FFmpeg distribution, pass its executable with `-Ffmpeg`.

Pushing a `vX.Y.Z` tag runs `.github/workflows/release.yml`, which builds the app and audio tools on GitHub, publishes the ZIP, and attaches `vi-radio.exe` and `vi-radio-audio.exe` for the updater. The tag must match the `Cargo.toml` version.

Use **Alt+Shift+R** to show or hide the overlay. Use up/down to switch modes, left/right to browse, Space or Enter to confirm, and Tab to cycle system information. Clicking a tile activates it immediately. Esc or a click on the central background returns to the previous window while playback continues. Switching to another app with Alt+Tab also hides the overlay and leaves focus in the app you selected.

Click the VI-Radio tray icon to show the overlay. Right-click it to show or hide the overlay, open settings, stop playback, or quit. Settings also opens from the first computer tile and has a Quit button below Updates. In settings, left/right or Page Up/Down changes categories on non-value rows, Enter adjusts a value, and Delete resets the selected item. Launching the app a second time displays an information dialog and leaves playback alone.

## Program files

On first launch the app creates `VI-Radio/data/radio-library.json` and the station covers under `VI-Radio/data/covers`. Paths in the library are relative to `data/`. Keep the app folder writable; set `VI_RADIO_HOME` to use a different location. The bundled YouTube single-track schedule has 838 entries across 22 music stations. Each entry carries its video ID, duration in milliseconds, title, artist and original program position. The 25 entries awaiting a matching recording are kept under each station's `pending` list. These include the five talk programs on The Wipe and WKTT. Pending entries take no time on the broadcast clock.

Custom programs can use YouTube or Bilibili. The first cue starts at zero. An optional `mix` uses one long recording with multiple cues. The bundled catalog supplies YouTube single-track programs. Select that source and arrangement in Playback settings to browse it.

Add entries to the top-level `local` array and restart to reload the library.

```json
{"path":"music/night-drive.flac","title":"Night Drive","artist":"Example Artist"}
```

Preferences are in `settings.json`. Set `VI_RADIO_HOME` to use a separate data directory. Proxy passwords use Windows Credential Manager. In **Updates**, configure the release repository as `owner/repository`. Software releases use a semantic version tag and a `vi-radio.exe` asset with a GitHub SHA-256 digest. A verified software update is installed after the application exits.

## Verify playback

```powershell
cargo test --locked --no-default-features
```

These tests cover broadcast boundaries, PCM gain, update integrity and native local playback. The playback test uses FFmpeg and a dummy audio device. All seven computer tiles use Windows APIs directly. Do Not Disturb uses the Quiet Hours service. Airplane mode, energy saver and night light use internal Windows settings handlers. Energy saver controls “Always use energy saver”. Tiles show the requested state immediately and reconcile with Windows after the change. Windows policies or differences between OS builds can make a control unavailable.

The catalog includes 22 supplied station logos and two station-name covers, embedded in the executable and copied to `data/covers` on first launch. Brand outlines are derived from [Simple Icons](https://simpleicons.org/).
