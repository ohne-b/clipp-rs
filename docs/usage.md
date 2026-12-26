# Recording, clips and shortcuts

[Replay](#save-the-last-few-seconds) · [Sessions](#record-a-session) · [Shortcuts](#shortcuts) · [Library](#library) · [Edit a clip](#trim-and-share-a-clip)

See [Linux recording options](linux.md#make-your-first-clip) for desktop permissions,
shortcuts and differences between Wayland and X11.

## Save the last few seconds

1. Open **Settings → Capture**. Choose a display, window or game. If the game
   isn't running yet, choose **Game → Automatically detect a game**.
2. Set the clip length in **Video & replay** and turn on **Replay** in the title bar.
3. Wait for **Replay buffer active**. Press <kbd>F8</kbd> or click **Clip 30s**.
   The button shows your chosen length. A new buffer saves whatever it has so far.

[Replay can be on while waiting for a game](images/replay-enabled.png).
If the game stays undetected, choose **Settings → Capture → Add custom game**.
Pick the executable that owns the game window and select **Save game**.
The recorder checks open windows again and follows the selected game through Alt+Tab.

Click the source in the title bar to open the [recorder menu](images/quick-recorder.png).
You can switch microphones there or open **Recorder settings**.

## Shortcuts

| Default | Action |
| --- | --- |
| <kbd>F8</kbd> | Save recent footage. During a session, also add a bookmark. |
| <kbd>Alt</kbd> + <kbd>F7</kbd> | Start or stop a session |
| <kbd>F7</kbd> | Take a screenshot |

In [Keyboard shortcuts](images/shortcuts.png), select an action and press the
new combination. Release the key to apply it or press Esc to cancel. Use a
letter, digit or F1–F24 except F12, with optional Ctrl, Alt, Shift or Win.
The trash button clears a binding. **Shortcut help → Restore defaults** resets them.

Only replay and bookmark can share a key. For two clip lengths, add a second
duration in **Video & replay** and assign its shortcut. Both use the same buffer.
You can change either length during a session. The recorder keeps enough
footage for the longer shortcut. If you increase the length, the buffer
fills as you record. Shortcuts work with the dashboard closed.

## Record a session

Click **Long recording** or press **Alt+F7**. Press it again to finish.
During a session, **F8** saves recent footage and marks the moment even with
Replay off. Open **Sessions**, select the video and choose a time in
[Bookmarks](images/playback-bookmarks.png).

Closing the dashboard keeps recording. Click the tray icon to reopen it.
Right-click for [Record session and Capture](images/tray-menu.png).
**Quit** finishes the session and stops the recorder.

## Game presets

Open [Settings → Game presets](images/game-presets.png) and select a detected
game or its executable. Turn on Replay to use the preset automatically.

| Mode | When the game is captured |
| --- | --- |
| Clips | Buffer recent footage |
| Full session | Start recording immediately |
| Off | Disable video recording for this game |

With Replay off, **Alt+F7** still starts a session in Clips or Full session mode.
Overrides for length, quality, cursor and audio save as you choose them.
**Use default** follows global settings. Game and Window capture follow the
executable. Desktop capture always uses global settings. Finish a session
before changing its recording settings. You can still edit other games.

## Sound and video

### Video quality

New installs use [Automatic, H.264, Quality and 20 Mbps](images/recording-video.png)
for 1080p at 60 FPS. That's about 9 GB per hour before audio. Upgrades keep
your bitrate. If recording stutters, try **Performance**.

| Goal | Try |
| --- | --- |
| Smaller files | 640 × 360, 24 FPS and 3 Mbps |
| Sharing across devices | H.264 |
| Fast motion or higher resolution | Raise the bitrate up to 100 Mbps |
| More detail at the same size | HEVC or AV1. Check playback support first. |
| HDR | HEVC or AV1 with 10-bit HDR. Enable Windows HDR and test a short clip on an HDR display. |

**Automatic** tries hardware first, then software for the same codec.
Software AV1 can use a lot of CPU. Windows may need the HEVC or AV1 extension.
HDR conversion requires AVX and F16C. **Record mouse cursor** includes the pointer.

### Audio

In [Audio](images/recording-audio.png), pick a playback device for **System audio**
and an input for **Microphone**. **Refresh sources** finds newly connected devices.
Test the mic for five seconds. Turn both sources off for silent video.

- **Specific applications** records chosen apps and their child processes.
  Add an executable or pick from **Apps playing sound**. **Include game audio**
  follows the recognized game. Adjust each level separately.
- **Audio mix** keeps the original level at 100%. **Mono microphone** averages
  both channels. **Push to talk** records the mic only while you hold its key.
- **Microphone noise suppression** reduces steady noise locally. It can soften
  speech, so try turning it off for music. Game audio stays unchanged.
- **Separate system and microphone tracks** adds isolated tracks alongside
  the full stereo mix. Choose this before recording if you want to remove
  your mic later. Each AAC track uses 48 kHz and 256 kbps by default, with
  160 and 320 kbps options.

## Recording settings

**Settings → Storage** shows your current library. Choose a folder or restore
the default, then restart the recorder. Existing files stay in the old folder.

> [!WARNING]
> [Auto-empty Trash](images/storage-settings.png) permanently deletes each item
> after **30 days** in Trash by default, including favorites and imported copies.
> Choose **Never**, **7 days**, **14 days** or **30 days** in **Settings ? Storage**.
> The recorder checks at startup and hourly. Restoring an item resets its timer.
> Items already in Trash when you upgrade get a fresh timer on first opening the library.
>
> The separate storage limit can remove items sooner. It defaults to **Unlimited**. With a limit, new saves can permanently
> delete the oldest recordings, starting in Trash. Favorites and imports are
> protected. If they and the new save exceed the limit, the recorder keeps
> the new save and shows a notice.

Under **Settings → General** you can change the [theme](images/clip-editor-oled.png),
[Discord activity](data-and-privacy.md#discord-rich-presence) or recording sounds.
Windows contrast themes take priority. System audio can pick up the sounds
that play at session start and after saves.

[Hardware acceleration](images/dashboard-acceleration.png) takes effect when
you reopen the dashboard. Software rendering is the default and fallback.
The choice affects only the dashboard.

## Library

- **Find a clip.** Search by title, filter by type or use the gamepad beside
  Sort to [select several games](images/library.png). Esc clears search.
  Remove game filters to include untagged clips.
- **Find large recordings.** Choose **Largest first**. The [storage meter](images/library-storage.png)
  counts clips and screenshots in Trash too. Free space refers to the library drive.
- **Keep a clip.** Click the star to add it to [Favorites](images/library-favorites.png).
  **Sessions → No bookmarks** finds unmarked sessions.
- **Preview.** Hover over a [video card](images/library-preview.png) for muted
  playback. Use the speaker for sound or continue in fullscreen from that point.
- **Remove clips.** Open a card's menu or check several thumbnails on the same
  page and choose **Move to trash**. Trash keeps bookmarks with the video.
  In [Trash](images/trash.png), hover over a thumbnail and check the box in its
  upper left corner. Click other cards on the same page to add them to the
  [selection](images/trash-selection.png), then choose **Restore** or **Delete permanently**.
  **Empty Trash** includes every page, even items hidden by filters. Both permanent
  deletion actions ask for confirmation and cannot be undone.

<details>
<summary>How games are identified</summary>

The recorder checks the selected window's executable. For a display, it uses
the focused window there or the top visible app if another display has focus.
It reads local Steam, GOG and Epic metadata and recognizes some standalone
Unity, Unreal and Godot games. Generic names like `Game.exe` are skipped.

Sessions keep the first recognized game. Replays use the game shown for the
most time in the clip. Time outside games also counts.
Adding a custom game again updates its name for future recordings.

</details>

## Screenshots

Select a display or window and press **F7** or choose **Library → Screenshots →
Take screenshot**. This works with recording and Replay off. The
[screenshot viewer](images/screenshots.png) can fit the image or show **Actual size**.
Export keeps the original PNG resolution.

## Playback

| Action | Control |
| --- | --- |
| Pause or resume | Click the video or play button |
| Seek | Drag the timeline or use Left/Right for five seconds. Focus it for Home/End. White marks show bookmarks. |
| Speed | Click **1×** to cycle between 0.25× and 2×. Opening another clip resets speed. |
| Volume | Hover over the speaker or Tab to the [volume slider](images/playback-volume.png). The level carries over to the next clip. |
| Fullscreen | Move the pointer or press Tab for [controls](images/fullscreen-playback.png). Esc returns to the previous size. |

[Start clips muted](images/start-clips-muted.png) under **Settings → General → Playback**
also applies to fullscreen. Restore missing files and choose **Retry playback**.

## Trim and share a clip

1. Open a [video](images/playback.png) and choose **Edit clip**.
2. Drag the [selection handles](images/clip-editor.png) or move the playhead
   and press **I** for start and **O** for end. The end frame is excluded.
3. Choose **Preview selection**. Space pauses or resumes. Select an audio track
   or **No audio**. Choose **System and applications** to omit a separately recorded mic.
4. Choose **High** for original resolution, **Balanced** for up to 1080p or
   **Compact** for up to 720p. **Custom** limits size to 1–4096 MB.
   If the clip won't fit, shorten it or raise the limit.

| Action | Result |
| --- | --- |
| Save as new clip | Adds a copy with your title, game and bookmarks inside the selection |
| Export MP4 | Saves a new file in the folder you choose |
| Copy file | Prepares an MP4 to paste with Ctrl+V. Keep the dashboard open until the checkmark appears. |

The original stays intact. Save and export can finish after the dashboard closes.
Choose **Cancel** during rendering to stop the job.

> [!IMPORTANT]
> Copying or exporting the whole video from the player includes every audio
> track, even when playback is muted. A mic already mixed into one track
> cannot be separated.

<details>
<summary>Frame adjustments and filenames</summary>

Use Left/Right or comma/period to step through frames. The buttons beside
Start and End adjust one frame at a time using average FPS for variable-rate
video. Zoom with **+** and move between sections with the adjacent arrows.
**Reset trim** restores the full range. Esc closes the editor and discards the selection.

A card's **Export** suggests a name from the local time and title. Imports
use the time added. If a name is taken, [choose a numbered copy](images/export-conflict.png),
pick another name or cancel. Existing files stay untouched.

</details>
