# Fails if the Windows binary at the path given needs a DLL of the Visual C++
# runtime, which a clean Windows doesn't have: `.cargo/config.toml` links the
# runtime in instead. Needs Visual Studio's dumpbin, as on GitHub's runners.
param([Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$dumpbin = & $vswhere -latest -products * -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' |
    Select-Object -First 1
if (-not $dumpbin) {
    Write-Error "Visual Studio's dumpbin.exe wasn't found."
}
$dlls = & $dumpbin /nologo /dependents $Binary
if ($LASTEXITCODE -ne 0) {
    $dlls
    exit $LASTEXITCODE
}
$dlls = @($dlls -match '^\s+\S+\.dll$' | ForEach-Object { $_.Trim() })
# Every Windows binary needs kernel32.dll at least, so none means that
# dumpbin's output wasn't read right.
if ($dlls.Count -eq 0) {
    Write-Error "dumpbin listed no DLL for $Binary."
}
Write-Output "$Binary needs: $($dlls -join ', ')."
$runtime = @($dlls -match '^(vcruntime|msvcp|api-ms-win-crt-)')
if ($runtime.Count -gt 0) {
    Write-Error "$Binary needs the Visual C++ runtime: $($runtime -join ', ')."
}
Write-Output "$Binary needs no Visual C++ runtime DLL."
