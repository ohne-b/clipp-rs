# Changelog

## Unreleased

- feat: Choose Quality or Performance for H.264, HEVC and AV1 recording. HEVC and AV1 also support 10-bit HDR. New installations start at 20 Mbps for 1080p60.
- feat: Choose 160, 256 or 320 kbps per AAC track and optionally suppress microphone noise offline.
- feat: Recorder settings, shortcuts and game presets save as you edit them.
- fix: Library stars update immediately, and opening a Library view keeps the window layout steady.
- fix: Task Manager identifies the dashboard and recorder as **clipp-dashboard** and **clipp-engine**.

- fix: Show playback controls over fullscreen video. Library previews show a speaker only when the clip has an audio track. Clicking it toggles preview sound on the card.

- fix: Ease from clip thumbnails into hover playback with matching framing and consistent card controls. Return to the Library with the title-bar Back arrow.

- feat: Browse larger Library cards, unmute a clip on hover and continue its preview in fullscreen.

- fix: Show the game icon, clip title, recording time and file size in one row above playback.
- fix: Return to the Library without rebuilding the current page’s artwork. Keep video visible around the recorder menu’s rounded corners and show when the screenshot shortcut is unassigned.
- feat: See saved media usage and free drive space at the bottom of the Library sidebar.
- feat: Choose Desktop, Game or Window capture. Save automatic Game capture before launch and keep the selected game when switching apps.
- feat: Give each game its own clip length, video and audio settings, and choose clips, automatic full sessions or recording off.
- fix: Recognize games such as Rocket League when the store starts a separate launcher.
- feat: Browse game collections, search the game filter, star recordings and find large files or sessions without bookmarks.
- feat: Filter clips by several games at once. Selected games share one toolbar row with sort and search, with a count for selections that do not fit.
- feat: Choose application audio, test the microphone, use push-to-talk and export separate audio tracks.
- feat: Assign a second replay length and shortcut, choose a library folder and set an optional storage limit.

- feat: Install clipp-rs for the current Windows account, choose its folder and configure launch at sign-in.
- feat: Control recording from a native dark tray menu with a session checkmark and a Capture submenu.
- feat: Check for signed Windows updates under **Settings → Updates** and opt into prereleases.
- feat: Press **F8** to save recent footage, **Alt+F7** to record a session or **F7** to save a PNG in the Screenshots tab.
- feat: Browse recordings by game, preview a clip on hover and export the original video or screenshot.
- feat: Press **F8** during a session to add a bookmark and save recent footage. Open the session to jump to a bookmark or watch in fullscreen.
- fix: Reselect another window after a game closes. Screenshots and recordings stay tied to the window you picked. ([#3](https://github.com/ohne-b/clipp-rs/pull/3))
