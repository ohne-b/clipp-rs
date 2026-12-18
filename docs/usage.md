# Recording, clips and shortcuts

## Save the last few seconds

Open **Settings → Capture** and choose a mode and target. In **Game** mode,
**Automatically detect a game** can be saved before launch. With replay on,
the recorder waits for a recognized game window and follows it through Alt+Tab.
You can also select a specific running game. In **Video & replay**,
set the replay duration, then turn on the **Replay** switch in the title bar
or the capture source menu. Both switches turn green when replay is enabled.
In automatic game mode, [replay can be on while the recorder waits for a game](images/replay-enabled.png).
Buffering begins once the recorder recognizes a game.
Press **F8** or click **Clip 30s** to save. The button shows your chosen
duration. If the buffer is still filling, you get the footage recorded so far.

You can start ClippRS before the game. Both versions of the Epic Games
Launcher are supported. If **Waiting for a game** stays visible, go to
**Settings → Capture → Add custom game**, choose the executable that owns
the game window (for example, `RocketLeague.exe`), and select **Save game**.
The recorder checks open windows again. Look for **Replay buffer active**
before saving a clip.

Click the game or capture source in the title bar to open the recorder menu.
It shows the current source, recording quality and audio devices. Use the
microphone selector there to switch inputs, or open **Recorder settings** for
the full capture controls. [Recorder menu](images/quick-recorder.png)

## Game presets

Open **Settings → Game presets** and select the detected game or choose its executable.
Pick **Clips** to buffer recent footage, **Full session** to start a recording as soon as the game is captured, or **Off** to disable video recording for that game. Turn on Replay to arm automatic recording. With Replay off, **Alt+F7** can still start a session in Clips or Full session mode.

Choose a clip length, video quality, cursor or audio override. The preset updates with each choice. Press Enter or leave the name field to finish a rename. Fields set to **Use default** follow your current global settings. Game and Window capture use the preset for the selected executable through Alt+Tab. Desktop capture always uses your global settings. Finish an active session before changing its recording settings. You can edit other games during a session.

![Game preset editor with Full session, 60-second clips and inherited video settings](images/game-presets.png)

## Record a session

Click **Long recording** or press **Alt+F7** to start. Press the shortcut again
to finish. While recording, **F8** adds a bookmark and saves recent footage,
even with the replay buffer switched off. To play from a bookmark, open the
video under **Sessions**, open **Bookmarks** and select a timestamp. The list
opens beside the video so you can keep watching while choosing a bookmark.
[Session with the bookmark list open](images/playback-bookmarks.png)

You can close the dashboard while recording. Click the tray icon to reopen it.
Right-click the icon and choose **Record session** to start or stop recording.
A checkmark means a session is running. **Capture** contains **Save replay**,
**Bookmark session**, and **Take screenshot**. **Quit** finishes the session
and stops the recorder.

![Recorder tray menu with Record session and the Capture submenu](images/tray-menu.png)

## Sound and video

In **Video & replay**, start with **Automatic**, **H.264**, **Quality** and
**20 Mbps** for 1080p at 60 FPS. This is the new installation default.
Upgrades keep your saved bitrate. At 20 Mbps, an hour of video takes about
9 GB before audio. Choose **Performance** if the game or recording stutters.
You can select up to **100 Mbps** for higher resolutions or fast motion.
[Video settings](images/recording-video.png)

| Video format | When to use it |
| --- | --- |
| H.264 | Sharing, editing and playback across a wide range of devices. |
| HEVC or AV1 | More detail at a given file size when hardware supports it. Check that the player and editor can decode the format. |
| HEVC or AV1 with 10-bit HDR | An HDR game on a display with Windows HDR enabled. Check a short recording on an HDR display before a long session. |

**Automatic** tries hardware encoders first, then software for the same
format. Software AV1 can use a lot of CPU. For example, an RTX 3070 can
record HEVC in hardware but uses software for AV1 without another supported GPU.
Windows playback may need the HEVC or AV1 video extension. HDR conversion
requires a CPU with AVX and F16C and uses additional CPU time.

Choose **System audio** for a playback device and **Microphone** for an input.
With both enabled, the default MP4 audio track contains their stereo mix. Set both to **Off** for a
silent recording. Use **Refresh sources** after plugging in a device.

**AAC bitrate per track** defaults to **256 kbps** at 48 kHz. Choose **160 kbps**
for smaller files or **320 kbps** for more audio detail. Each separate track
uses the chosen rate. **Microphone noise suppression** runs locally and can
reduce steady fan noise. It may leave some hiss or soften speech. Leave it
off for music or an already processed microphone. It never filters game audio.

Under **Audio mix**, adjust the system and microphone levels independently.
Drag a slider to preview its percentage and release to apply it. Use the
arrow keys for one percentage point at a time, **Home** for 0% or **End**
for 100%. At 100% a source keeps its original level.

**Mono microphone** centers a stereo input by averaging its two channels.
**Record mouse cursor** controls whether the pointer appears over the selected
display or window.

Enable **Sound on session start and recording save** to hear the Windows
information sound when a session begins or a replay or session finishes saving.
It works with the dashboard closed. Windows controls the sound and its volume.
System audio recordings can include sounds played on the recorded output.

Resolution, frame rate and bitrate apply to saved replays and sessions.
For a small recording, select **640 × 360**, **24 FPS** and **3 Mbps**.
Finish an active session before changing capture settings.

## Shortcuts

Open **Keyboard shortcuts** in the left rail. Select an action’s keyboard
button and press the combination you want. Use a letter, digit or F1–F24
(except F12), optionally with Ctrl, Alt, Shift or Win. Esc cancels recording.
Use the trash button to clear an assignment, or open **Shortcut help** and
choose **Restore defaults**. Release the recorded key to apply a shortcut. It works while the dashboard is closed and
stays assigned across updates.
Saving a replay and adding a bookmark can share a shortcut. Starting and
stopping a session and taking a screenshot each need their own shortcut.

| Action | Default shortcut |
| --- | --- |
| Save recent footage | F8 |
| Start or stop a session | Alt+F7 |
| Bookmark a session | F8 |
| Take a screenshot | F7 |

![Keybinds showing F8 for replay and bookmarks, Alt+F7 for sessions and F7 for screenshots](images/shortcuts.png)

## Recording settings

| Page | Controls |
| --- | --- |
| Capture | Choose a desktop, recognized game, or window. Game capture follows the selected window across Alt+Tab. For an unlisted game, choose **Add custom game** and select its executable. |
| Video & replay | Choose resolution, frame rate, bitrate, encoder, format, encoding priority and replay length. Choose a second duration and assign its key in **Shortcuts** to save either length from the same buffer. |
| Audio | Choose an output and microphone, adjust levels or test the selected mic for five seconds. Choose **Specific applications** to include named executables and their child processes. Add an app from **Apps playing sound** or choose its executable. Each entry has its own gain. **Include game audio** follows the recognized game at its own level. |
| Storage | **Current library** shows where clips are saved now. Use **Choose folder** or **Use default** to change the selected folder. The change takes effect when the recorder restarts. Existing clips stay where they are. |
| General | Choose a theme, start clips muted, play recording sounds or change Discord Rich Presence. |

In **Settings > General > Theme**, select **Default** for charcoal, **OhneB**
for warm brown and copper, or **OLED** for a black background with green controls.
In the [OLED editor](images/clip-editor-oled.png), the space around the video,
playback controls and timeline share a pure black background.
The dashboard changes immediately and remembers your choice. A Windows contrast
theme takes priority while it is active. Recordings and exports keep their original colors.

Under [Settings > General > Dashboard](images/dashboard-acceleration.png), turn on
**Hardware acceleration** to draw the dashboard with the GPU. Close and reopen
the dashboard to apply changes. Software rendering is the default and is used
if acceleration cannot start. Recording and video encoding are unaffected.

In [Settings > General](images/discord-presence.png), both Discord switches start on.
**Show game name and icon** displays the game you’re clipping or recording.
Turn it off to keep just the clipp-rs status and logo. Turn off **Discord Rich Presence**
to hide the entire activity. [What Discord receives](data-and-privacy.md#discord-rich-presence)

**Push to talk** gates the recorded microphone while you hold the selected key.
Turn on **Separate system and microphone tracks** to save system or application
audio and microphone audio on individual MP4 tracks. The first track always
plays the full mix. [Audio settings](images/recording-audio.png)

The storage limit defaults to **Unlimited**. With a limit set, new saves trigger
permanent cleanup of the oldest recordings, starting in Trash. Favorites and
imports are protected. If protected items and the new save exceed the limit, the recorder keeps the new save and shows a notice.

## Library

At the bottom of the expanded sidebar, **used** counts saved clips and
screenshots, including items in Trash. **Free** is the space available on the
drive that holds the library. [Library storage meter](images/library-storage.png)

The recorder looks for game information on this PC. When recording a window,
it checks that window's executable. For a display, it checks the foreground
window there, or the top visible application if another display has focus.
It reads supported Steam, GOG and Epic installation
metadata and recognizes some standalone Unity, Unreal and Godot builds.
When a store starts a separate launcher, the recorder can identify the game by
matching its window executable to the title in that installation. Automatic
recognition skips generic executable names such as `Game.exe`.

For a game it misses, choose **Settings → Capture → Add custom game**, select
the executable that displays the game, and confirm its name. You can also use
**Add a game** in the recorder menu. Registering the same executable again
updates its name for future recordings.

Click the game icon beside a clip’s title to see that game’s clips. **Library → Games** groups clips by game with a cover and clip count. Hover over a recording or tab to its star to add it to [**Favorites**](images/library-favorites.png). A filled star marks a favorite. Select **Largest first** to find large files, or **Sessions → No bookmarks** to find unmarked recordings. **Filter by game** works across
the media views and combines with search and clip type. Sessions keep the first
recognized game. A replay uses the game shown for the longest time in the
saved interval, including time spent outside games. Clear the game filter to
include clips without a game tag.

Use the gamepad beside Sort to select one or more games. The Library shows clips
from any selected game. The chips stay in the top row. Use **+N** to reopen the
picker when more games are selected than fit. Click a chip to remove that game.
The filmstrip filters by clip type, and the search field finds clips by title.
Press **Esc** in the search field to clear the text and keep your other filters.
[Library with eight games selected](images/library.png)

Hover over a video card to play a muted preview. Clips with an audio track show
a speaker in the lower left to toggle sound. The fullscreen button in the lower
right continues the clip from the preview position. Move off the card to stop
the preview, or click the picture to open the regular player. [Preview of a clip without audio](images/library-preview.png)

Open the three-dot menu on a card to export it or move it to Trash.
**Export** copies the selected video as an MP4 or screenshot as a PNG.
The suggested name uses the local date and time shown in the Library
and the title in lowercase with hyphens, for example
`clipp-rs-2026-12-12-09-10-48-replay-clip.mp4` or
`clipp-rs-2026-12-12-09-11-02-screenshot.png`. For imported videos,
the date and time reflect when the video was added to the Library.

You can edit the name before saving. If it's taken,
[the export dialog](images/export-conflict.png) offers the first available
numbered copy (`-1`, `-2`, and so on before the extension). Choose **Yes**
to save it, **No** to pick another name in the same folder, or **Cancel**
to stop. Existing files stay untouched.

Videos imported with previous versions remain available under **All clips**.

To select several items on the current page, hover over a thumbnail and click
the square in its top-left corner. Click other cards to add or remove them,
then choose **Move to trash** or **Cancel**.

**Move to trash** keeps the video and its bookmarks. Open **Trash** to restore
it or choose **Delete permanently** to remove the library copy.

## Screenshots

Select a display or window in **Settings** to use it for screenshots. Press **F7**
or choose **Take screenshot** in **Library → Screenshots**. The engine saves a
local PNG at the capture target's resolution. This works with replay and session
recording off. The notification-area menu also has a **Take screenshot** action.

Open a screenshot to fit the image to the viewer or switch to **Actual size**
and scroll. **Export** copies the original PNG. Screenshots moved to **Trash**
can be restored to the Screenshots tab. [Screenshot library](images/screenshots.png)

## Playback

The player shows the clip title, recording time and file size above the video.
Select the star to add or remove a favorite.
Use the Back arrow at the top left to return to the Library.
Hover over the game icon beside the title to see the game's name.

Click the picture or the play button to pause and resume.
Use the five-second buttons or the left and right arrow keys to skip.

Turn on **Start clips muted** in **Settings → General → Playback** to open videos muted,
including when you open them directly in fullscreen. Use the player's audio button
to unmute the current video. [Playback setting](images/start-clips-muted.png)

Hover over the audio button to show the volume slider. With the button focused,
press Tab to reach the slider, then use the arrow keys to change the volume.
The player remembers the level for the next clip. [Playback volume](images/playback-volume.png)

Hover over the seek bar to preview a timestamp. White marks show bookmarks.
Click the bar to jump, or drag and release it to go to a particular time.
With the seek bar focused, Left and Right move five seconds, Home returns to
the start and End jumps to the end. Use the speaker button to mute the clip.
Click **1×** to cycle through 0.75×, 0.5×, 0.25×, 2× and 1.5×, then back to 1×.
Playback speed resets when you open another clip and does not change the saved file.

The fullscreen button is at the right of the player. Video fills the monitor
while keeping its aspect ratio. Move the pointer or press Tab to reveal the
floating controls. They hide while you watch and stay visible while paused.
Esc returns to the previous window size. [Fullscreen playback](images/fullscreen-playback.png)

If a video is missing or unreadable, restore the file and select **Retry playback**
to reopen it in place.

![Video player with Edit clip, Copy file, Export and playback controls](images/playback.png)

## Trim and share a clip

Open a video and choose **Edit clip**. The sidebar shows the selection duration
beside **Selection**. Drag the handles at either end of the filmstrip to keep the part between them.
Click or drag anywhere on the filmstrip to move the playhead. Release to
land on the nearest frame. Use **Set start**
(**I**) and **Set end** (**O**) to trim at that position. The end marks the
first frame to leave out.

![Clip editor with a selected range and export settings](images/clip-editor.png)

- **Preview selection** plays from the start of the selection. Space pauses or resumes.
- Use the left and right arrows or the comma and period keys to step through the video.
  The plus and minus buttons beside **Start** and **End** adjust that boundary
  by one frame. For variable frame rate videos, steps use the average frame rate.
- Zoom in at the playhead with **+** below the video. The arrows beside the zoom
  controls move to adjacent parts of a long recording. The **Reset trim** arrow
  beside **Selection** restores the full range and zoom. Click **×** in the top
  right or press **Esc** to close the editor and discard the selection.
- Choose one audio track or **No audio**. Use **System and applications** to
  leave out the microphone if you recorded separate tracks. Voices already
  mixed into a single track cannot be separated. The playback volume and mute
  button only affect what you hear.

**High** keeps the original resolution. **Balanced** and **Compact** limit the
height to 1080p and 720p respectively. Set a file size limit or choose **Custom**
for 1–4096 MB. If the selection cannot fit, shorten it or raise the limit.

| Action in the editor | Result |
| --- | --- |
| **Save as new clip** | Adds a separate video to the Library with the chosen title, game and bookmarks inside the selection. |
| **Export MP4** | Saves the selection to a new file in the folder you choose. |
| **Copy file** | Prepares an MP4 you can paste with Ctrl+V into apps that accept file attachments. Keep the dashboard open until the copy finishes. |

The editor leaves the original intact. The recorder can finish saving or exporting
after you close the dashboard. Use **Cancel** while rendering to stop the job.

For the whole file, use the two icons to the right of **Edit clip** in the
player. The overlapping squares copy the file and the page with an arrow
opens the export dialog. Both include every audio track in the original,
even when playback is muted.

After a successful copy, the squares briefly turn into a checkmark. The
same confirmation appears on **Copy file** in the editor.
