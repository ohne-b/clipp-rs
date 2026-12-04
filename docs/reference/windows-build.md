# Windows build

The distribution contains separate launcher, application, updater, and recorder binaries. Authenticode validation on this machine reported Medal B.V. for both `Medal.exe` files, `Update.exe`, and the recorder executable. Artifact sizes, hashes, publisher observations, and REA record IDs are in the [build evidence](../../evidence/build.json).

## Installed layout

| Relative path | Role and evidence |
| --- | --- |
| `Medal.exe` | Small root launcher. Its x64 PE and version resources identify Medal 2648.673.1. |
| `Update.exe` | x64 update helper. The version resource identifies a Medal build of Velopack. |
| `current/Medal.exe` | x64 application binary, next to Chromium resources and the Electron archive. |
| `current/resources/app.asar` | Electron package. The manifest declares `index.js` as its entry point. |
| `current/resources/app.asar.unpacked/` | Native companions unpacked alongside the JavaScript archive, including a SQLite binding and tool. |
| `packages/Medal-2648.673.1-production-full.nupkg` | Local release package. SHA-256 checks matched its `lib/app/Medal.exe` and `lib/app/resources/app.asar` entries to the two deployed files under `current/`. |
| `recorder-2648.3842.1/` | Managed recorder, native media engine, FFmpeg and ffprobe binaries, and bundled capture and game-integration components. |
| `HookDLL/` | Two supplied copies of a native capture component. Their identical SHA-256 hashes establish that the copies contain the same bytes. |

The Electron entry point conditionally relaunches the process and calls Velopack hooks. It selects `main.min.js` in the shipped build. The relevant locations are `app.asar/index.js:80`, `:99–109`, and `:139`. The PE resource pass identifies the root launcher and updater by their metadata. Their internal handoff logic remains outside that pass.

## Reproduce the static checks

Run these commands in PowerShell and set `$sample` to the distribution folder. The command uses pinned Node and REA versions without changing the system Node installation.

```powershell
$sample = Join-Path $env:USERPROFILE 'Downloads/OpenMedal'
$desktop = Join-Path $sample 'current/resources/app.asar'
$recorder = Join-Path $sample 'recorder-2648.3842.1/MedalEncoder.exe'

function Invoke-Rea {
  npm.cmd exec --yes --package=node@24.22.1 --package=rea-agents@7.0.0 -- rea @args
}

Get-FileHash -Algorithm SHA256 -LiteralPath $desktop, $recorder
Get-AuthenticodeSignature -LiteralPath $recorder
Invoke-Rea inspect-pe-resources (Join-Path $sample 'current/Medal.exe') --json
Invoke-Rea inspect-managed-artifact $recorder --json
Invoke-Rea inspect-managed-native-boundaries (Join-Path $sample 'recorder-2648.3842.1/ScopeSharp.dll') --json
Invoke-Rea analyze-javascript-application $desktop --integrity-policy record-and-continue --source-path package.json --source-path index.js --source-path preload.min.js --source-path main.min.js --semantic-analysis structure-only --detail summary --evidence_output desktop-evidence.json --json
```

REA's default integrity policy stopped at a companion whose hash differed from the ASAR header. With `record-and-continue`, REA recorded three such companions and reported that removing the Authenticode data from its comparison restored each declared hash. That supports signing after packing. REA kept the mismatched companions marked as untrusted. The commands read the distribution without editing or launching it. [REA artifact guide](https://github.com/morluto/rea/blob/main/docs/guides/javascript/javascript-artifact-reconstruction.md)

The main bundle reached REA's per-source alias-state limit. Claims about that bundle come from targeted reads of the packaged file. Managed member coverage applies to the selected types in each run, and PE resource inspection covers resources and headers. Runtime capture, application interactions, and service behavior were outside these checks.
