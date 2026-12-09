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
# A non-interactive session, redirected standard input or no yes: nothing is
# changed. The last lines it prints are the numbered next steps.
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

    # Test hooks: with PORTER_INSTALL_TEST_HOOKS=1, functions of these names
    # the caller defined replace the ones below, so the tests never read or
    # write a real user PATH and can answer the question. Without it the
    # script always uses its own.
    $hooks = $env:PORTER_INSTALL_TEST_HOOKS -eq '1'
    function Test-Hooked([string]$Name) { $hooks -and [bool](Get-Command $Name -CommandType Function -ErrorAction SilentlyContinue) }
    # Asked once, before the script defines its own functions of these names.
    $hookedAnswer = Test-Hooked Read-PorterInstallAnswer

    # The user's PATH as stored (REG_EXPAND_SZ: %USERPROFILE%\… entries stay
    # unexpanded, which [Environment]::SetEnvironmentVariable would lose).
    if (-not (Test-Hooked Get-PorterInstallUserPath)) {
        function Get-PorterInstallUserPath {
            if ($IsWindows -eq $false) { return $null }
            $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
            if (-not $key) { return $null }
            try { return $key.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } finally { $key.Dispose() }
        }
    }
    if (-not (Test-Hooked Set-PorterInstallUserPath)) {
        function Set-PorterInstallUserPath([string]$Value) {
            if ($IsWindows -eq $false) { throw 'the user PATH can be changed on Windows only' }
            $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
            try { $key.SetValue('Path', $Value, [Microsoft.Win32.RegistryValueKind]::ExpandString) } finally { $key.Dispose() }
            # Windows opened from now on see the new PATH once WM_SETTINGCHANGE
            # is broadcast. Both .NET Framework and .NET broadcast it after any
            # user-variable call, also one deleting a variable that is not
            # there, which writes nothing (see install.md, key decisions).
            [Environment]::SetEnvironmentVariable('PORTER_INSTALL_REFRESH', $null, 'User')
        }
    }
    # The answer to the question, or $null for none. Standard input that is
    # redirected (a pipe, a file, an empty one) is no answer: Read-Host would
    # read "" from it, which is the default yes.
    if (-not $hookedAnswer) {
        function Read-PorterInstallAnswer {
            if ([Console]::IsInputRedirected) { return $null }
            try { return Read-Host } catch { return $null }
        }
    }
    # Whether a question can be asked at all: not in a -NonInteractive
    # session, nor with standard input redirected.
    function Test-CanAsk {
        if ($hookedAnswer) { return $true }
        if ([Console]::IsInputRedirected) { return $false }
        return -not ([Environment]::GetCommandLineArgs() | Where-Object { $_ -match '^-noni' })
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

        # The service: re-installed when it runs this binary.
        if ($ours) {
            Say 'the Porter task ran this binary: running `porter daemon install --keep-env` again'
            & $Dest daemon install --keep-env
            if ($LASTEXITCODE -ne 0) { Fail "the binary is installed, but ``$Dest daemon install --keep-env`` failed; run it again" }
            Say "Porter already runs in the background and was restarted on $Version"
        } elseif ($other) {
            Say "the Porter task $($other.TaskPath)$($other.TaskName) runs another binary; left as it is"
        }

        # PATH: the user's, stored, and this session's.
        $pathStep = $null
        $userPath = Get-PorterInstallUserPath
        if (Test-InPath $userPath $InstallDir) {
            if (-not (Test-InPath $env:Path $InstallDir)) { $env:Path = "$InstallDir;$env:Path" }
        } elseif (-not (Test-InPath $env:Path $InstallDir)) {
            if ($Modify -eq 'ask') {
                $Modify = 'no'
                if (Test-CanAsk) {
                    Say "$InstallDir is not on your PATH yet, so typing ``porter`` would not work"
                    Write-Host -NoNewline 'Add Porter to your PATH so you can type `porter`? [Y/n] '
                    $answer = Read-PorterInstallAnswer
                    if ($null -eq $answer) { Write-Host '' }
                    if ($null -ne $answer -and $answer.Trim() -match '^(|y|yes)$') { $Modify = 'yes' }
                }
            }
            $added = $false
            if ($Modify -eq 'yes') {
                $new = if ($userPath) { "$InstallDir;$userPath" } else { $InstallDir }
                # A user PATH that cannot be written (a policy, a locked key)
                # does not fail the install: the way to add it is printed.
                try {
                    Set-PorterInstallUserPath $new
                    $added = $true
                } catch {
                    Say "warning: cannot change your user PATH ($($_.Exception.Message)); nothing was changed"
                }
            }
            if ($added) {
                $env:Path = "$InstallDir;$env:Path"
                Say "added $InstallDir to your user PATH"
            } else {
                $again = '& ([scriptblock]::Create((irm https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.ps1))) -Yes'
                $default = if ($env:LOCALAPPDATA) { (Join-Path $env:LOCALAPPDATA 'Programs\porter').TrimEnd('\') } else { $null }
                if ($InstallDir.TrimEnd('\') -ne $default) { $again += " -InstallDir '$($InstallDir -replace "'", "''")'" }
                $pathStep = @(
                    'Add Porter to your PATH: run the installer again and press Enter at the question, or run:',
                    "     $again"
                )
            }
        }

        # The step about the daemon: by the full path when `porter` would run
        # another copy, or when a task of another copy is left alone.
        $runPorter = 'porter'
        $found = Get-Command porter -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($other -or ($found -and $found.Source -ne $Dest)) { $runPorter = "& '$($Dest -replace "'", "''")'" }
        $daemonStep = $null
        if ($other) {
            $daemonStep = "A Porter task runs another copy of porter ($($other.TaskPath)$($other.TaskName)); to switch it to this one, run: $runPorter daemon install"
        } elseif (-not $ours) {
            $daemonStep = "Run: $runPorter daemon install   (starts Porter now and at every logon)"
        }

        # The next steps, the last lines printed. (The task sets no port of
        # its own: the panel is on the default one.)
        $steps = @()
        if ($pathStep) { $steps += , $pathStep }
        if ($daemonStep) { $steps += , @($daemonStep) }
        $steps += , @('Open http://127.0.0.1:7720 in your browser')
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
