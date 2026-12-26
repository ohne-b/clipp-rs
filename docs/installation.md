# Installation on Windows

For the AppImage and Debian package, see [Linux](linux.md).

Use Windows 11 x64 and a local drive with room for recordings.
Windows 10 22H2 x64 (build 19045) has experimental support after Alpha 4.
Run `winver` to check your build.

## Install

1. Download `clipp-rs-VERSION-windows-x64-setup.exe` from [GitHub Releases](https://github.com/ohne-b/clipp-rs/releases).
   Recording and playback tools are included.
2. Open setup normally. It installs for your account without administrator rights.
   The desktop shortcut and launch at sign-in are optional and off by default.
3. Keep `%LOCALAPPDATA%\Programs\clipp-rs` or choose a private location.
   **Browse** appends `clipp-rs` to the selected folder. You can also type the
   full path to a new or empty folder.
4. Choose **Install**, then open **clipp-rs** from Start or the finish page.
   Launch at sign-in starts only the recorder in the tray.

Windows may show **Unknown publisher**. The in-app updater verifies downloads
with the project's Minisign key.

## Clips and settings

In **Settings → Capture**, choose a display, window or game. Turn on **Replay**
to [save recent footage](usage.md#save-the-last-few-seconds).

> [!NOTE]
> Display capture includes notifications and everything else visible on that
> display. To limit recording to a window or game, select it directly.
> Windows 10 may show a yellow border around these targets.

The [library](data-and-privacy.md) defaults to `%LOCALAPPDATA%\clipp-rs`.
Moving the app leaves recordings in place.

## Updates

Open **Settings → Updates** or click the [arrow above Settings](images/update-shortcut.png).
Choose **Download**, then **Install and restart**. The recorder verifies the
installer, finishes any active recording and reopens the app after setup.
If setup requests a Windows restart, restart before opening Clipp-RS.

- **Check for updates on launch** checks GitHub when the installed dashboard
  opens. Turn it off for manual checks.
- **Include prereleases** adds alpha, beta and release candidates to stable updates.
- **Offline updates** use a newer setup EXE. Quit from the tray first. Setup
  remembers your folder and shortcuts. Choose an empty folder to move the app.
- **Alpha 1 and 2** need a manual upgrade once. Download the latest setup
  because those versions expect a separate signature file.

## Uninstall

Choose **Settings → Updates → Uninstall…** or use **Windows Settings → Apps → Installed apps**.

> [!WARNING]
> Leave **Delete my recordings and settings** unchecked to keep your videos,
> bookmarks and preferences. [Back up the library](data-and-privacy.md#back-up-and-restore)
> before removing it.

If cleanup stops, close any open clips and run the same setup EXE with
`/UNINSTALL` to finish deleting files or removing the shortcut.

## Portable ZIP

Extract `clipp-rs-windows-x64.zip` and open `clipp-dashboard.exe`. Keep both
executables and the `media` folder together. Portable and installed builds
share your Windows account's library.

Quit from the tray before switching builds or extracting a newer ZIP.
**Settings → Updates** shows the version and release notes.
**Settings → About** lists source, credits and third-party notices.
