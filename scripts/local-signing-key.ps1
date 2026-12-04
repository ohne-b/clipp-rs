#requires -Version 5.1
<#
.SYNOPSIS
Provisions, verifies, or uses the current Windows user's clipp-rs signing key.
.EXAMPLE
$tool = & .\scripts\get-minisign.ps1 -Offline
.\scripts\local-signing-key.ps1 -Action Provision -Minisign $tool
.EXAMPLE
.\scripts\local-signing-key.ps1 -Action Verify -Minisign $tool
.EXAMPLE
.\scripts\local-signing-key.ps1 -Action Sign -Minisign $tool -Message latest.json -Signature latest.json.minisig -TrustedComment 'manifest:1.0.0'
.DESCRIPTION
Provision creates the encrypted key and its CurrentUser DPAPI-protected password
under %LOCALAPPDATA%\clipp-rs-signing. Run it again to verify an existing key or
restore its missing public file. Sign requires both the store and the matching
repository public key. It publishes a detached signature only after verification.
Provision resumes a complete .pending store after interruption. An incomplete
store is preserved for inspection.
#>
param(
    [Parameter(Mandatory)][ValidateSet('Provision', 'Verify', 'Sign')][string]$Action,
    [Parameter(Mandatory)][string]$Minisign,
    [string]$Message,
    [string]$Signature,
    [string]$TrustedComment
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security
$userSid = [Security.Principal.WindowsIdentity]::GetCurrent().User
$store = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'clipp-rs-signing'
$pending = "$store.pending"
$publicFile = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets/update-key.pub'
$Minisign = (Get-Item -LiteralPath $Minisign).FullName

function Assert-PrivatePath([string]$Path) {
    $item = Get-Item -Force -LiteralPath $Path
    $acl = Get-Acl -LiteralPath $Path
    $rules = @($acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
    if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        $acl.GetOwner([Security.Principal.SecurityIdentifier]) -ne $userSid -or
        $rules.Count -ne 1 -or $rules[0].IdentityReference -ne $userSid -or
        $rules[0].AccessControlType -ne 'Allow' -or $rules[0].FileSystemRights -ne 'FullControl' -or
        ($item.PSIsContainer -and (!$acl.AreAccessRulesProtected -or
            [int]$rules[0].InheritanceFlags -ne 3 -or [int]$rules[0].PropagationFlags -ne 0))) {
        throw "Expected a current-user-only signing path: $Path"
    }
}

function New-PrivateDirectory([string]$Path) {
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($userSid)
    $acl.SetAccessRuleProtection($true, $false)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $userSid, 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow'))
    $dir = [IO.DirectoryInfo]::new($Path)
    if ($PSVersionTable.PSEdition -eq 'Core') {
        [IO.FileSystemAclExtensions]::Create($dir, $acl)
    } else {
        $dir.Create($acl)
    }
    Assert-PrivatePath $Path
}

function Invoke-Minisign([string[]]$Arguments, [byte[]]$Password, [int]$Lines) {
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $Minisign
    # Windows PowerShell 5.1 uses the CRT command line quoting convention.
    $info.Arguments = ($Arguments | ForEach-Object {
        if ($_ -match '[\x00\r\n]') { throw 'Minisign arguments must fit on one line.' }
        '"' + (($_ -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"'
    }) -join ' '
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($info)
    try {
        $out = $process.StandardOutput.BaseStream.CopyToAsync([IO.Stream]::Null)
        $err = $process.StandardError.BaseStream.CopyToAsync([IO.Stream]::Null)
        $stdin = $process.StandardInput.BaseStream
        try {
            for ($i = 0; $i -lt $Lines; $i++) {
                $stdin.Write($Password, 0, $Password.Length)
                $stdin.WriteByte(10)
            }
        } finally { $stdin.Close() }
        $process.WaitForExit()
        [Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($out, $err))
        if ($process.ExitCode -ne 0) { throw "Minisign $($Arguments[0]) failed (exit $($process.ExitCode))." }
    } finally { $process.Dispose() }
}

function New-ProtectedKey([string]$Directory, [string]$GeneratedPublic) {
    New-PrivateDirectory $Directory
    $password = [byte[]]::new(48)
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    try {
        $rng.GetBytes($password)
        # Six random bits per printable byte, with no immutable password string.
        $alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
        for ($i = 0; $i -lt $password.Length; $i++) {
            $password[$i] = [byte]$alphabet[$password[$i] -band 63]
        }
        $blob = [Security.Cryptography.ProtectedData]::Protect($password, $null, 'CurrentUser')
        [IO.File]::WriteAllBytes((Join-Path $Directory 'password.dpapi'), $blob)
        Invoke-Minisign @('-G', '-p', $GeneratedPublic, '-s', (Join-Path $Directory 'release.key')) $password 2
    } catch {
        # A failed generator has never supplied a verified identity or published a public key.
        foreach ($name in @('release.key', 'password.dpapi')) { [IO.File]::Delete((Join-Path $Directory $name)) }
        [IO.Directory]::Delete($Directory)
        throw
    } finally {
        [Array]::Clear($password, 0, $password.Length)
        $rng.Dispose()
    }
}

function Assert-PublicKey([string]$Key) {
    if ($Key -cnotmatch '\A[A-Za-z0-9+/]{56}\z') { throw 'Invalid clipp-rs public key encoding.' }
    $raw = [Convert]::FromBase64String($Key)
    if ($raw.Length -ne 42 -or $raw[0] -ne 69 -or $raw[1] -ne 100) {
        throw 'Expected an Ed25519 Minisign public key.'
    }
}

if ($Action -eq 'Sign') {
    if (!$Message -or !$Signature -or !$TrustedComment) { throw 'Sign requires Message, Signature and TrustedComment.' }
    $Message = (Get-Item -LiteralPath $Message).FullName
    $Signature = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Signature)
    if (Test-Path -LiteralPath $Signature) { throw "Signature destination already exists: $Signature" }
} elseif ($Message -or $Signature -or $TrustedComment) {
    throw 'Only Sign accepts Message, Signature and TrustedComment.'
}

$toolLock = [IO.File]::OpenRead($Minisign)
$guard = $null
$locked = $false
$password = $null
$challenge = $null
$signatureTemp = $null
$publicTemp = $null
$generatedPublic = $null
try {
    # Hash of minisign-win64/x86_64/minisign.exe inside the pinned 0.12 archive.
    if ((Get-FileHash -InputStream $toolLock -Algorithm SHA256).Hash -ne
        '5535BE9E4E123831EBE6EF324AAFE9DDE507015C176191F9E20C3AD60567F9E1') {
        throw 'Minisign executable does not match the pinned Windows x64 release.'
    }
    $guard = [Threading.Mutex]::new($false, "Global\clipp-rs-signing-$($userSid.Value)")
    try { $locked = $guard.WaitOne(30000) }
    catch [Threading.AbandonedMutexException] { $locked = $true }
    if (!$locked) { throw 'Another clipp-rs signing operation is active.' }

    $directory = $store
    $generatedPublic = Join-Path ([IO.Path]::GetTempPath()) "clipp-$([guid]::NewGuid()).pub"
    if (Test-Path -LiteralPath $pending) {
        if ($Action -ne 'Provision' -or (Test-Path -LiteralPath $store)) {
            throw "An unfinished signing store requires inspection: $pending"
        }
        $directory = $pending
    } elseif (!(Test-Path -LiteralPath $store)) {
        if ($Action -ne 'Provision' -or (Test-Path -LiteralPath $publicFile)) {
            throw 'The local signing identity is missing. An existing public key requires its original signing store.'
        }
        $directory = $pending
        New-ProtectedKey $directory $generatedPublic
    }
    Assert-PrivatePath $directory
    $secretFile = Join-Path $directory 'release.key'
    $passwordFile = Join-Path $directory 'password.dpapi'
    if (![IO.File]::Exists($secretFile) -or ![IO.File]::Exists($passwordFile)) {
        throw "Incomplete signing store. Its files have been preserved for inspection: $directory"
    }
    Assert-PrivatePath $secretFile
    Assert-PrivatePath $passwordFile
    $encrypted = [IO.File]::ReadAllLines($secretFile)
    # The first six packet bytes are the Ed25519, scrypt and checksum tags.
    if ($encrypted.Count -ne 2 -or !$encrypted[1].StartsWith('RWRTY0Iy')) { throw 'Expected a password-encrypted Minisign secret key.' }
    $password = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($passwordFile), $null, 'CurrentUser')
    if ($password.Length -ne 48) { throw 'Invalid signing store password.' }

    $publicExists = Test-Path -LiteralPath $publicFile
    if ($publicExists) {
        # Match the updater's one-line ASCII format without BOM autodetection.
        $publicKey = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($publicFile)) -creplace '\r?\n\z', ''
    } else {
        if ($Action -ne 'Provision') { throw 'Run Provision to restore the missing repository public key.' }
        if (![IO.File]::Exists($generatedPublic)) {
            Invoke-Minisign @('-R', '-s', $secretFile, '-p', $generatedPublic) $password 1
        }
        $publicKey = [IO.File]::ReadAllLines($generatedPublic)[1]
    }
    Assert-PublicKey $publicKey

    if ($Action -ne 'Sign') {
        $challenge = [IO.Path]::GetTempFileName()
        [IO.File]::WriteAllText($challenge, "clipp-rs signing identity verification $([guid]::NewGuid())")
        $Message = $challenge
        $Signature = "$challenge.minisig"
        $TrustedComment = 'clipp-rs local identity verification'
    }
    $signatureTemp = Join-Path ([IO.Path]::GetDirectoryName($Signature)) "clipp-$([guid]::NewGuid()).minisig"
    $messageLock = [IO.File]::OpenRead($Message)
    try {
        Invoke-Minisign @('-S', '-s', $secretFile, '-P', $publicKey, '-m', $Message, '-x', $signatureTemp, '-t', $TrustedComment) $password 1
        Invoke-Minisign @('-V', '-H', '-q', '-P', $publicKey, '-m', $Message, '-x', $signatureTemp) $null 0
        if ($Action -eq 'Sign') { [IO.File]::Move($signatureTemp, $Signature) }
    } finally { $messageLock.Dispose() }

    # Commit the verified private store first. Provision can reconstruct the public file after interruption.
    if ($directory -eq $pending) { [IO.Directory]::Move($pending, $store) }
    if (!$publicExists) {
        $publicTemp = "$publicFile.$([guid]::NewGuid()).tmp"
        [IO.File]::WriteAllText($publicTemp, $publicKey + [Environment]::NewLine, [Text.Encoding]::ASCII)
        [IO.File]::Move($publicTemp, $publicFile)
    }
    if ($Action -ne 'Sign') { Write-Output "Verified clipp-rs signing identity in $store" }
} finally {
    if ($null -ne $password) { [Array]::Clear($password, 0, $password.Length) }
    try {
        foreach ($path in @($challenge, $signatureTemp, $generatedPublic, $publicTemp)) {
            if ($path -and [IO.File]::Exists($path)) { [IO.File]::Delete($path) }
        }
    } finally {
        if ($locked) { $guard.ReleaseMutex() }
        if ($guard) { $guard.Dispose() }
        $toolLock.Dispose()
    }
}
