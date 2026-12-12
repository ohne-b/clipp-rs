# Changelog

## Unreleased

## [v0.1.0-alpha.2](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.2) 2026-12-12

- feat: Discord Rich Presence now shows when you use clipp-rs and when capture is active, including replay buffering. Sharing is on by default. Turn it off under **Settings > General**. ([#34](https://github.com/ohne-b/clipp-rs/pull/34))
- feat: Toggle Replay from the title bar or the recorder menu with the same compact switch. ([#31](https://github.com/ohne-b/clipp-rs/pull/31))
- feat: Adjust recording audio levels with updated sliders and percentage readouts. ([#28](https://github.com/ohne-b/clipp-rs/pull/28))
- fix: The Replay switch responds immediately and returns to its previous state if the recorder rejects the change. ([#32](https://github.com/ohne-b/clipp-rs/pull/32))

## [v0.1.0-alpha.1](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.1) 2026-12-12

- feat: Press **F8** to save recent footage, **Alt+F7** to record a session or **F7** to take a screenshot. During a session, **F8** also adds a bookmark.
- feat: Capture a desktop, window or game. Set replay lengths, recording modes and storage limits, with separate presets for each game. ([#9](https://github.com/ohne-b/clipp-rs/pull/9))
- feat: Choose H.264, HEVC or AV1 recording, including 10-bit HDR with HEVC or AV1. Tune audio quality and filter microphone noise offline. ([#24](https://github.com/ohne-b/clipp-rs/pull/24))
- feat: Browse clips by game, preview them on hover and continue in fullscreen. Star favorites and jump to session bookmarks. ([#16](https://github.com/ohne-b/clipp-rs/pull/16))
- feat: Control capture and recording from the Windows notification area, even with the dashboard closed. ([#18](https://github.com/ohne-b/clipp-rs/pull/18))
- feat: Install for your Windows account without an administrator prompt. Desktop shortcuts, launch at sign-in and prerelease updates are optional.
- fix: Keep capture tied to the selected window when a game closes. ([#3](https://github.com/ohne-b/clipp-rs/pull/3))
- fix: Recognize games installed by the new Epic Games Launcher. ([#26](https://github.com/ohne-b/clipp-rs/pull/26))
- fix: Hide the yellow capture border when taking screenshots. ([#23](https://github.com/ohne-b/clipp-rs/pull/23))
- fix: Save recorder settings as you edit them and update favorites immediately. ([#21](https://github.com/ohne-b/clipp-rs/pull/21))
- fix: Show preview audio controls only for clips with sound. ([#22](https://github.com/ohne-b/clipp-rs/pull/22))
- fix: Export with timestamped filenames and offer a numbered copy when the filename is already taken. ([#25](https://github.com/ohne-b/clipp-rs/pull/25))
