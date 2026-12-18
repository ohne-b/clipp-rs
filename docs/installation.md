# Installation

Requires an x64 PC running Windows 11 or Windows 10 22H2 (build 19045) and a local drive with room for your recordings.

Windows 10 support is experimental and starts after Alpha 4. Run `winver` to check your build.
On Windows 10, select a display for borderless recording and screenshots. This captures everything visible on that display, including notifications. To record only a game or window, select it directly. Windows 10 may show a yellow border in these modes.

If **Specific applications** fails to start, choose **Windows default** to record all audio on the default playback device or **Off** to exclude system audio.

## Install

1. Run **clipp-rs-VERSION-windows-x64-setup.exe**. All recording and playback components are included.
2. Choose whether to create a desktop shortcut or start the recorder when you sign in. Both boxes start unchecked.
3. Keep **%LOCALAPPDATA%\Programs\clipp-rs**, or choose a parent folder with **Browse**. Setup adds **clipp-rs** to the path. You can also type the full path of a new or empty app folder.
4. Click **Install** and open **clipp-rs** from the finish page or Start.

Setup installs for your Windows account without requesting administrator rights. If you choose **Run as administrator** on a standard UAC setup, the wizard restarts with normal permissions for that account. The sign-in option starts the recorder in the notification area. The desktop and Start shortcuts open the dashboard.

If you pick **C:\Program Files**, Setup offers the per-user folder. You can accept it or go back and choose another private folder you own.

Windows shows an unknown publisher for this build. The in-app updater authenticates downloads with the project's Minisign key.

Source builds put the setup EXE in `dist`. Published versions use the same filename on [GitHub Releases](https://github.com/ohne-b/clipp-rs/releases).

## Clips and settings

The app stores its library in **%LOCALAPPDATA%\clipp-rs**. Saved videos are in the **media** folder. Moving the application leaves the library where it is. [Data and backups](data-and-privacy.md)

In **Settings**, choose a display or window. Turn on **Replay** in the title bar to start buffering. [Recording and shortcuts](usage.md)

## Updates

Open **Settings > Updates**. **Check for updates on launch** checks GitHub when the installed dashboard opens. Turn it off to check manually. Stable releases are the default. **Include prereleases** also offers newer alpha, beta and release candidates.

When an update is available, a [down arrow](images/update-shortcut.png) appears above the Settings gear. Hover over it to see the version or click it to open **Updates** without starting a download.

If you use Alpha 1 or Alpha 2, download and run the [latest setup EXE](https://github.com/ohne-b/clipp-rs/releases) once. Those versions require a separate signature file that newer releases no longer publish.

Choose **Download**, then **Install and restart** when you're ready. The recorder verifies the setup EXE using the signature in `latest.json`. An update finishes an active recording before installing into the current folder. The recorder and dashboard reopen afterward. If Setup requests a Windows restart, restart Windows before opening clipp-rs.

Run a newer setup to update offline. Choose **Quit** in the notification area first so the recorder can finish any active session. Setup remembers the install folder and shortcut choices. To move the app, run setup again and choose an empty folder.

## Uninstall

Open **Settings > Updates > Uninstall…** in clipp-rs or use Windows **Settings > Apps > Installed apps**. Leave **Delete my recordings and settings** unchecked to keep your videos, bookmarks and settings for a later install. [Back up the library](data-and-privacy.md#back-up-and-restore) before choosing to remove it.

If you chose to delete recordings and another program has a clip open, close it.
Run the same setup EXE with `/UNINSTALL` to reopen the uninstaller and finish cleanup.
The same command can finish removing a desktop shortcut after an interrupted uninstall.

## Portable ZIP

Extract **clipp-rs-windows-x64.zip** and open **clipp-dashboard.exe**. Keep the two executables and the **media** folder together. The portable and installed builds use the same library for your Windows account. Quit from the tray before switching between them.

**Settings > Updates** shows the portable version and release notes. To update,
quit from the tray and extract the next portable ZIP. **Settings > About**
contains the source link, credits and third-party notices for either build.
