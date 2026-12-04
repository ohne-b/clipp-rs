# Medal reference notes

The supplied desktop client is build **2648.673.1**, with recorder **2648.3842.1**.
These notes trace what happens between pressing a shortcut and seeing the clip in
the library. They distinguish calls found in the binaries from behavior inferred
from names or settings. The original files were inspected in place, read-only.

| Part of the client | Notes |
| --- | --- |
| Package and launcher | [Installed files, versions and signatures](windows-build.md) |
| Electron dashboard | [Recorder messages, library database and playback](desktop.md) |
| Recorder process | [Rolling capture, session recording and media output](recorder.md) |
| Local workflows | [Settings, input, audio, import, export and deletion](workflows.md) |
| Settings inventory | [All 25 sidebar destinations, local equivalents and remaining gaps](settings-inventory.md) |
| Library and session details | [Renderer controls, recorder call edges and unresolved behavior](library-and-sessions.md) |

To repeat the static inspection, run `.\scripts\review-reference.ps1 -Sample <folder>`
from the repository root. The script checks the reference hashes first and
writes its output under `target`. [Build fingerprints](../../evidence/build.json) · [Workflow evidence](../../evidence/workflows.json)
