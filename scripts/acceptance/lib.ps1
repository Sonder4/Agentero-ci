# Shared helpers for the acceptance scripts in this folder.
# Dot-source it from a script:  . (Join-Path $PSScriptRoot 'lib.ps1')
#
# Windows PowerShell 5.1 compatible. Keep this file ASCII-only: 5.1 reads
# BOM-less files as the ANSI code page.
#
# Nothing machine-specific is hard-coded. Every path comes from, in order:
# an explicit parameter, an environment variable, or a default derived from
# the repo checkout (see Resolve-AccPaths).

$script:AccRepo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$script:AccCli = $null
$script:AccOutDir = $null
$script:AccUtf8 = New-Object System.Text.UTF8Encoding($false)

function Get-AccTargetDir {
	if ($env:CARGO_TARGET_DIR) { return $env:CARGO_TARGET_DIR }
	return (Join-Path $script:AccRepo 'target')
}

function Resolve-AccValue {
	param([string]$Value, [string]$EnvName, [string]$Default)
	if ($Value) { return $Value }
	$fromEnv = [Environment]::GetEnvironmentVariable($EnvName)
	if ($fromEnv) { return $fromEnv }
	return $Default
}

# Defaults:
#   Exe      AGENTERO_EXE   <target>\debug\agentero.exe
#   Cli      AGENTERO_CLI   <target>\debug\agentero-cli.exe
#   LogPath  AGENTERO_LOG   %LOCALAPPDATA%\com.poco-ai.agentero\logs\agentero.log
#   OutDir   AGENTERO_ACCEPTANCE_OUT   <repo>\tmp\acceptance\runs\<run-id>
#   Lock     AGENTERO_GUI_LOCK         <repo>\tmp\acceptance\GUI.lock
# <target> is CARGO_TARGET_DIR when set, otherwise <repo>\target.
function Resolve-AccPaths {
	param([string]$Exe, [string]$Cli, [string]$LogPath, [string]$OutDir, [string]$RunId)
	$target = Get-AccTargetDir
	if (-not $RunId) { $RunId = Get-Date -Format 'yyyyMMdd-HHmmss' }
	$defaultLog = ''
	if ($env:LOCALAPPDATA) {
		$defaultLog = Join-Path $env:LOCALAPPDATA 'com.poco-ai.agentero\logs\agentero.log'
	}
	$paths = [ordered]@{
		Repo    = $script:AccRepo
		Target  = $target
		Exe     = Resolve-AccValue $Exe 'AGENTERO_EXE' (Join-Path $target 'debug\agentero.exe')
		Cli     = Resolve-AccValue $Cli 'AGENTERO_CLI' (Join-Path $target 'debug\agentero-cli.exe')
		LogPath = Resolve-AccValue $LogPath 'AGENTERO_LOG' $defaultLog
		OutDir  = Resolve-AccValue $OutDir 'AGENTERO_ACCEPTANCE_OUT' (Join-Path $script:AccRepo "tmp\acceptance\runs\$RunId")
		Lock    = Resolve-AccValue '' 'AGENTERO_GUI_LOCK' (Join-Path $script:AccRepo 'tmp\acceptance\GUI.lock')
		RunId   = $RunId
	}
	New-Item -ItemType Directory -Force -Path $paths.OutDir | Out-Null
	$script:AccCli = $paths.Cli
	$script:AccOutDir = $paths.OutDir
	return $paths
}

function Get-AccDefaultOwner {
	if ($env:AGENTERO_ACCEPTANCE_OWNER) { return $env:AGENTERO_ACCEPTANCE_OWNER }
	return 'tester'
}

# `-Phases a,b` arrives as one string under `powershell -File`; split it.
function Split-AccList {
	param([string[]]$Items)
	return @($Items | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
}

function Write-AccJsonLine {
	param([string]$Path, $Object)
	$line = ($Object | ConvertTo-Json -Compress -Depth 8) + "`n"
	[System.IO.File]::AppendAllText($Path, $line, $script:AccUtf8)
}

function Write-AccJsonFile {
	param([string]$Path, $Object)
	[System.IO.File]::WriteAllText($Path, ($Object | ConvertTo-Json -Depth 8), $script:AccUtf8)
}

function Get-AccFreeGB {
	param([string]$Path)
	$root = [System.IO.Path]::GetPathRoot([System.IO.Path]::GetFullPath($Path))
	$drive = New-Object System.IO.DriveInfo($root)
	return [math]::Round($drive.AvailableFreeSpace / 1GB, 1)
}

# Runs `agentero ui <args> --json` and records the call in commands.ndjson
# (the last argument is redacted with -SecretLastArg, e.g. for `fill`).
#
# Exit codes follow cli/src/error.rs: 0 ok, 1 business error (for example
# control_not_found), 2 usage, 3 Vault, 4 needs confirmation. Business errors
# are returned to the caller, which records a FAIL and moves on. Usage and
# Vault errors, or output that is not JSON (CLI missing, app unreachable),
# throw "ACC_ABORT: ..." because retrying cannot help.
function Invoke-AccUi {
	param([Parameter(Mandatory = $true)][string[]]$UiArgs, [switch]$SecretLastArg)
	if (-not $script:AccCli) { throw 'ACC_ABORT: Resolve-AccPaths was not called' }
	$logged = @($UiArgs)
	if ($SecretLastArg -and $logged.Count -gt 0) { $logged[$logged.Count - 1] = '<redacted>' }
	$prev = $ErrorActionPreference
	$ErrorActionPreference = 'Continue'
	$sw = [System.Diagnostics.Stopwatch]::StartNew()
	$out = $null
	$exit = -1
	try {
		$out = & $script:AccCli 'ui' @UiArgs '--json' 2>$null
		$exit = $LASTEXITCODE
	} catch {
		$ErrorActionPreference = $prev
		throw "ACC_ABORT: cannot run the CLI ($($_.Exception.Message)); pass -Cli or set AGENTERO_CLI"
	} finally {
		$ErrorActionPreference = $prev
	}
	$sw.Stop()
	$line = @($out | Where-Object { $_ -match '^\s*\{' }) | Select-Object -Last 1
	$json = $null
	if ($line) { try { $json = $line | ConvertFrom-Json } catch { $json = $null } }
	$ok = $false
	$code = $null
	$actionId = $null
	if ($null -ne $json) {
		$ok = [bool]$json.ok
		if ($ok -and $json.data) {
			$actionId = $json.data.actionId
		} elseif ($json.error) {
			$code = $json.error.code
			if ($json.error.details) { $actionId = $json.error.details.actionId }
		}
	}
	Write-AccJsonLine (Join-Path $script:AccOutDir 'commands.ndjson') ([ordered]@{
			ts       = (Get-Date).ToString('o')
			args     = $logged
			exit     = $exit
			ok       = $ok
			code     = $code
			actionId = $actionId
			ms       = $sw.ElapsedMilliseconds
		})
	$label = "ui $($logged -join ' ')"
	if ($null -eq $json) { throw "ACC_ABORT: $label returned no JSON (exit $exit)" }
	if ($exit -eq 2 -or $exit -eq 3) { throw "ACC_ABORT: $label failed with $code (exit $exit)" }
	return [pscustomobject]@{
		Exit     = $exit
		Ok       = $ok
		Code     = $code
		ActionId = $actionId
		Json     = $json
		Ms       = $sw.ElapsedMilliseconds
	}
}

function Get-AccControls {
	param($Result)
	if ($Result -and $Result.Ok -and $Result.Json.data -and $Result.Json.data.controls) {
		return @($Result.Json.data.controls)
	}
	return @()
}

function Find-AccControl {
	param($Controls, [string]$Id)
	return @($Controls | Where-Object { $_.id -eq $Id })
}

function Get-AccState {
	param($Control, [string]$Key)
	if ($Control -and $Control.state) { return $Control.state.$Key }
	return $null
}

function Write-AccResult {
	param([string]$Phase, [string]$Step, [string]$Result, [int]$Attempts, [long]$Ms, [string]$Evidence)
	Write-AccJsonLine (Join-Path $script:AccOutDir 'results.ndjson') ([ordered]@{
			ts       = (Get-Date).ToString('o')
			phase    = $Phase
			step     = $Step
			result   = $Result
			attempts = $Attempts
			ms       = $Ms
			evidence = $Evidence
		})
}

function Write-AccSkip {
	param([string]$Phase, [string]$Step, [string]$Reason)
	Write-AccResult $Phase $Step 'SKIP' 0 0 $Reason
}

function Save-AccScreenshot {
	param([string]$Name, [string]$Window = 'main')
	$shot = Join-Path $script:AccOutDir "$Name.png"
	try {
		$r = Invoke-AccUi -UiArgs @('screenshot', '-o', $shot, '--window', $Window)
		if ($r.Ok) { return (Split-Path -Leaf $shot) }
	} catch {
		# A missing screenshot must not hide the original failure.
	}
	return $null
}

# Runs one UI action exactly once (actions are not idempotent, so they are
# never retried). Records a FAIL only when the action itself fails.
function Invoke-AccAction {
	param([string]$Phase, [string]$Step, [string[]]$UiArgs, [string]$Window = 'main')
	$r = Invoke-AccUi -UiArgs $UiArgs
	if ($r.Ok) { return $true }
	$evidence = "ui $($UiArgs -join ' ') -> $($r.Code)"
	$shot = Save-AccScreenshot "$Phase-$Step" $Window
	if ($shot) { $evidence = "$evidence; screenshot=$shot" }
	Write-AccResult $Phase $Step 'FAIL' 1 $r.Ms $evidence
	return $false
}

# Runs an assertion with up to $Retries attempts, 500 ms apart. $Body must
# only read state and return @{ Pass = [bool]; Evidence = [string] }.
# Records PASS or FAIL in results.ndjson; screenshots only on FAIL.
function Invoke-AccCheck {
	param([string]$Phase, [string]$Step, [scriptblock]$Body, [int]$Retries = 3, [string]$Window = 'main')
	$sw = [System.Diagnostics.Stopwatch]::StartNew()
	$outcome = $null
	$attempts = 0
	while ($attempts -lt $Retries) {
		$attempts++
		try {
			$outcome = @(& $Body) | Select-Object -Last 1
		} catch {
			if ("$_" -like 'ACC_ABORT:*') { throw }
			$outcome = @{ Pass = $false; Evidence = "exception: $_" }
		}
		if ($outcome -and $outcome.Pass) { break }
		if ($attempts -lt $Retries) { Start-Sleep -Milliseconds 500 }
	}
	$sw.Stop()
	$result = 'FAIL'
	if ($outcome -and $outcome.Pass) { $result = 'PASS' }
	$evidence = ''
	if ($outcome) { $evidence = [string]$outcome.Evidence }
	if ($result -eq 'FAIL') {
		$shot = Save-AccScreenshot "$Phase-$Step" $Window
		if ($shot) { $evidence = "$evidence; screenshot=$shot" }
	}
	Write-AccResult $Phase $Step $result $attempts $sw.ElapsedMilliseconds $evidence
	return ($result -eq 'PASS')
}

function Enter-AccLock {
	param([string]$Lock, [string]$Owner)
	if (Test-Path -LiteralPath $Lock) {
		$holder = Get-Content -LiteralPath $Lock -TotalCount 1
		if ($holder) { $holder = $holder.Trim() }
		if ($holder -ne $Owner) { throw "ACC_ABORT: GUI lock is held by '$holder'" }
	}
	[System.IO.File]::WriteAllText($Lock, $Owner, $script:AccUtf8)
}

function Exit-AccLock {
	param([string]$Lock, [string]$Owner)
	if (-not (Test-Path -LiteralPath $Lock)) { return }
	$holder = Get-Content -LiteralPath $Lock -TotalCount 1
	if ($holder -and $holder.Trim() -eq $Owner) { Remove-Item -LiteralPath $Lock }
}

function Get-AccCommit {
	param([string]$Rev = 'HEAD')
	$sha = & git -C $script:AccRepo rev-parse --short $Rev 2>$null
	if ($LASTEXITCODE -ne 0 -or -not $sha) { return 'unknown' }
	return "$sha".Trim()
}

# Writes meta.json and renders report.md with summarize.mjs. Returns the
# summarizer's exit code (0 when no step failed).
function Complete-AccRun {
	param($Paths, $Meta)
	$Meta['endedAt'] = (Get-Date).ToString('o')
	$Meta['freeAfterGB'] = Get-AccFreeGB $Paths.Target
	Write-AccJsonFile (Join-Path $Paths.OutDir 'meta.json') $Meta
	& node (Join-Path $PSScriptRoot 'summarize.mjs') $Paths.OutDir
	return $LASTEXITCODE
}
