###### README ######
# Installs the FICO CLI, `fico`, from a GitHub Release into
# $env:FICO_HOME\bin (default: $HOME\.fico\bin): it checks the archive
# against SHA256SUMS, removes the Mark of the Web, adds the directory to the
# user Path and writes install.json next to it. Run it with -Help for its
# options:
#
#     irm https://github.com/fico-dev/cli/releases/latest/download/install.ps1 | iex
#
# `iex` takes no arguments, so the options need the script as a script block:
#
#     & ([scriptblock]::Create((irm https://github.com/fico-dev/cli/releases/latest/download/install.ps1))) -Version 0.1.0
#
# It runs on Windows PowerShell 5.1 and PowerShell 7. The file is ASCII:
# Windows PowerShell 5.1 decodes a download without a charset as Latin-1, so
# the emojis are built from their code points.

# Everything runs in this script block, parameters included: `iex` runs a
# script in the caller's scope, and this keeps its variables and settings out
# of the caller's session. The script's arguments are forwarded with @args.
& {
    param(
        # Install this version, such as 0.1.0. Default: the latest release.
        [string]$Version,
        # Don't add the install directory to the user Path.
        [switch]$NoModifyPath,
        # Print the help.
        [switch]$Help
    )

    # Where the latest release's assets are: the one place to change once FICO
    # hosts the scripts. FICO_INSTALL_BASE_URL overrides it, for tests and
    # mirrors.
    $InstallBaseUrl = 'https://github.com/fico-dev/cli/releases/latest/download'
    # Where release v<version>'s assets are, for -Version. With
    # FICO_INSTALL_BASE_URL, they are in its v<version>/ instead.
    $ReleasesUrl = 'https://github.com/fico-dev/cli/releases/download'

    $ErrorActionPreference = 'Stop'
    # Windows PowerShell 5.1 downloads many times slower with a progress bar.
    $ProgressPreference = 'SilentlyContinue'

    $Info = [char]::ConvertFromUtf32(0x1F4A1)
    $InProgress = [char]::ConvertFromUtf32(0x23F3)
    $Success = [char]::ConvertFromUtf32(0x2705)
    $Tip = [char]::ConvertFromUtf32(0x2728)
    $Failure = [char]::ConvertFromUtf32(0x274C)

    $Usage = @'
Installs the FICO CLI, fico, into $env:FICO_HOME\bin (default: $HOME\.fico\bin).

Usage: & ([scriptblock]::Create((irm {0}/install.ps1))) [OPTIONS]

Options:
  -Version VERSION  Install VERSION, such as 0.1.0. Default: the latest release.
  -NoModifyPath     Don't add the install directory to the user Path.
  -Help             Print this help.

Environment variables:
  FICO_HOME              Install into $env:FICO_HOME\bin instead of $HOME\.fico\bin.
  FICO_INSTALL_BASE_URL  Download the latest release from this URL instead of
                         GitHub, and version V from its v<V>/.

To update, run: fico update
To uninstall, run: fico uninstall. It keeps your profiles, unless --all.
'@ -f $InstallBaseUrl

    function Install-Fico {
        if ($Help) {
            Write-Host $Usage
            return
        }
        if ($PSVersionTable.PSEdition -eq 'Core' -and -not $IsWindows) {
            throw ('This script installs fico on Windows. On Linux and macOS, run this instead: curl -fsSL {0}/install.sh | sh' -f $InstallBaseUrl)
        }
        $wanted = ''
        if ($Version) {
            $wanted = $Version -replace '^v', ''
            if ($wanted -cnotmatch '^[0-9A-Za-z.-]+$') {
                throw ('`{0}` is not a version, such as 0.1.0.' -f $Version)
            }
        }

        # Under x64 emulation on an ARM machine, PROCESSOR_ARCHITECTURE says
        # AMD64, and PROCESSOR_ARCHITEW6432 has the real one.
        $arch = $env:PROCESSOR_ARCHITEW6432
        if (-not $arch) {
            $arch = $env:PROCESSOR_ARCHITECTURE
        }
        switch ($arch) {
            'AMD64' { $platform = 'windows-amd64'; $target = 'x86_64-pc-windows-msvc' }
            'ARM64' { $platform = 'windows-arm64'; $target = 'aarch64-pc-windows-msvc' }
            default { throw ('The architecture `{0}` is not supported: fico ships for amd64 and arm64.' -f $arch) }
        }

        $ficoDir = $env:FICO_HOME
        if (-not $ficoDir) {
            $ficoDir = Join-Path $HOME '.fico'
        }
        $ficoDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ficoDir)
        $binDir = Join-Path $ficoDir 'bin'

        if (-not $wanted) {
            $url = $InstallBaseUrl
            if ($env:FICO_INSTALL_BASE_URL) {
                $url = $env:FICO_INSTALL_BASE_URL
            }
        } elseif ($env:FICO_INSTALL_BASE_URL) {
            $url = '{0}/v{1}' -f $env:FICO_INSTALL_BASE_URL.TrimEnd('/'), $wanted
        } else {
            $url = '{0}/v{1}' -f $ReleasesUrl, $wanted
        }
        $url = $url.TrimEnd('/')

        # Windows PowerShell 5.1 may not offer TLS 1.2, which GitHub needs.
        if ($PSVersionTable.PSVersion.Major -lt 6) {
            [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        }

        $tmp = Join-Path ([IO.Path]::GetTempPath()) ('fico-install-' + [Guid]::NewGuid().ToString())
        New-Item -ItemType Directory -Path $tmp | Out-Null
        try {
            # The archive's name has the version, and latest/download/ URLs
            # need the exact name, so read it from SHA256SUMS: its one archive
            # for the platform, or with -Version, fico-<version>-<platform>.zip.
            $sums = Join-Path $tmp 'SHA256SUMS'
            try {
                Invoke-WebRequest -UseBasicParsing -Uri "$url/SHA256SUMS" -OutFile $sums
            } catch {
                if ($wanted) {
                    throw ('Could not download `{0}/SHA256SUMS`. Check that fico {1} exists.' -f $url, $wanted)
                }
                throw ('Could not download `{0}/SHA256SUMS`: {1}' -f $url, $_.Exception.Message)
            }
            $archive = ''
            $expected = ''
            foreach ($line in Get-Content -LiteralPath $sums) {
                $fields = -split $line
                if ($fields.Count -ne 2 -or $fields[1] -cnotlike "fico-*-$platform.zip") {
                    continue
                }
                if ($wanted -and $fields[1] -cne "fico-$wanted-$platform.zip") {
                    continue
                }
                if ($archive) {
                    throw ('`{0}/SHA256SUMS` lists more than one archive for {1}.' -f $url, $platform)
                }
                $expected = $fields[0]
                $archive = $fields[1]
            }
            if (-not $archive) {
                if ($wanted) {
                    throw "fico $wanted has no build for $platform."
                }
                throw "The latest release of fico has no build for $platform."
            }
            $found = $archive.Substring(5, $archive.Length - 5 - "-$platform.zip".Length)
            if ($found -cnotmatch '^[0-9A-Za-z.-]+$') {
                throw ('`{0}` in `{1}/SHA256SUMS` has no version.' -f $archive, $url)
            }

            Write-Host "$InProgress Downloading fico $found for $platform..."
            $zip = Join-Path $tmp $archive
            try {
                Invoke-WebRequest -UseBasicParsing -Uri "$url/$archive" -OutFile $zip
            } catch {
                throw ('Could not download `{0}/{1}`: {2}' -f $url, $archive, $_.Exception.Message)
            }
            if ((Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash -ne $expected) {
                throw ('The checksum of `{0}` does not match `SHA256SUMS`.' -f $archive)
            }
            $extracted = Join-Path $tmp 'archive'
            try {
                Expand-Archive -LiteralPath $zip -DestinationPath $extracted
            } catch {
                throw ('Could not extract `{0}`: {1}' -f $archive, $_.Exception.Message)
            }
            $newExe = Join-Path $extracted 'fico.exe'
            if (-not (Test-Path -LiteralPath $newExe -PathType Leaf)) {
                throw ('`{0}` has no `fico.exe`.' -f $archive)
            }
            # Invoke-WebRequest adds no Mark of the Web, but Windows would
            # warn before running a file that another tool marked, so
            # remove it, best effort. Copy-Item would copy it.
            try {
                Unblock-File -LiteralPath $newExe
            } catch {
                Write-Host ('{0} Could not remove the Mark of the Web from `{1}`: {2}' -f $Info, $newExe, $_.Exception.Message)
            }

            # Run the new binary before it replaces the old one, so that a
            # build that can't run here never does. Its stderr must not stop
            # the script, as Windows PowerShell 5.1 would with 'Stop'.
            $ErrorActionPreference = 'Continue'
            try {
                $output = & $newExe version 2>&1 | Out-String
                $ran = $LASTEXITCODE -eq 0
            } catch {
                $output = $_.Exception.Message
                $ran = $false
            }
            $ErrorActionPreference = 'Stop'
            if (-not $ran) {
                throw ('fico {0} does not run on this system. `fico version` printed: {1}' -f $found, $output.Trim())
            }

            # Windows can't replace a running exe, but it can rename it, so
            # the old one moves aside first, and is deleted when it isn't
            # running.
            New-Item -ItemType Directory -Force -Path $binDir | Out-Null
            $exe = Join-Path $binDir 'fico.exe'
            $old = "$exe.old"
            $tmpExe = "$exe.tmp"
            try {
                Copy-Item -LiteralPath $newExe -Destination $tmpExe -Force
            } catch {
                throw ('Could not write `{0}`: {1}' -f $tmpExe, $_.Exception.Message)
            }
            if (Test-Path -LiteralPath $exe) {
                Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
                try {
                    Move-Item -LiteralPath $exe -Destination $old -Force
                } catch {
                    Remove-Item -LiteralPath $tmpExe -Force -ErrorAction SilentlyContinue
                    throw ('Could not move the old `{0}` aside. Close any running fico, then try again: {1}' -f $exe, $_.Exception.Message)
                }
            }
            Move-Item -LiteralPath $tmpExe -Destination $exe
            Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue

            # Keys sorted, with a 2-space indent, as the CLI writes JSON, in
            # UTF-8 without a BOM.
            $date = [DateTime]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", [Globalization.CultureInfo]::InvariantCulture)
            $json = "{`n  `"channel`": `"install-script`",`n  `"date`": `"$date`",`n  `"target`": `"$target`",`n  `"version`": `"$found`"`n}`n"
            $installJson = Join-Path $ficoDir 'install.json'
            $tmpJson = "$installJson.tmp"
            try {
                [IO.File]::WriteAllText($tmpJson, $json, (New-Object Text.UTF8Encoding $false))
                if (Test-Path -LiteralPath $installJson) {
                    [IO.File]::Replace($tmpJson, $installJson, [NullString]::Value)
                } else {
                    [IO.File]::Move($tmpJson, $installJson)
                }
            } catch {
                throw ('Could not write `{0}`: {1}' -f $installJson, $_.Exception.Message)
            }
            Write-Host ('{0} Installed fico {1} to `{2}`.' -f $Success, $found, $exe)
        } finally {
            Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
        }

        if ($NoModifyPath) {
            Write-Host ('{0} Add `{1}` to your PATH to run fico.' -f $Info, $binDir)
        } else {
            # The registry's value, not [Environment]'s, which would expand
            # entries such as %USERPROFILE%\bin and write them back expanded.
            $key = 'registry::HKEY_CURRENT_USER\Environment'
            $current = (Get-Item -LiteralPath $key).GetValue('Path', '', 'DoNotExpandEnvironmentNames')
            $entries = @($current -split ';' | Where-Object { $_ })
            $present = $entries | Where-Object {
                $_.TrimEnd('\') -eq $binDir.TrimEnd('\') -or
                [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') -eq $binDir.TrimEnd('\')
            }
            if ($present) {
                Write-Host ('{0} `{1}` is already in your user Path.' -f $Info, $binDir)
            } else {
                Set-ItemProperty -LiteralPath $key -Name Path -Value ((@($binDir) + $entries) -join ';') -Type ExpandString
                # Setting a variable through [Environment] tells running
                # programs, such as Explorer, that the environment changed.
                $dummy = 'fico-install-' + [Guid]::NewGuid().ToString()
                [Environment]::SetEnvironmentVariable($dummy, 'x', 'User')
                [Environment]::SetEnvironmentVariable($dummy, [NullString]::Value, 'User')
                Write-Host ('{0} Added `{1}` to your user Path.' -f $Success, $binDir)
            }
            if (-not (@($env:Path -split ';') | Where-Object { $_.TrimEnd('\') -eq $binDir.TrimEnd('\') })) {
                $env:Path = "$binDir;$env:Path"
            }
        }
        Write-Host "$Tip Next, open a new terminal, then run: fico configuration create"
        Write-Host "$Tip To turn on tab completion for fico, run: fico completion install"
    }

    try {
        Install-Fico
    } catch {
        Write-Host "$Failure Error: $($_.Exception.Message)"
        # `exit` would close the window of `irm ... | iex`, so it only ends a
        # script that runs as a file.
        if ($PSCommandPath) {
            exit 1
        }
        $global:LASTEXITCODE = 1
    }
} @args
