# Troubleshooting

## Recording

| Problem | Try this |
| --- | --- |
| **Clip** is dimmed | Turn on **Replay**. Give the recorder a moment to start and check the message at the bottom of the dashboard. |
| A saved replay is short | The buffer only contains footage since recording started. Check the duration under **Settings → Video & replay**. |
| A window stopped recording | If the window closed or the recorder restarted, choose the window again in Settings and save. Windows can reuse its old handle. |
| Video fell behind | In **Settings → Video & replay**, try **Encoding priority → Performance**, then lower the frame rate to **30 FPS** if needed. **Automatic** already tries hardware encoders first. Check for heavy disk activity on the library drive. |
| Audio fell behind video | In **Settings → Audio**, try a short recording with **System audio** and **Microphone** both **Off**. If that works, turn them back on one at a time to isolate the source. |
| A device is missing or the MP4 is silent | Select **Refresh sources**. Check **System audio** and **Microphone**. For game sound, choose the device the game is playing through. |
| A shortcut does nothing | Check the binding under **Keyboard shortcuts**. Windows can reject a key combination already registered by another app. |
| **Specific applications** won't start | Choose **Windows default** for all audio on the default output or **Off** to exclude system audio. |

Older versions show “The encoder or storage fell more than two seconds behind”
for both video and audio delays. Try the video and audio checks above separately.

## Recorder and library

| Problem | Try this |
| --- | --- |
| The recorder is offline | Keep both executables and the complete `media` folder together. Click the recorder status in the title bar to reconnect. |
| An older video is missing | Search **All clips**, select **All types** and check **Trash**. |
| Saving failed or the disk filled up | Free space on the drive containing the data folder. Keep the spool in place and restart the recorder so it can recover completed segments. |

## Report a problem

For a recording problem, include the Windows build, GPU, encoder, capture mode
and steps to reproduce it. Remove private window titles, paths and footage from
anything you share.

## Optional diagnostics

Open **Settings > About > View diagnostic information** while the problem is
happening. The dashboard reads Windows, hardware, displays and recorder status
once. Close and reopen the report for a fresh snapshot.

Review the text before using **Copy to clipboard**. The app never saves or
uploads the report. Leaving About clears the preview. Anything you copied
stays on your clipboard until you replace it.

[Example diagnostic preview](images/diagnostics.png)
