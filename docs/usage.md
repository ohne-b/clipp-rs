# Recording, clips and shortcuts

[Replay](#save-the-last-few-seconds) · [Sessions](#record-a-session) · [Shortcuts](#shortcuts) · [Library](#library) · [Edit a clip](#trim-and-share-a-clip)

See [Linux recording options](linux.md#make-your-first-clip) for desktop permissions,
shortcuts and differences between Wayland and X11.
See the [Mac guide](macos.md) for screen and audio access, Option+F7,
the menu bar and supported encoders.

## Save the last few seconds

1. Open [Settings → Capture](images/capture-shared.png). Choose a display, window or game. If the game
   isn't running yet, choose **Game → Automatically detect a game**.
2. Choose the first replay length in **Keyboard shortcuts** and turn on **Replay** in the title bar.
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
| Unassigned | Open [Quick Clip Preview](#quick-clip-preview) |

In [Keyboard shortcuts](images/shortcuts.png), select an action and press the
new combination. Release the key to apply it or press Esc to cancel. Use a
letter, digit or F1–F24 except F12, with optional Ctrl, Alt, Shift or Win.
On Mac use F1–F20 except F12, with Option and Command in place of Alt and Win.
The trash button clears a binding without changing its duration.

The first replay sets the **Clip** button length even if you clear its key.
A game preset can override this length. Only the first replay can share a key
with bookmarks. All shortcuts work with the dashboard closed.

**Clip and copy** uses the first replay length, including game overrides.
Assign a spare shortcut such as Ctrl+F8. Wait for **Saved and copied**, then
paste into an app that accepts files. This shares the original MP4 with all
its audio tracks. The replay stays in your library even if copying fails.
Only the latest **Clip and copy** request can copy, and it expires after
10 seconds. On Windows and macOS, copying something else while the clip saves also
cancels the copy.

| Replay | Default key | Suggested length |
| --- | --- | --- |
| First (Clip button) | F8 | 30 seconds |
| Second | Unassigned | 2 minutes |
| Third | Unassigned | 5 minutes |
| Fourth | Unassigned | 10 minutes |

Choose a preset or **Custom…** and enter 1–600 whole seconds. To edit a
custom value, choose it again. You can assign Shift+F8, Ctrl+F8 and Alt+F8
if your desktop allows them. **Shortcut help → Restore defaults** resets
the keys and clip lengths. Existing settings keep your keys and durations.

In [Video & replay](images/recording-video.png), **Replay buffer → Automatic**
keeps enough footage for the Clip button and the longest assigned shortcut.
Unassigned extra shortcuts use no space. Choose a preset or **Custom…** to
set a minimum for the same buffer. For example, with a 90-second minimum
and a 5-minute shortcut, the recorder keeps up to 5 minutes. You can change
lengths during a recording. A larger buffer fills as you record.

## Quick Clip Preview

Open **Keyboard shortcuts**, select **Quick Clip Preview** and press an unused
combination. With the recorder running, press it to play the latest saved replay
or edited clip in a [resizable preview window](images/quick-clip-preview.png).
The dashboard can stay closed.
Press the shortcut again to restart playback with the newest saved clip.
Sessions, imports, screenshots, unfinished saves and items in Trash are skipped.

Press **Space** to pause or resume, **←** or **→** to jump five seconds, and
**Esc** to close. Move the pointer to bring back the playback controls.
The preview uses your theme, volume and **Start clips muted** preference.
Changing volume in this window only affects the preview.

Recording continues while you watch. If you're recording a whole display,
the preview can appear in the recording like any other window on that display.

The preview screenshot shows a frame from *Riviera drive*, a demo edited from
footage by [Klen](https://www.youtube.com/watch?v=hNTi9YfHhn0) and
[Mateus PC](https://www.youtube.com/watch?v=NfYc92hasLY)
([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).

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
| HDR | Use 10-bit HEVC or AV1 on Windows with HDR enabled or on [Apple silicon](macos.md#video-and-playback). Check a short recording on an HDR display. |

**Automatic** tries hardware first, then software for the same codec.
Software AV1 can use a lot of CPU. Windows may need the HEVC or AV1 extension.
On Windows, HDR conversion requires AVX and F16C. **Record mouse cursor** includes the pointer.

### Audio

In [Audio](images/audio-shared.png), choose what to include in **System audio**
and an input for **Microphone**. **Refresh sources** finds newly connected devices.
Test the mic for five seconds. Turn both sources off for silent video.

- On [Windows](images/recording-audio.png) and [Linux](linux.md), **Specific applications**
  records chosen apps and their child processes.
  Add an executable or pick from **Apps playing sound**. **Include game audio**
  follows the recognized game. Adjust each level separately. On Mac use
  [Selected applications](macos.md#audio) to pick from running apps.
- **Audio mix** keeps the original level at 100%. **Mono microphone** averages
  both channels. **Push to talk** records the mic only while you hold its key.
- **Microphone noise suppression** reduces steady noise locally. It can soften
  speech, so try turning it off for music. Game audio stays unchanged.
- **Audio tracks** defaults to **Mixed**. **Separate** adds system and microphone
  tracks alongside the mix. With **Specific applications** on supported Windows
  and [Linux](linux.md) systems or **Selected applications** on macOS,
  **Per application** adds the game and microphone when enabled, then
  up to eight apps in selection order. The game takes priority if you also
  selected its executable. Each process tree is recorded once. Windows captures
  child processes together, so muting a selected child also silences its
  selected parent while they overlap. A child that starts and exits between
  process scans can still be heard through a running parent. If you need to
  exclude a child reliably, leave its parent out of the recording.
- Choose the layout before recording. Missing apps stay silent and return to
  the same track when they restart. The recording mix plays by default. Each
  additional stereo AAC track uses more CPU and storage. The default is
  48 kHz at 256 kbps per track, with 160 and 320 kbps options.
- On Windows and Linux, **Separate** and **Per application** keep enabled
  sources at their original level for [later adjustments](#adjust-audio).
  On macOS, these tracks use the recording levels you choose. Set a source to
  zero or turn it off to leave its sound out of every
  track. Push to talk still discards audio while the key is up.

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
- **Share the original.** [Drag a video card](images/library-drag.png) into
  a chat, folder or editor. The original stays in your library. Press Esc to cancel.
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
3. To change the framing, open [**Crop**](#crop-a-clip) and choose **Free**, **9:16** or **1:1**.
4. Choose **Preview selection**. Space pauses or resumes. Select one audio track,
   **No audio** or **Keep all tracks**. Choose **Mixer** to [adjust audio](#adjust-audio).
   Switch back to **Clip** to edit the title, quality and file size limit.
5. Choose **High** for native resolution, **Balanced** for up to 1080p or
   **Compact** for up to 720p. **Custom** limits size to 1–4096 MB.
   If the clip won't fit, shorten it or raise the limit.

| Action | Result |
| --- | --- |
| Save as new clip | Adds a copy with your title, game and bookmarks inside the selection |
| Export MP4 | Saves a new file in the folder you choose |
| Copy file | Prepares an MP4 to paste with Ctrl+V. Keep the dashboard open until the checkmark appears. |
| Export audio | Saves the selected range as WAV, FLAC or M4A (AAC) without video |

For **Export audio**, select **Recording mix** or one track such as **Microphone**
under **Audio**, then choose the format beside the button. Mixer levels and
mutes apply. Video quality and the file size limit only affect MP4s.

The original stays intact. Save and export can finish after the dashboard closes.
Choose **Cancel** during rendering to stop the job.

### Crop a clip

Open [**Crop**](images/clip-crop.png) and drag the frame on the main video.
The shaded area falls outside the saved clip.

- **Free** starts with the whole picture or your current preset. Drag any
  edge or corner to resize it.
- **9:16** and **1:1** lock the shape. Use **Zoom** to adjust the size.
- **Original** removes the crop and keeps your trim and audio edits.

Click inside the frame to move it with the arrow keys. In **Free** mode,
**Shift + arrow keys** resizes it by two pixels.

Choose **Preview selection** to play the result and **Adjust crop** to return
to the frame. Saving, exporting an MP4 and copying a file use the same crop
throughout the selection. Audio exports ignore it.

### Adjust audio

Choose [**Mixer**](images/clip-mixer-after.png) below **Preview selection**.
Play the selection and drag a slider from 0% to 200%. The speaker beside it
mutes that row without losing its value. Use the reset arrow beside **Audio**
to restore the recording levels.

A dot beside **Mixer** shows that you've changed the audio. Switching back to
[**Clip**](images/clip-mixer-edited.png) keeps your changes. Closing the editor
discards unsaved changes.

- **Master** changes the whole selection. A mixed recording has only this slider.
  The player's volume and mute controls affect listening only.
- **System audio** controls the game and individual apps together. The microphone
  is independent. A source recorded at 70% opens at 70%. Older tracks without
  level information open at 100% of the sound already in the file.
- Choose **Recording mix** for one combined track or choose a source to hear and
  export it alone. **Keep all tracks** previews the first track and retains each
  source. With mixer changes, the new file includes the adjusted mix and adjusted
  sources. Muted tracks in that file contain silence. Without changes, isolated
  tracks can still play at full level in other players.
- Boosted peaks are softened to reduce clipping. Audio that clipped before
  capture cannot be repaired. Adjusted preview uses the default audio output.
  At speeds other than 1× the pitch of the preview changes.

> [!IMPORTANT]
> Sharing the original by drag and drop, copy or export includes every audio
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
