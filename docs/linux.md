# clipp-rs on Linux

The Linux preview runs on x86-64 desktops with Wayland or X11. The recorder
owns your shortcuts, replay buffer and library. You can close the dashboard
during a session and open it again from the same launcher.

## Install

Choose one package from a [release](https://github.com/ohne-b/clipp-rs/releases)
that includes Linux builds. While testing a development branch, follow the
[Linux build instructions](CONTRIBUTING.md#linux) instead.

- **Debian package** — On Ubuntu 24.04 or a compatible system, open the
  downloaded `.deb` with the software installer or run
  `sudo apt install ./clipp-rs-*-linux-x64.deb` in the download directory.
  Launch **clipp-rs** from the app menu.
- **AppImage** — Keep the file in a folder you own. Allow execution in the file
  properties or run `chmod +x clipp-rs-*-linux-x64.AppImage`. Open the file as
  your normal desktop user. If FUSE is unavailable, launch with
  `APPIMAGE_EXTRACT_AND_RUN=1 ./clipp-rs-*-linux-x64.AppImage`.

Both packages use your system's codecs and drivers. The Debian package installs
its runtime dependencies. For an AppImage on Ubuntu, install the following
packages if needed.

```sh
sudo apt install ffmpeg libpulse0 xdg-utils xdg-desktop-portal \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav \
  gstreamer1.0-pipewire gstreamer1.0-pulseaudio libxkbcommon-x11-0 \
  libnotify-bin wl-clipboard libcanberra-gtk3-bin
```

On Wayland, enable your desktop's portal backend and PipeWire. For example,
use the GNOME backend on GNOME and the KDE backend on Plasma. Audio needs a
PulseAudio server or PipeWire's PulseAudio service.

## Make your first clip

1. Open **Settings → Capture**. Choose **Desktop** or **Window**.
2. In **Audio**, select an output to record everything played on that device.
   Choose a microphone separately or set either source to **Off**.
3. Turn on **Replay**. On Wayland, approve the source in the desktop dialog.
   Wait for the buffer to start, then click **Clip** or press **F8**.
4. Open the new clip in the library. See [Recording and editing](usage.md)
   for longer sessions, bookmarks, trimming and export.

The recorder checks the default audio devices each time capture starts.
If the desktop uses a playback monitor as the default microphone, select a
specific input or set **Microphone** to **Off**. To record playback, use the
system audio selector. If a selected device disconnects, capture stops and
the recorder saves the completed part of the session. Reconnect the device
or choose another input before starting again.

| Feature | Wayland | X11 |
| --- | --- | --- |
| Display | Pick one display in the ScreenCast dialog. | Pick a monitor in Capture settings. |
| Window | Pick one window each time sharing starts. Recording stays off if the portal cannot confirm a single window. | Pick an open window. XComposite isolates its contents even if another window covers it. |
| Games | Select a game as a window if the portal supports it. | Automatic recognition, custom games and game presets are available. |
| Global shortcuts | Approve the requested shortcuts if your desktop offers the GlobalShortcuts portal. The desktop can assign different keys. | The recorder registers individual key combinations. Reassign conflicting keys in Settings. |

If switching a display, window or audio device fails, Replay stays off.
Check the selected sources and turn Replay back on to resume. Finish any
running session before changing sources.

To change a remembered Wayland display, select **Settings → Capture → Choose again next
time**, then stop and restart capture. To end sharing immediately, stop the
session and turn off Replay, or use your desktop's sharing controls.

In [Video & replay](images/linux-video.png), **Automatic** tries available
NVIDIA NVENC and VA-API encoders before software.
Start with H.264 and a lower resolution if recording falls behind. HEVC and
AV1 require corresponding FFmpeg encoders and GStreamer decoders. This preview
records SDR. Application-only audio, push to talk and HDR are unavailable.

On Wayland, **Record mouse cursor** includes the pointer when the desktop
can embed it in the video. A desktop that sends the pointer separately
produces a recording without it. If you turn the setting off and the desktop
can only share video with the pointer visible, capture stops with a message.

## Desktop controls

- If the desktop ends sharing or a selected source disappears, Replay turns
  off. Check the source and turn Replay on again to resume. Quitting normally
  keeps your Replay preference. Automatic game capture stays armed between games.
- **Settings → General → Start recorder at sign-in** starts only the recorder.
  This is off by default. If you move an AppImage, turn this setting off and on
  again from its new location.
- Use the tray menu on desktops with a StatusNotifierItem host. You can always
  reopen the dashboard and select **Settings → General → Quit clipp-rs** to
  finish recording and exit.
- To use desktop window decorations, launch with `CLIPP_SYSTEM_TITLEBAR=1`.
- On Wayland, **Copy file** uses `wl-copy`. For a trimmed copy, click to copy
  the finished export when prompted. On X11, keep the dashboard open until
  you paste.

## Updates and removal

Under **Settings → Updates**, download a signed package and choose when to
install it. Installation finishes an active recording. The updater replaces
an AppImage in place and relaunches it. For a Debian package, confirm the
update in the system installer. If the desktop has no installer, open the
verified `updates/clipp-rs-update.deb` in your data folder with your package
manager.

To uninstall, disable sign-in startup, quit the recorder, then delete the
AppImage or remove the `clipp-rs` package. Your [library and settings](data-and-privacy.md)
remain under `$XDG_DATA_HOME/clipp-rs` (usually `~/.local/share/clipp-rs`).
Include any custom library folder in your backup.
