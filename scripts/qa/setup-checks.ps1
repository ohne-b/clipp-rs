# Shared by the Windows package and deployment checks.
function Invoke-SetupCheck([string]$File, [string]$Arguments, [switch]$Reject, [int]$ExitCode = 0) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -WindowStyle Hidden -PassThru
    try {
        if (!$process.WaitForExit(120000)) { $process.Kill(); throw "Setup timed out: $Arguments" }
        $code = $process.ExitCode
        if (($Reject -and $code -eq 0) -or (!$Reject -and $code -ne $ExitCode)) {
            throw "Unexpected setup exit code $code for $Arguments"
        }
    } finally { $process.Dispose() }
}

function Get-PayloadHashes([string]$Folder) {
    $manifest = Join-Path $Folder 'SHA256SUMS'
    $hashes = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
    foreach ($line in [IO.File]::ReadAllLines($manifest)) {
        if ($line -notmatch '^([0-9a-f]{64})  ((?:media/)?[a-z0-9][a-z0-9._-]*)$') { throw "Invalid manifest entry: $line" }
        $hashes.Add($Matches[2], $Matches[1])
    }
    foreach ($name in 'clipp-engine.exe','clipp-dashboard.exe','media/clipp-media.dll') {
        if (!$hashes.ContainsKey($name)) { throw "Missing required payload file: $name" }
    }
    $hashes.Add('SHA256SUMS', (Get-FileHash -LiteralPath $manifest).Hash)
    return $hashes
}

function Assert-Payload([string]$Folder, $Hashes, [string[]]$ExtraFiles = @()) {
    $files = @(Get-ChildItem -LiteralPath $Folder -Force -File -Recurse)
    if ($files.Count -ne $Hashes.Count + $ExtraFiles.Count) { throw "Unexpected file count in $Folder" }
    foreach ($file in $files) {
        $name = $file.FullName.Substring($Folder.Length + 1).Replace('\', '/')
        if ($ExtraFiles -contains $name) { continue }
        if (!$Hashes.ContainsKey($name) -or (Get-FileHash -LiteralPath $file.FullName).Hash -ne $Hashes[$name]) {
            throw "Unexpected or modified payload file: $name"
        }
    }
    foreach ($name in $ExtraFiles) {
        if (!(Test-Path -LiteralPath (Join-Path $Folder $name) -PathType Leaf)) { throw "Missing $name" }
    }
}
