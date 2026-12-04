# SHA-256 of the sorted file hashes and relative names from include/ and lib/
# in the pinned FFmpeg 9.1 Windows SDK archive.
$mediaSdkHash = '8ec1f8c30ac01ed1ebd4ea8ecc5a48aaa4e4da9d5391374e941099ffadcf5a5f'

function Test-MediaSdk([string]$Sdk) {
    $names = [Collections.Generic.List[string]]::new()
    foreach ($subdir in 'include','lib') {
        $dir = Join-Path $Sdk $subdir
        if (!(Test-Path -LiteralPath $dir -PathType Container)) { return $false }
        foreach ($file in Get-ChildItem -LiteralPath $dir -Recurse -File -Force) {
            $names.Add($file.FullName.Substring($Sdk.Length + 1).Replace('\','/'))
        }
    }
    $names.Sort([StringComparer]::Ordinal)
    $list = [Text.StringBuilder]::new()
    foreach ($name in $names) {
        $hash = (Get-FileHash -LiteralPath (Join-Path $Sdk $name)).Hash.ToLowerInvariant()
        [void]$list.Append($hash).Append('  ').Append($name).Append([char]10)
    }
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $hash = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($list.ToString()))
        return [BitConverter]::ToString($hash).Replace('-','') -eq $mediaSdkHash
    } finally { $sha.Dispose() }
}
