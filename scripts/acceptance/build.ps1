<#
.SYNOPSIS
  Acceptance build: debug app without installers, plus the debug CLI.

.DESCRIPTION
  Runs, from the repo root:
    1. pnpm install --frozen-lockfile   only when pnpm-lock.yaml changed since
                                        the last successful install (-ForceInstall
                                        always runs it)
    2. pnpm tauri build --debug --no-bundle [--config <ConfigPath>]
    3. cargo build -p agentero-cli      (debug)
  The app lands in <target>\debug\agentero.exe and the CLI next to it, where
  <target> is CARGO_TARGET_DIR or <repo>\target. Reusing one target dir keeps
  builds incremental; do not point it at a fresh worktree target.

  Stops before building when free disk on the target drive is below -MinFreeGB.
  Writes build.json (commit, durations, disk before/after, exit codes) and the
  raw logs to the output directory, prints build.json as one line, and exits
  non-zero when any step fails.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/acceptance/build.ps1
#>
param(
	[string]$OutDir,
	[string]$ConfigPath,
	[double]$MinFreeGB = 15,
	[switch]$ForceInstall,
	[switch]$SkipCli
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')

$paths = Resolve-AccPaths -OutDir $OutDir -RunId ('build-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$repo = $paths.Repo
$target = $paths.Target
$env:CARGO_TARGET_DIR = $target
New-Item -ItemType Directory -Force -Path $target | Out-Null

$summary = [ordered]@{
	commit      = Get-AccCommit
	dirty       = [bool](& git -C $repo status --porcelain --untracked-files=no 2>$null)
	target      = '<target>'
	freeBeforeGB = Get-AccFreeGB $target
	install     = 'skipped'
	steps       = [ordered]@{}
	ok          = $false
}

function Invoke-BuildStep {
	param([string]$Name, [string]$File, [string[]]$StepArgs)
	$log = Join-Path $paths.OutDir "$Name.log"
	$sw = [System.Diagnostics.Stopwatch]::StartNew()
	$prev = $ErrorActionPreference
	$ErrorActionPreference = 'Continue'
	try {
		& $File @StepArgs *> $log
		$exit = $LASTEXITCODE
	} finally {
		$ErrorActionPreference = $prev
	}
	$sw.Stop()
	$summary.steps[$Name] = [ordered]@{
		exit         = $exit
		seconds      = [math]::Round($sw.Elapsed.TotalSeconds)
		freeAfterGB  = Get-AccFreeGB $target
		log          = "$Name.log"
	}
	return ($exit -eq 0)
}

function Finish([int]$Code) {
	$summary.freeAfterGB = Get-AccFreeGB $target
	$summary.ok = ($Code -eq 0)
	Write-AccJsonFile (Join-Path $paths.OutDir 'build.json') $summary
	$summary | ConvertTo-Json -Compress -Depth 6
	exit $Code
}

if ($summary.freeBeforeGB -lt $MinFreeGB) {
	$summary.error = "free disk $($summary.freeBeforeGB)G is below $MinFreeGB G"
	Finish 3
}

Push-Location $repo
try {
	$lock = Join-Path $repo 'pnpm-lock.yaml'
	$stamp = Join-Path $target 'acceptance-pnpm-lock.sha256'
	$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $lock).Hash
	$previous = ''
	if (Test-Path -LiteralPath $stamp) { $previous = (Get-Content -LiteralPath $stamp -TotalCount 1).Trim() }
	$haveModules = Test-Path -LiteralPath (Join-Path $repo 'node_modules')
	if ($ForceInstall -or -not $haveModules -or $hash -ne $previous) {
		$summary.install = 'ran'
		if (-not (Invoke-BuildStep 'pnpm-install' 'pnpm' @('install', '--frozen-lockfile'))) { Finish 1 }
		[System.IO.File]::WriteAllText($stamp, $hash, $script:AccUtf8)
	}

	$tauriArgs = @('tauri', 'build', '--debug', '--no-bundle')
	if ($ConfigPath) { $tauriArgs += @('--config', $ConfigPath) }
	if (-not (Invoke-BuildStep 'app' 'pnpm' $tauriArgs)) { Finish 1 }

	if (-not $SkipCli) {
		if (-not (Invoke-BuildStep 'cli' 'cargo' @('build', '-p', 'agentero-cli'))) { Finish 1 }
	}
} finally {
	Pop-Location
}
Finish 0
