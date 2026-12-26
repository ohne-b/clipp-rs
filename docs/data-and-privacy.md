# Data and privacy

Recordings, screenshots, imported videos, thumbnails and settings stay on your PC.
On Windows, the installer and portable ZIP default to `%LOCALAPPDATA%\clipp-rs`.
On [Linux](linux.md), the default is `$XDG_DATA_HOME/clipp-rs` or
`~/.local/share/clipp-rs`. Linux uses forward slashes in the paths below.

| Path | Contents |
| --- | --- |
| `media\` | Saved videos, screenshots and bookmark files |
| `shares\` | Temporary MP4 files prepared by **Copy file** in the editor |
| `thumbnails\` | Library previews |
| `game-icons\` | Small icon images extracted from recognized executables |
| `discord-games-v1.json` | Public game names, IDs, executable names and artwork references from Discord |
| `custom-games.json` | Executable paths and names for games you added |
| `library.sqlite3` | Clip titles, dates, file references and when each item entered Trash |
| `settings.json` | Capture target, audio devices, encoding settings and shortcuts |
| `update-settings.json` | Launch checks and prerelease preference |
| `spool\` | Recent encoded footage and unfinished saves |

[Auto-empty Trash](usage.md#recording-settings) permanently deletes items after
30 days in Trash by default. Choose **Never** in **Settings ? Storage** to turn
off timed deletion. A storage limit can still remove items to free space.

On Wayland the desktop may issue a restore token for the selected display.
The recorder saves it in `display-token` and never requests persistence for
windows. **Choose again next time** deletes this local token. A screenshot
already waiting for approval can still finish, but it cannot restore the
forgotten display. Your desktop manages permissions. Linux sign-in startup uses
`$XDG_CONFIG_HOME/autostart/clipp-rs.desktop` (usually under `~/.config`).

## Back up and restore

For one video or screenshot, choose **Export** in the library.

1. **Back up** — Quit from the tray and copy the whole data folder. Include
   SQLite files, bookmarks and the spool so unfinished saves can recover.
   If you changed the storage location, check **Settings → Storage** and
   include that folder too.
2. **Restore** — Quit the recorder, move the current folder aside and copy
   your backup into its original location.
3. **Verify** — Open the dashboard and check your clips before removing the old copy.

## Clipboard

**Copy file** puts a file reference on the desktop clipboard. Other apps with
clipboard access can read it. Originals point directly to the library file.
The editor creates temporary MP4s for trimmed copies. Library recovery or a
new copy removes temporary files at least 24 hours old. Neither action uploads footage.

## Discord Rich Presence

Both switches in [Settings → General](images/discord-presence.png) start on.

| To share… | Choose |
| --- | --- |
| Status, game name and icon | Leave both on. Game details appear during replay buffering or session recording. |
| Only the Clipp-RS logo and status | Turn off **Show game name and icon**. |
| Nothing | Turn off **Discord Rich Presence** or quit from the tray. Closing the dashboard keeps the recorder running. |

During display capture, minimizing a game or switching apps keeps its name,
icon and timer visible while the game runs. Another recognized game on that
display takes over. Stopping capture or changing targets clears the game.

With both options enabled, a connected Discord client and a detected game,
the recorder can fetch Discord's public game catalog. It checks for a refresh
after seven days. Matching happens locally. Discord receives the matched name
and public icon URL when available. Local artwork, paths, custom labels,
window titles and footage stay private.

## Network and input

- Recording, playback, import and export work offline. The installed dashboard
  checks GitHub on launch unless disabled under [Updates](installation.md#updates).
  Only **Download** fetches an installer.
- **Free Download** in Discord opens the [project site](https://ohne-b.github.io/clipp-rs/).
  [Join Discord](images/join-discord.png) and the GitHub button open your browser.
- Windows and X11 register your configured shortcuts. Wayland asks the
  desktop to grant global shortcuts. Linux capture needs no access to raw
  input devices.
- Window capture targets the chosen window. Display capture includes everything
  visible on that screen.
