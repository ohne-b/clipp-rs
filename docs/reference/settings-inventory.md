# Medal settings on Windows

Medal desktop **2648.673.1**, recorder **2648.3842.1**. The packaged sidebar
declares 25 settings destinations. A second search for literal settings links
across the renderer and its chunks returned the same 25. The tables group them
in sidebar order. Each row describes controls verified in the shipped page,
then compares them with clipp-rs. A label establishes that Medal offers a
choice. Its effect on a particular GPU, account or game remains inferred until
exercised. Runtime layouts, server entitlements and signed-in settings were
unseen. The original client stayed closed throughout this pass.

## Recording

| Medal page | Verified controls | clipp-rs behavior and gaps |
| --- | --- | --- |
| Capture Hotkeys | Per-action bindings, clip duration, screenshots, bookmarks, game switching, voice trigger phrases and a mic trigger test. Shipped keyboard defaults include F8 for a 30-second clip and bookmark, Alt+F7 for recording, F7 for a screenshot and F10 to switch game. | Engine hotkeys save recent footage, toggle a session, add bookmarks and take a screenshot. The replay picker offers the six durations from Medal’s renderer, from 15 seconds to five minutes. F8 can save and bookmark together. Voice recognition, device-specific bindings, multiple clip durations on different keys and hotkey game switching are gaps. |
| Recorder Settings | Manual capture, record entire game session, recording off, automatic or manual game switching, screenshots, adding a game and unhooking requested games. | Replay and manual sessions run in the engine after dashboard exit. Automatic session lifecycle on game launch/exit is a separate capability from identifying a clip’s game. |
| Quality | Recording preset, resolution, FPS, bitrate, software or GPU encoder, GPU selection, advertised codecs and quality warnings. The low preset in `renderer-QualityWarningList.js` combines 360p, 24 FPS and 3 Mbps. | Resolution, FPS, bitrate and H.264 encoder selection reach the capture worker. The pickers include 640 × 360, 854 × 480, 24 FPS and 3 Mbps. Automatic hardware fallback works. Explicit adapter selection and alternate video codecs are gaps. |
| Audio | Whole-PC or process audio, device and app selection, independent levels, optional separate tracks, mic selection/test, noise suppression with a gate threshold, push to talk, mono mic. | One playback endpoint and one mic, individually selectable or off, feed one stereo AAC mix. Each source has a recording level. Mono centers the mic before mixing. Process isolation, multiple outputs, separate tracks, mic test, suppression and push to talk remain gaps. |
| Video Overlays | Camera and virtual camera, peripheral layouts, size, position and a video preview. | These controls composite additional content into a recording. The local recorder saves the selected window or display directly. |
| Screen Recording | Monitor, screen recording on app start, switch to game capture when a game launches. | Choose a window or display. Saved display replay can resume at engine start. A previously selected window needs reselection. Automatic switching to and from games remains a gap. |
| Custom Game Settings | Search/add/remove a game and override mode, quality, hotkeys, audio and overlays. The sidebar marks the page online-required. | Global recording settings apply to each target. Offline per-game overrides would require a stable local game identity and an explicit fallback to global settings. |
| Auto Clipping | Event enablement and game-specific lists, including Steam achievements. The sidebar marks the page online-required. | Manual replay and bookmarks work offline. Recognition of game events would require a separate source of events for each supported game. |
| Live Streaming | Enable streaming, hotkey, destination platform and stream key. Sidebar visibility is conditional. | Broadcasting needs an external destination and falls outside local capture. |

## Cloud and storage

| Medal page | Verified controls | clipp-rs behavior and gaps |
| --- | --- | --- |
| Uploads | Automatic upload timing, link expiry, privacy and deleting local originals after cloud backup. | The library retains local originals. Export copies media to a user-selected file. Remote storage and sharing are outside scope. |
| PC Storage | Folder selection and migration, disconnected drive fallback, usage breakdown, limits, oldest-first cleanup, eligible file types, favorites protection, deletion confirmation and cloud sync. | The engine owns its managed local library, bounds the rolling buffer and reserves free space for exports. Trash, restore and manual permanent deletion work. Choosing/moving the recording folder, a library budget and opt-in cleanup would require recovery and ownership checks. |

## User settings

| Medal page | Verified controls | Applicability |
| --- | --- | --- |
| My Account | Profile, password, phone verification, account deletion and account standing. | Requires an account. |
| Connected Accounts | Link, reauthorize, disconnect and show linked accounts on a profile. | Requires third-party accounts. |
| Medal Discord Bot | Invite, connect and configure a bot for owned servers. | Publishes to Discord. |
| Subscription Billing | Plan, payment details, subscription management and transactions. | Paid service. |
| Devices | Pair mobile, inspect and sign out active account sessions. | Remote account sessions. Local audio/video hardware appears on Recording pages. |
| Medal AI | Training/data collection and entries for auto-trim, captions, clip expansion and montages. Some are labeled coming soon. | Data collection and editor/publishing features fall outside the local recorder. |
| Privacy & Security | Blocking, feed, game presence, Discord presence, streamer mode, discovery, messages, tags, shared albums, ad/research preferences and upload/comment defaults. | The local library has no public profile, feed, remote visibility or publishing settings. |

## App settings and footer

| Medal page | Verified controls | clipp-rs behavior and gaps |
| --- | --- | --- |
| Video Editor | Editor anti-aliasing with MSAA, FXAA and off. | Editor rendering is outside scope. |
| Sound Alerts | Master switch, volume, clip/bookmark sound or custom file, per-event switches for saves, screenshots, sessions, automatic clips, messages and disk-full warnings. | Optional Windows sound on session start and completed replay/session export. Per-event volumes, custom effects and bookmark alerts remain gaps. |
| Overlay | Enable overlay, overlay alerts and post-match recap. | The dashboard and Windows tray expose recorder status. An in-game overlay would require a separate rendering surface. |
| Notifications | Desktop popups, reminder to clip and categories for social activity, chats, uploads and game requests. | The local engine reports recording completion and errors to the tray. Reminders and granular desktop notification preferences are gaps. |
| Windows OS Settings | Sign-in startup, start minimized, automatic focus, quit on close, administrator launch, Windows Game Mode and hardware-accelerated GPU scheduling. | Setup already offers an opt-in recorder launch at sign-in. Closing the dashboard leaves capture alive. Tray Quit finalizes it. A dashboard control for sign-in startup is a gap. Game Mode, GPU scheduling and elevation affect the host beyond the recorder. |
| Advanced | Capture compatibility switches, HDR, disk/RAM buffer, frame-rate mode, aspect ratio, cursor, naming template, title from game events, author watermark, automatic links, hardware acceleration, developer/SDK modes and reset. | Disk replay, fixed output cadence, aspect-preserving fit and mouse cursor inclusion are implemented. RAM replay, HDR, alternate framing, custom naming and capture-backend overrides remain gaps. Links, SDK and author branding have no local recording requirement. |
| Language | Client locale picker in the sidebar footer. | clipp-rs currently has English UI text. |

## Other entry points and evidence

| Entry point | Verified surface and local comparison |
| --- | --- |
| Settings search, footer and Help | Search indexes sections and rows. The footer shows client/recorder versions and release channels. `renderer-HelpPage.js` offers release notes, early-access changes, log collection/submission and café configuration. clipp-rs has version and update controls. Sending logs and remotely managed venue settings fall outside offline recording. |
| Title bar and Library | Quick capture and hotkey management lead back to the recording controls. `renderer-LibraryBar.js` includes date and file-size sorting and filters for games, local files, imports and sessions without bookmarks alongside people, hashtags and upload state. clipp-rs supports local search, date ordering, game/type filters, Sessions, Screenshots and Trash. File-size sort and unbookmarked-session filters are gaps. |
| Storage and diagnostics dialogs | The storage modal shows a usage breakdown and leads to PC Storage. The developer SQLite inspector lists keys, sources, values and defaults. Reset has its own confirmation. clipp-rs can restore shortcut defaults. |
| Playback | `renderer-MedalPlayerSettings.js` includes speed, quality, volume and fullscreen controls alongside sharing. The local player supports seeking, bookmarks, mute and fullscreen. The Medal bundle also serves embedded players, so the exact desktop playback menu remains unseen. |

The archive SHA-256 was
`780925edacd4b054de201d1aab75c9232d1edb428d8b2dc920fb46df5b81c45b`.
Packed members were read at the offsets in the ASAR header and checked
against their declared SHA-256 before inspecting them. Under `chunks/`,
`renderer-SettingsLayout.js` contains the routes, groups and availability
checks. `renderer.min.js` at the archive root contains the settings search
registry. Page chunks use the names above, including `renderer-Uploads.js`,
`renderer-WindowsSettings.js`, `renderer-OverlayRoute.js` and
`renderer-NotificationPreferences.js`. `renderer-constants-settings.js`
contains defaults. `renderer-useAvailableAudioDevices.js` contains both
source mixers. Medal’s shipped defaults disable cursor capture and set mic
gain to 50. clipp-rs preserves its existing visible cursor, unity gain and
disabled microphone on upgrade.

The local comparison follows dashboard settings through Configure, validation,
the encoder worker, audio mixer and export. Earlier Windows fixture runs
cover actual encoding, replay, playback, devices and Trash.
[Recording and library traces](workflows.md) · [Windows fixture results](../verification.md) · [Build fingerprint](../../evidence/build.json)
