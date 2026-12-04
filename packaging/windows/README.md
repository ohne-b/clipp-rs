# clipp-rs

For Windows 11 x64. Keep both executables and the `media` folder together.

1. Open **clipp-dashboard.exe**. The recorder appears in the notification area.
2. In **Settings**, choose a display or window. Select your system audio or microphone
   and click **Save settings**.
3. Click **Replay OFF** to start buffering. Press **Ctrl+Alt+F8** to save recent
   footage. **Ctrl+Alt+F9** starts or stops a full session and **Ctrl+Alt+F7**
   adds a session bookmark. You can change these under **Keyboard shortcuts**.
4. Open a thumbnail to play it. **Import** adds a local video. **Export** copies
   the selected MP4 to a new file.

Closing the dashboard leaves recording and shortcuts active. Reopen it from the
tray. Choose **Quit clipp-rs** to finish recording and exit.

Your library and settings are in `%LOCALAPPDATA%\clipp-rs`. Quit before backing
up that folder or replacing the executables. Keep the spool with your backup so
the recorder can recover interrupted saves.

Third-party credits are in `THIRD-PARTY-NOTICES.txt`. The bundled FFmpeg build
and its sources are listed in `media/media-tools.md`.
