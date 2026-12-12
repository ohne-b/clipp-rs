# Data and privacy

Recordings, screenshots, imported videos, thumbnails and settings stay on your PC.
The installer and portable ZIP both use `%LOCALAPPDATA%\clipp-rs`.

| Path | Contents |
| --- | --- |
| `media\` | Saved videos, screenshots and session bookmark files |
| `thumbnails\` | Library previews |
| `game-icons\` | Small icon images extracted from recognized executables |
| `custom-games.json` | Executable paths and names for games you added |
| `library.sqlite3` | Clip titles, dates, file references and Trash state |
| `settings.json` | Capture target, audio devices, encoding settings and shortcuts |
| `update-settings.json` | Launch checks and prerelease preference |
| `spool\` | Recent encoded footage and unfinished saves |

## Back up and restore

To keep a single video or screenshot, open it in the library and choose **Export**. For a full
backup, quit from the tray and copy the entire data folder. Include the SQLite
files, bookmarks and spool so an interrupted save can recover.

To restore a backup, quit the recorder, move the current data folder aside and
copy the backup to the same location. Open the dashboard and check your clips
before discarding the old folder. Replacing the portable executables leaves the
data folder in place.

## Discord Rich Presence

By default, the recorder tells the local Discord desktop app when you are
using clipp-rs and when capture is active (including the replay buffer).
Discord may show this activity with the clipp-rs logo and a **Free Download** button
that opens the [official website](https://ohne-b.github.io/clipp-rs/).
No game names, window titles, files or footage are sent.
Closing the dashboard leaves the recorder running. Turn off **Settings >
General > Discord Rich Presence** to clear the activity, or quit from the tray.

## Network and input

Recording, playback, import and export work offline. The installed dashboard
checks GitHub for new releases on launch unless you disable **Check for updates
on launch** under **Settings > Updates**. Only selecting
**Download** fetches an installer. Clips and library contents stay on your PC.
The GitHub button opens the project page in your default browser. The recorder registers the
shortcuts you configure with Windows. A window recording targets the selected
window. Display capture includes whatever appears on that display.
