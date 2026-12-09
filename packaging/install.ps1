# Installs or upgrades Porter on Windows from GitHub Releases.
#
#   irm https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.ps1 | iex
#   & ([scriptblock]::Create((irm …/install.ps1))) -Version 2.0.0
#
# Downloads porter-<version>-x86_64-pc-windows-msvc.zip and SHA256SUMS from
# the release, checks the archive's SHA-256, and puts porter.exe into
# %LOCALAPPDATA%\Programs\porter (no administrator rights). If the Porter
# logon task (`porter daemon install`) runs the binary being replaced, the
# task is ended first and installed again afterwards, so it runs the new one.
#
# If that folder is not on the user's PATH, it asks (Read-Host) whether to
# add it, and with a yes adds it to the user PATH (once, no administrator
# rights) and to this session's, so `porter` works in this window at once.
# A non-interactive session or no yes: nothing is changed. The last lines it
# prints are the numbered next steps.
#
# The work runs in a script block (`& { … }`): under `iex` nothing it sets,
# $ErrorActionPreference included, stays in the user's session, and a
# failure is a throw the session survives, never `exit`.
#
# Parameters (they win over the environment):
#   -Version X     PORTER_VERSION       a release (2.0.0 or v2.0.0); default: the latest
#   -InstallDir D  PORTER_INSTALL_DIR   where porter.exe goes
#   -Yes           PORTER_INSTALL_MODIFY_PATH=yes   add the folder to PATH without asking
#   -NoModifyPath  PORTER_INSTALL_MODIFY_PATH=no    never change PATH; print the line instead
#                  PORTER_DOWNLOAD_URL  the releases base URL, for mirrors and tests;
#                                       default: https://github.com/MANikishin/porter/releases
#
# "Latest" is the release GitHub's /releases/latest redirects to
# (.../releases/tag/v<version>): no API call, so no API rate limit.

param(
    [string]$Version = $(if ($env:PORTER_VERSION) { $env:PORTER_VERSION } else { 'latest' }),
    [string]$InstallDir = $(if ($env:PORTER_INSTALL_DIR) { $env:PORTER_INSTALL_DIR } else { '' }),
    [switch]$Yes,
    [switch]$NoModifyPath
)

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    $Marker = 'written by `porter daemon install`'

    function Say([string]$Text) { Write-Host "porter-install: $Text" }
    # A throw, not `exit`: run through `iex`, exit would close the user's shell.
    # Run as a file (`pwsh -File`), the uncaught throw exits 1.
    function Fail([string]$Text) { throw "porter-install: error: $Text" }

    # Windows PowerShell 5.1 may not offer TLS 1.2, which GitHub requires.
    if ($PSVersionTable.PSVersion.Major -lt 6) {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    }

    function Test-Listening([int]$Port) {
        $client = New-Object Net.Sockets.TcpClient
        try { return ($client.ConnectAsync('127.0.0.1', $Port).Wait(300) -and $client.Connected) } catch { return $false } finally { $client.Dispose() }
    }

    # After the task is ended: waits until no `porter.exe daemon run` from $Exe
    # is left and the daemon's port is free, or fails. A new daemon started
    # while the old one holds the port exits 4, and Task Scheduler does not
    # restart it.
    function Wait-DaemonGone([string]$Exe) {
        $port = if ($env:PORTER_PORT) { [int]$env:PORTER_PORT } else { 7720 }
        $deadline = (Get-Date).AddSeconds(10)
        while ($true) {
            $running = @(Get-CimInstance Win32_Process -Filter "Name='porter.exe'" -ErrorAction SilentlyContinue |
                    Where-Object { $_.ExecutablePath -eq $Exe -and $_.CommandLine -match '\bdaemon\s+run\b' })
            $held = Test-Listening $port
            if ($running.Count -eq 0 -and -not $held) { return }
            if ((Get-Date) -ge $deadline) {
                if ($running.Count -gt 0) { Fail "the old daemon ($Exe, process $($running[0].ProcessId)) still runs 10 s after its task was ended; end it in Task Manager and run this again" }
                Fail "port $port is still held 10 s after the Porter task was ended; a daemon started now would exit at once. Free the port and run this again"
            }
            Start-Sleep -Milliseconds 200
        }
    }

    # The user's PATH as stored (REG_EXPAND_SZ: %USERPROFILE%\… entries stay
    # unexpanded, which [Environment]::SetEnvironmentVariable would lose).
    # The tests define both functions before running the script, so they
    # never touch a real user PATH.
    if (-not (Get-Command Get-PorterInstallUserPath -ErrorAction SilentlyContinue)) {
        function Get-PorterInstallUserPath {
            if ($IsWindows -eq $false) { return $null }
            $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
            if (-not $key) { return $null }
            try { return $key.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } finally { $key.Dispose() }
        }
    }
    if (-not (Get-Command Set-PorterInstallUserPath -ErrorAction SilentlyContinue)) {
        function Set-PorterInstallUserPath([string]$Value) {
            if ($IsWindows -eq $false) { Fail 'the user PATH can be changed on Windows only' }
            $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
            try { $key.SetValue('Path', $Value, [Microsoft.Win32.RegistryValueKind]::ExpandString) } finally { $key.Dispose() }
            # Setting a user variable through .NET broadcasts WM_SETTINGCHANGE,
            # so windows opened from now on see the new PATH.
            [Environment]::SetEnvironmentVariable('PORTER_INSTALL_REFRESH', '1', 'User')
            [Environment]::SetEnvironmentVariable('PORTER_INSTALL_REFRESH', $null, 'User')
        }
    }

    # Whether the folder is one of the entries of a PATH value.
    function Test-InPath([string]$PathValue, [string]$Dir) {
        if (-not $PathValue) { return $false }
        $want = $Dir.TrimEnd('\')
        foreach ($entry in $PathValue -split ';') {
            if ($entry -and ([Environment]::ExpandEnvironmentVariables($entry).TrimEnd('\') -eq $want)) { return $true }
        }
        return $false
    }

    $Modify = switch ($env:PORTER_INSTALL_MODIFY_PATH) {
        { -not $_ } { 'ask' }
        'yes' { 'yes' }
        'no' { 'no' }
        default { Fail "PORTER_INSTALL_MODIFY_PATH must be yes or no, not '$($env:PORTER_INSTALL_MODIFY_PATH)'" }
    }
    if ($Yes) { $Modify = 'yes' }
    if ($NoModifyPath) { $Modify = 'no' }

    $Base = if ($env:PORTER_DOWNLOAD_URL) { $env:PORTER_DOWNLOAD_URL } else { 'https://github.com/MANikishin/porter/releases' }
    $Base = $Base.TrimEnd('/')
    if (-not $InstallDir) {
        if (-not $env:LOCALAPPDATA) { Fail 'LOCALAPPDATA is not set; pass -InstallDir' }
        $InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\porter'
    }

    # Target. Windows on Arm runs the x64 build under emulation.
    $arch = $env:PROCESSOR_ARCHITECTURE
    switch ($arch) {
        'AMD64' { }
        'ARM64' { Say 'Windows on Arm: installing the x64 build, which runs under emulation' }
        default { Fail "unsupported processor: $arch (x64 only)" }
    }
    $Target = 'x86_64-pc-windows-msvc'

    # Version.
    if ($Version -eq 'latest') {
        try {
            $r = Invoke-WebRequest -Uri "$Base/latest" -Method Head -UseBasicParsing
        } catch {
            Fail "cannot reach $Base/latest to find the latest release: $($_.Exception.Message)"
        }
        # Windows PowerShell 5.1 and PowerShell 7 keep the final URL in different places.
        $landed = if ($r.BaseResponse.ResponseUri) { $r.BaseResponse.ResponseUri.AbsoluteUri } else { $r.BaseResponse.RequestMessage.RequestUri.AbsoluteUri }
        if ($landed -notmatch '/tag/v([^/]+)$') { Fail "$Base/latest led to $landed, not to a release tag" }
        $Version = $Matches[1]
    }
    $Version = $Version -replace '^v', ''
    if ($Version -notmatch '^[A-Za-z0-9.+-]+$') { Fail "not a version: '$Version'" }

    $Archive = "porter-$Version-$Target.zip"
    $Url = "$Base/download/v$Version"
    $Tmp = Join-Path ([IO.Path]::GetTempPath()) ("porter-install-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Path $Tmp | Out-Null

    try {
        Say "downloading Porter $Version for $Target"
        try {
            Invoke-WebRequest -Uri "$Url/$Archive" -OutFile (Join-Path $Tmp $Archive) -UseBasicParsing
            Invoke-WebRequest -Uri "$Url/SHA256SUMS" -OutFile (Join-Path $Tmp 'SHA256SUMS') -UseBasicParsing
        } catch {
            Fail "cannot download from ${Url}: $($_.Exception.Message)"
        }

        $expected = $null
        foreach ($line in Get-Content (Join-Path $Tmp 'SHA256SUMS')) {
            $parts = $line -split '\s+', 2
            if ($parts.Count -eq 2 -and ($parts[1] -eq $Archive -or $parts[1] -eq "*$Archive")) {
                $expected = $parts[0].ToLowerInvariant()
                break
            }
        }
        if (-not $expected) { Fail "SHA256SUMS has no line for $Archive" }
        $actual = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $Tmp $Archive)).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            Fail "checksum mismatch for ${Archive}: expected $expected, got $actual; nothing was installed"
        }

        $x = Join-Path $Tmp 'x'
        Expand-Archive -Path (Join-Path $Tmp $Archive) -DestinationPath $x
        $new = Join-Path $x 'porter.exe'
        if (-not (Test-Path -LiteralPath $new -PathType Leaf)) { Fail "$Archive holds no porter.exe" }

        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
        $InstallDir = (Resolve-Path -LiteralPath $InstallDir).ProviderPath
        $Dest = Join-Path $InstallDir 'porter.exe'
        $upgrade = Test-Path -LiteralPath $Dest

        # The Porter logon task, if one runs this binary or another one.
        $ours = $null
        $other = $null
        if (Get-Command Get-ScheduledTask -ErrorAction SilentlyContinue) {
            foreach ($t in Get-ScheduledTask -ErrorAction SilentlyContinue) {
                if (-not $t.Description -or -not $t.Description.Contains($Marker)) { continue }
                $exec = @($t.Actions | ForEach-Object { $_.Execute })
                if ($exec -contains $Dest) { $ours = $t } else { $other = $t }
            }
        }
        # From ending the task to the new binary in place: on any failure the old
        # binary goes back and the task is started again, then the error is
        # rethrown.
        $old = "$Dest.old"
        $stopped = $false
        $movedAside = $false
        try {
            if ($ours) {
                # A running porter.exe cannot be replaced, and the new task would
                # not start while the old daemon holds the port. Services keep
                # running: ending the task does not end them (spec, log row
                # "Windows graceful stop", Checks #116), and the new daemon
                # adopts them.
                Say "ending the Porter task $($ours.TaskPath)$($ours.TaskName) to replace its binary"
                Stop-ScheduledTask -InputObject $ours
                $stopped = $true
                Wait-DaemonGone $Dest
            }
            # A running porter.exe (a `porter logs -f`, say) can be renamed but
            # not overwritten.
            if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue }
            if ($upgrade) {
                Move-Item -LiteralPath $Dest -Destination $old -Force
                $movedAside = $true
            }
            Move-Item -LiteralPath $new -Destination $Dest -Force
        } catch {
            if ($movedAside -and -not (Test-Path -LiteralPath $Dest)) {
                Move-Item -LiteralPath $old -Destination $Dest -Force -ErrorAction SilentlyContinue
            }
            if ($stopped) { Start-ScheduledTask -InputObject $ours -ErrorAction SilentlyContinue }
            throw
        }
        if ($upgrade) {
            Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
            Say "upgraded $Dest to $Version"
        } else {
            Say "installed $Dest ($Version)"
        }

        # The step about the daemon, kept for the end.
        if ($ours) {
            Say 'the Porter task ran this binary: running `porter daemon install --keep-env` again'
            & $Dest daemon install --keep-env
            if ($LASTEXITCODE -ne 0) { Fail "the binary is installed, but ``$Dest daemon install --keep-env`` failed; run it again" }
            $daemonStep = "Porter already runs in the background and was restarted on $Version"
        } elseif ($other) {
            Say "the Porter task $($other.TaskPath)$($other.TaskName) runs another binary; left as it is"
            $daemonStep = "A Porter task runs another copy of porter ($($other.TaskPath)$($other.TaskName)); to switch it to this one, run: porter daemon install"
        } else {
            $daemonStep = 'Run: porter daemon install   (starts Porter now and at every logon)'
        }

        # PATH: the user's, stored, and this session's.
        $pathStep = $null
        $userPath = Get-PorterInstallUserPath
        if (Test-InPath $userPath $InstallDir) {
            if (-not (Test-InPath $env:Path $InstallDir)) { $env:Path = "$InstallDir;$env:Path" }
        } elseif (-not (Test-InPath $env:Path $InstallDir)) {
            if ($Modify -eq 'ask') {
                Say "$InstallDir is not on your PATH yet, so typing ``porter`` would not work"
                # Read-Host throws in a non-interactive session and returns
                # $null at the end of input: both are no answer, so no change.
                $answer = $null
                try { $answer = Read-Host 'Add Porter to your PATH so you can type `porter`? [Y/n]' } catch { $answer = $null }
                $Modify = if ($null -ne $answer -and $answer.Trim() -match '^(|y|yes)$') { 'yes' } else { 'no' }
            }
            if ($Modify -eq 'yes') {
                $new = if ($userPath) { "$InstallDir;$userPath" } else { $InstallDir }
                Set-PorterInstallUserPath $new
                $env:Path = "$InstallDir;$env:Path"
                Say "added $InstallDir to your user PATH"
            } else {
                $quoted = $InstallDir -replace "'", "''"
                $pathStep = @(
                    'Add Porter to your PATH: run this line, then open a new PowerShell window:',
                    "     [Environment]::SetEnvironmentVariable('Path', '$quoted;' + [Environment]::GetEnvironmentVariable('Path', 'User'), 'User')"
                )
            }
        }

        # The next steps, the last lines printed.
        $port = if ($env:PORTER_PORT) { $env:PORTER_PORT } else { '7720' }
        $steps = @()
        if ($pathStep) { $steps += , $pathStep }
        $steps += , @($daemonStep)
        $steps += , @("Open http://127.0.0.1:$port in your browser")
        Write-Host ''
        Write-Host 'Next steps:'
        $n = 1
        foreach ($step in $steps) {
            Write-Host "  $n. $($step[0])"
            foreach ($more in @($step | Select-Object -Skip 1)) { Write-Host "  $more" }
            $n++
        }
    } finally {
        Remove-Item -LiteralPath $Tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
}
