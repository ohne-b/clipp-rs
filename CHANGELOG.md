# Changelog

## Unreleased

- feat: Record additional Windows output devices, such as the game, chat and music channels of a hardware or virtual mixer, each with its own level and optional separate track. ([#211](https://github.com/ohne-b/clipp-rs/pull/211))
- feat: Record a display, window or game on macOS 15 and later. The Mac preview includes separate downloads for Apple silicon and Intel, menu bar controls, application audio and hardware encoding where available. ([#103](https://github.com/ohne-b/clipp-rs/pull/103))
- feat: Open the most recent saved clip in a standalone player with an optional global shortcut. ([#208](https://github.com/ohne-b/clipp-rs/pull/208))

## [v0.1.0-beta.1](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-beta.1) 2026-12-29

- feat: Record and play back clips on Linux with the AppImage or Debian package. ([#83](https://github.com/ohne-b/clipp-rs/pull/83))
- perf: Windows HDR recording reuses converted frames when the screen stays unchanged. ([#111](https://github.com/ohne-b/clipp-rs/pull/111))
- perf: The recorder stays responsive while it cleans up completed exports. ([#110](https://github.com/ohne-b/clipp-rs/pull/110))
- perf: Move large selections to Trash and restore them faster. ([#108](https://github.com/ohne-b/clipp-rs/pull/108))
- perf: Open the Games page faster in large libraries. ([#109](https://github.com/ohne-b/clipp-rs/pull/109))
- perf: Recover long recording sessions faster after an interruption. ([#116](https://github.com/ohne-b/clipp-rs/pull/116))
- fix: Keep the final frames of a recording while the encoder finishes writing. ([#177](https://github.com/ohne-b/clipp-rs/pull/177))
- fix: Verify recovered recordings before discarding saved segments. ([#123](https://github.com/ohne-b/clipp-rs/pull/123))
- fix: Recover interrupted library saves without bringing back deleted media. ([#124](https://github.com/ohne-b/clipp-rs/pull/124))
- fix: Keep queued audio when a recorded Windows application closes. ([#160](https://github.com/ohne-b/clipp-rs/pull/160))
- fix: Keep the microphone off when the device list refreshes during a settings change. ([#184](https://github.com/ohne-b/clipp-rs/pull/184))
- fix: Preserve your edits if playback of a selection fails. ([#173](https://github.com/ohne-b/clipp-rs/pull/173))
- fix: Keep render results and cancellations tied to the edit that started them. ([#132](https://github.com/ohne-b/clipp-rs/pull/132))
- fix: Restore the previous Windows shortcuts if a change fails. ([#129](https://github.com/ohne-b/clipp-rs/pull/129))
- fix: Retry AMD hardware encoding on Windows and show which encoder is active. ([#138](https://github.com/ohne-b/clipp-rs/pull/138))

## [v0.1.0-alpha.10](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.10) 2026-12-25

- fix: Recording can recover from brief encoder stalls and keep the last frames when you stop during recovery. If capture still falls behind, the error tells you whether the delay affected video or audio. ([#80](https://github.com/ohne-b/clipp-rs/pull/80))
- fix: Custom replay lengths and storage limits stay visible in Settings and survive unrelated edits. The storage warning also appears for custom limits that can delete older recordings. ([#78](https://github.com/ohne-b/clipp-rs/pull/78))
- fix: The clip editor keeps up to 120 characters of the original title and adds “ – Clip” only when it fits. ([#78](https://github.com/ohne-b/clipp-rs/pull/78))
- fix: Update checks can find prereleases farther back in the release history and accept extra details in update metadata. ([#78](https://github.com/ohne-b/clipp-rs/pull/78))

## [v0.1.0-alpha.9](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.9) 2026-12-21

- feat: Trash now permanently deletes each item after **30 days** by default. Items already in Trash get a fresh timer on upgrade. Choose **Never**, **7 days**, **14 days** or **30 days** in **Settings > Storage > Auto-empty Trash**. A storage limit can still remove items sooner. ([#75](https://github.com/ohne-b/clipp-rs/pull/75))
- feat: Select multiple items in Trash to restore or permanently delete them together. **Empty Trash** clears every page, including items hidden by filters, after confirmation. ([#74](https://github.com/ohne-b/clipp-rs/pull/74))
- fix: Clips disappear from the library as soon as you move them to Trash. If the recorder rejects the change, they reappear. ([#74](https://github.com/ohne-b/clipp-rs/pull/74))
- feat: Open Updates from the new shortcut above Settings when an update is available. ([#71](https://github.com/ohne-b/clipp-rs/pull/71))

## [v0.1.0-alpha.8](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.8) 2026-12-18

- perf: Use less memory when browsing clips, playing videos and exporting high-quality edits. ([#67](https://github.com/ohne-b/clipp-rs/pull/67))
- fix: Keep the editor playhead moving smoothly while the filmstrip loads. ([#68](https://github.com/ohne-b/clipp-rs/pull/68))

## [v0.1.0-alpha.7](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.7) 2026-12-18

- feat: Turn on hardware acceleration in **Settings > General** to draw the dashboard with the GPU. Software rendering remains the default. ([#64](https://github.com/ohne-b/clipp-rs/pull/64))

## [v0.1.0-alpha.6](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.6) 2026-12-17

- feat: Trim clips on a filmstrip, preview your selection and save it as a new clip while keeping the original intact. ([#59](https://github.com/ohne-b/clipp-rs/pull/59))
- feat: Choose an audio track and file size limit, then export an MP4 or copy it to paste into a chat. ([#59](https://github.com/ohne-b/clipp-rs/pull/59))
- feat: Adjust playback volume across clips or turn on **Start clips muted** in Settings. ([#55](https://github.com/ohne-b/clipp-rs/pull/55))
- feat: Choose the warm brown and copper OhneB theme or the black OLED theme in Settings. ([#60](https://github.com/ohne-b/clipp-rs/pull/60))
- perf: Browse large libraries and drag the editor playhead more smoothly. ([#59](https://github.com/ohne-b/clipp-rs/pull/59))
- fix: Prevent transparent edges from flashing when resizing the library, player or editor. ([#59](https://github.com/ohne-b/clipp-rs/pull/59))

## [v0.1.0-alpha.5](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.5) 2026-12-15

- feat: Try clipp-rs on Windows 10 22H2 x64 (build 19045). Windows 10 support is experimental. ([#51](https://github.com/ohne-b/clipp-rs/pull/51))
- feat: Select a display on Windows 10 for borderless recording and screenshots. This captures everything visible on that display. Selecting a game or window keeps other apps out of the recording, but Windows 10 may show a yellow border. ([#52](https://github.com/ohne-b/clipp-rs/pull/52))
- fix: Open a clip in fullscreen directly from a library card without a startup flash. Playback controls now appear from the first frame. ([#50](https://github.com/ohne-b/clipp-rs/pull/50))

## [v0.1.0-alpha.4](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.4) 2026-12-15

- feat: Watch clips at 0.25× to 2× speed, skip five seconds with the arrow keys, and find bookmarks on the timeline. Playback speed leaves the saved file unchanged. ([#47](https://github.com/ohne-b/clipp-rs/pull/47))
- feat: Select multiple clips or screenshots to move them to Trash together. Use the three-dot menu on a card to export or delete a single item. ([#47](https://github.com/ohne-b/clipp-rs/pull/47))
- fix: Moving the mouse brings back the fullscreen controls. The library scrollbar now stays clear of clip cards, even in narrow windows. ([#47](https://github.com/ohne-b/clipp-rs/pull/47))
- feat: Preview and copy a diagnostic report under **Settings > About**. The report stays local and is never uploaded automatically. ([#46](https://github.com/ohne-b/clipp-rs/pull/46))
- fix: The recorder menu stays open while you adjust quick settings. ([#45](https://github.com/ohne-b/clipp-rs/pull/45))
- fix: Discord keeps the game name and elapsed time when you switch away from a game with Alt+Tab. ([#44](https://github.com/ohne-b/clipp-rs/pull/44))

## [v0.1.0-alpha.3](https://github.com/ohne-b/clipp-rs/releases/tag/v0.1.0-alpha.3) 2026-12-13

- update: **Upgrading from Alpha 1 or Alpha 2?** Quit clipp-rs from the system tray and run the setup EXE below once. Older versions require separate signature files. Starting with Alpha 3, the updater verifies the installer using the signature in `latest.json`. ([#42](https://github.com/ohne-b/clipp-rs/pull/42))
- feat: Discord Rich Presence now shows the name and icon of a recognized game while you record or buffer a replay. Game sharing is on by default. Turn off **Show game name and icon** in **Settings > General** to keep your game private while sharing your clipp-rs status. ([#39](https://github.com/ohne-b/clipp-rs/pull/39))
- feat: Discord shows elapsed time for the current game and keeps your clipp-rs status visible when capture is idle. Switching between replay and recording keeps the timer running. ([#43](https://github.com/ohne-b/clipp-rs/pull/43))
- feat: Press **Esc** in the library search field to clear the text and keep your other filters. ([#37](https://github.com/ohne-b/clipp-rs/pull/37))
- fix: Storage settings now distinguish the current library from a folder change that takes effect after a restart. ([#37](https://github.com/ohne-b/clipp-rs/pull/37))
- fix: Long notifications wrap, and the update progress bar spans the available width. ([#37](https://github.com/ohne-b/clipp-rs/pull/37))
- fix: Hover highlights and search focus are more subtle. Recording shortcuts highlight as a group with space around the keys. ([#38](https://github.com/ohne-b/clipp-rs/pull/38))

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
