# Fetch the same native Windows executable as @opencode/cli's postinstall.
# No Node prerequisite or machine-wide package manager. Only extract the CLI.
$cpu = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
$arch = switch ($cpu) {
    'ARM64' { 'arm64' }
    'AMD64' { 'x64-baseline' }
    default { throw 'OpenCode requires 64-bit Windows.' }
}
$name = "cli-windows-$arch"
$registry = 'https://registry.npmjs.org'
$package = Invoke-RestMethod "$registry/@opencode%2f$name/latest" -TimeoutSec 30
if ($package.name -ne "@opencode/$name" -or $package.version -notmatch '^2\.\d+\.\d+$') {
    throw 'Unexpected OpenCode package. Check the OpenCode install page.'
}
$dir = Join-Path $env:USERPROFILE '.opencode\bin'
$null = New-Item -Type Directory -Force -Path $dir
$tmp = New-Item -Type Directory -Path (Join-Path $dir ([guid]::NewGuid().ToString()))
try {
    $archive = Join-Path $tmp.FullName 'cli.tgz'
    $url = "$registry/@opencode/$name/-/$name-$($package.version).tgz"
    $client = New-Object Net.WebClient
    try { $client.DownloadFile($url, $archive) } finally { $client.Dispose() }
    $stream = [IO.File]::OpenRead($archive)
    $sha = [Security.Cryptography.SHA512]::Create()
    try { $hash = [Convert]::ToBase64String($sha.ComputeHash($stream)) } finally { $stream.Dispose(); $sha.Dispose() }
    if ("sha512-$hash" -cne $package.dist.integrity) { throw 'OpenCode download failed its integrity check.' }
    & "$env:SystemRoot\System32\tar.exe" -xzf $archive -C $tmp.FullName package/bin/opencode.exe
    if ($LASTEXITCODE -ne 0) { throw 'Could not unpack the OpenCode CLI.' }
    # -Force: replace a copy left from an earlier install (File.Move refuses an existing file on PowerShell 5.1)
    Move-Item -LiteralPath (Join-Path $tmp.FullName 'package\bin\opencode.exe') -Destination (Join-Path $dir 'opencode.exe') -Force
} finally {
    Remove-Item -LiteralPath $tmp.FullName -Recurse -Force -ErrorAction SilentlyContinue
}
