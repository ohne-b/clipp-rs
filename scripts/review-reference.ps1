param([string]$Sample = (Join-Path $env:USERPROFILE 'Downloads/OpenMedal'))
$ErrorActionPreference = 'Stop'
$root = (Get-Item (Join-Path $PSScriptRoot '..')).FullName
$destination = Join-Path $root ('target/reference-review-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $destination | Out-Null
$build = Get-Content -Raw (Join-Path $root 'evidence/build.json') | ConvertFrom-Json
foreach ($entry in $build.artifacts) {
    $observed = (Get-FileHash -LiteralPath (Join-Path $Sample $entry.path) -Algorithm SHA256).Hash
    if ($observed -ne $entry.sha256) { throw "Fingerprint mismatch in $($entry.path)" }
}
function Invoke-Review([string]$Name,[string[]]$Arguments) {
    # Windows PowerShell can promote native stderr progress messages to terminating errors.
    $ErrorActionPreference = "Continue"
    & npm.cmd exec --yes --package=node@24.22.1 --package=rea-agents@7.0.0 -- rea @Arguments --json |
        Out-File -Encoding utf8 -LiteralPath (Join-Path $destination "$Name.json")
    if ($LASTEXITCODE -ne 0) { throw "REA failed during $Name" }
}
$desktop = Join-Path $Sample 'current/resources/app.asar'
$recorder = Join-Path $Sample 'recorder-2648.3842.1'
$opts = @('analyze-javascript-application',$desktop,'--integrity-policy','record-and-continue','--semantic-analysis','complete','--detail','summary','--evidence_output',(Join-Path $destination 'layout.bundle.json'))
foreach ($view in 'LibraryLayout','LibraryBar','LibraryClips','LibrarySessions','LibraryDateScrollbar') { $opts += @('--source-path',"chunks/renderer-$view.js") }
Invoke-Review 'layout' $opts
Invoke-Review 'outputs' @('inspect-managed-members',(Join-Path $recorder 'Recorder.Shared.dll'),'--type','MedalEncoder.Recording.OutputModes.ClipOutput','--type','MedalEncoder.Recording.OutputModes.FullSessionOutput','--type','MedalEncoder.RecordingSessionManager','--evidence_output',(Join-Path $destination 'outputs.bundle.json'),'--detail','summary')
Invoke-Review 'boundary' @('inspect-managed-native-boundaries',(Join-Path $recorder 'ScopeSharp.dll'))
Write-Output "Reference hashes verified. Fresh REA results in $destination"
