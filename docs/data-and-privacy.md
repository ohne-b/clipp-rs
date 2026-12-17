# Data and privacy

Recordings, screenshots, imported videos, thumbnails and settings stay on your PC.
The installer and portable ZIP both use `%LOCALAPPDATA%\clipp-rs`.

| Path | Contents |
| --- | --- |
| `media\` | Saved videos, screenshots and bookmark files |
| `shares\` | Temporary MP4 files prepared by **Copy file** in the editor |
| `thumbnails\` | Library previews |
| `game-icons\` | Small icon images extracted from recognized executables |
| `discord-games-v1.json` | Public game names, IDs, executable names and artwork references from Discord |
| `custom-games.json` | Executable paths and names for games you added |
| `library.sqlite3` | Clip titles, dates, file references and Trash state |
| `settings.json` | Capture target, audio devices, encoding settings and shortcuts |
| `update-settings.json` | Launch checks and prerelease preference |
| `spool\` | Recent encoded footage and unfinished saves |

**Copy file** places a file reference on the Windows clipboard. Apps with
clipboard access can read the file. The editor removes temporary copies at
least 24 hours old the next time the library recovers or you prepare another
copy. Copying an original uses the library file directly. ClippRS does not
upload either file.

## Back up and restore

To keep a single video or screenshot, open it in the library and choose **Export**. For a full
backup, quit from the tray and copy the entire data folder. Include the SQLite
files, bookmarks and spool so an interrupted save can recover.

To restore a backup, quit the recorder, move the current data folder aside and
copy the backup to the same location. Open the dashboard and check your clips
before discarding the old folder. Replacing the portable executables leaves the
data folder in place.

## Discord Rich Presence

Both Discord switches in **Settings > General** default to on. The recorder can
show the name and icon of a recognized game on your Discord profile while
Replay is buffering or a session is recording. The **Free Download** button
opens the [official website](https://ohne-b.github.io/clipp-rs/).

During display capture, switching to another app or minimizing the game keeps
its name, icon and elapsed time on Discord while the game process is running.
Another recognized game on that display takes over when you switch to it.
Stopping capture or changing the capture target clears the previous game.

Turn off **Show game name and icon** to share only the clipp-rs logo and whether
you are using clipp-rs or recording. Turn off **Discord Rich Presence** to clear
the activity and stop sharing entirely. Closing the dashboard leaves the recorder
running. Quitting from the tray stops it.

When both switches are on, Discord is connected and a game is detected during
capture, the recorder can download Discord’s public game catalog. It caches the
catalog on this PC and checks for a new copy after seven days of cache age.
Matching happens locally. The recorder sends the Discord desktop app the
matched catalog name and, when available, the public icon URL. It never uploads
local artwork, executable paths, custom labels, window titles or footage.

## Network and input

Recording, playback, import and export work offline. The installed dashboard
checks GitHub for new releases on launch unless you disable **Check for updates
on launch** under **Settings > Updates**. Only selecting
**Download** fetches an installer. Clips and library contents stay on your PC.

[Join Discord](images/join-discord.png) opens the community invite in your default
browser. The GitHub button below it opens the project page.

The recorder registers the
shortcuts you configure with Windows. A window recording targets the selected
window. Display capture includes whatever appears on that display.
