<#
.SYNOPSIS
  Acceptance preflight: decide in one call whether a GUI run may start.

.DESCRIPTION
  Checks, in order (each one is reported, the first failures do not hide later ones):
    disk          free space on the target drive >= -MinFreeGB
    exe           the app exists and was built after the -Commit commit time
    resources     pdfium, dictionary, adapters and plugin-host next to the exe
    instances     -Exe is running and no other Agentero GUI instance is
                  (another instance would receive the CLI requests instead)
    lock          the GUI lock is free or held by -Owner
    foreign       no ui_action in the last -ForeignMinutes minutes of the Host
                  log whose actionId is not in our own commands.ndjson files
    controls      every id in -RequireControls is present in `ui actions --json`
    zotero        optional: records zotero.sqlite mtime (-ZoteroDir), or compares
                  it with an earlier preflight.json (-ZoteroBaseline)
  Prints one JSON line {ok, checks:[{name, ok, detail}]} and writes preflight.json
  to the output directory. Exit code 0 when every check passed, 1 otherwise.

  Paths come from parameters, then AGENTERO_EXE / AGENTERO_CLI / AGENTERO_LOG,
  then defaults under <target>\debug (see lib.ps1). Paths in the output are
  shown relative to the repo or with the home directory replaced by <home>.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/acceptance/preflight.ps1 -RequireControls chat.site.chatgpt
#>
param(
	[string]$Exe,
	[string]$Cli,
	[string]$LogPath,
	[string]$OutDir,
	[string]$Commit = 'HEAD',
	[string]$Owner,
	[string[]]$RequireControls = @(),
	[string]$Window = 'main',
	[int]$ForeignMinutes = 5,
	[double]$MinFreeGB = 15,
	[string]$ZoteroDir,
	[string]$ZoteroBaseline,
	[switch]$SkipRunning
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')

$paths = Resolve-AccPaths -Exe $Exe -Cli $Cli -LogPath $LogPath -OutDir $OutDir
if (-not $Owner) { $Owner = Get-AccDefaultOwner }
$RequireControls = Split-AccList $RequireControls
$checks = New-Object System.Collections.ArrayList

function Format-AccPath([string]$Path) {
	if (-not $Path) { return '' }
	$text = $Path
	if ($text.StartsWith($paths.Repo, [System.StringComparison]::OrdinalIgnoreCase)) {
		$text = '<repo>' + $text.Substring($paths.Repo.Length)
	}
	if ($env:USERPROFILE -and $text.StartsWith($env:USERPROFILE, [System.StringComparison]::OrdinalIgnoreCase)) {
		$text = '<home>' + $text.Substring($env:USERPROFILE.Length)
	}
	return $text
}

function Add-Check([string]$Name, [bool]$Ok, [string]$Detail) {
	[void]$checks.Add([ordered]@{ name = $Name; ok = $Ok; detail = $Detail })
}

# disk
$free = Get-AccFreeGB $paths.Target
Add-Check 'disk' ($free -ge $MinFreeGB) "free ${free}G, minimum ${MinFreeGB}G"

# exe built after the target commit
$exeItem = Get-Item -LiteralPath $paths.Exe -ErrorAction SilentlyContinue
if (-not $exeItem) {
	Add-Check 'exe' $false "missing: $(Format-AccPath $paths.Exe)"
} else {
	$commitTime = & git -C $paths.Repo log -1 --format=%cI $Commit 2>$null
	if ($LASTEXITCODE -ne 0 -or -not $commitTime) {
		Add-Check 'exe' $false "unknown commit '$Commit'"
	} else {
		$committed = [DateTimeOffset]::Parse("$commitTime".Trim())
		$built = [DateTimeOffset]$exeItem.LastWriteTime
		$ok = $built -ge $committed
		Add-Check 'exe' $ok ("built {0:o}, {1} committed {2:o} ({3})" -f $built, (Get-AccCommit $Commit), $committed, (Format-AccPath $paths.Exe))
	}
}

# resources next to the exe (no-bundle and installed layouts are the same)
$exeDir = Split-Path -Parent $paths.Exe
$required = @('pdfium\pdfium.dll', 'dictionary\lexicon.sqlite', 'adapters\manifest.json', 'agentero-plugin-host.exe')
$missing = @($required | Where-Object { -not (Test-Path -LiteralPath (Join-Path $exeDir $_)) })
if ($missing.Count -eq 0) {
	Add-Check 'resources' $true "all $($required.Count) present"
} else {
	Add-Check 'resources' $false "missing: $($missing -join ', ')"
}

# running instances
if ($SkipRunning) {
	Add-Check 'instances' $true 'skipped (-SkipRunning)'
} else {
	$exeFull = [System.IO.Path]::GetFullPath($paths.Exe)
	$gui = @(Get-Process -Name agentero -ErrorAction SilentlyContinue | Where-Object {
			$_.Path -and ($_.Path -notmatch '[\\/]cli[\\/]agentero\.exe$')
		})
	$mine = @($gui | Where-Object { $_.Path -ieq $exeFull })
	$others = @($gui | Where-Object { $_.Path -ine $exeFull })
	$detail = "expected running: $(Format-AccPath $exeFull)"
	if ($mine.Count -gt 0) { $detail = "pid $($mine[0].Id) started $($mine[0].StartTime.ToString('o'))" }
	if ($others.Count -gt 0) {
		$detail = "$detail; other instance(s): " + (($others | ForEach-Object { "$($_.Id) $(Format-AccPath $_.Path)" }) -join ', ')
	}
	Add-Check 'instances' (($mine.Count -eq 1) -and ($others.Count -eq 0)) $detail
}

# GUI lock
$holder = $null
if (Test-Path -LiteralPath $paths.Lock) {
	$holder = Get-Content -LiteralPath $paths.Lock -TotalCount 1
	if ($holder) { $holder = $holder.Trim() }
}
Add-Check 'lock' ((-not $holder) -or ($holder -eq $Owner)) ("holder: " + $(if ($holder) { $holder } else { 'none' }))

# foreign ui_action entries in the Host log
if (-not $paths.LogPath -or -not (Test-Path -LiteralPath $paths.LogPath)) {
	Add-Check 'foreign' $false "log not found: $(Format-AccPath $paths.LogPath)"
} else {
	$own = New-Object 'System.Collections.Generic.HashSet[string]'
	$runsRoot = Join-Path $paths.Repo 'tmp\acceptance\runs'
	$cutoff = (Get-Date).AddMinutes(-$ForeignMinutes)
	$ownFiles = @(Get-ChildItem -Path $runsRoot -Filter 'commands.ndjson' -Recurse -ErrorAction SilentlyContinue |
			Where-Object { $_.LastWriteTime -ge $cutoff.AddMinutes(-1) })
	foreach ($file in $ownFiles) {
		foreach ($line in [System.IO.File]::ReadAllLines($file.FullName)) {
			if ($line -match '"actionId":"([0-9a-fA-F-]+)"') { [void]$own.Add($Matches[1]) }
		}
	}
	$foreign = @()
	$pattern = '^\[(\d{4}-\d{2}-\d{2})\]\[(\d{2}:\d{2}:\d{2})\].*op start ui_action id=([0-9a-fA-F-]+)'
	foreach ($line in (Get-Content -LiteralPath $paths.LogPath -Tail 3000 -Encoding UTF8)) {
		if ($line -notmatch $pattern) { continue }
		$at = [datetime]::ParseExact("$($Matches[1]) $($Matches[2])", 'yyyy-MM-dd HH:mm:ss', $null)
		if ($at -lt $cutoff) { continue }
		if (-not $own.Contains($Matches[3])) { $foreign += "$($Matches[2]) $($Matches[3])" }
	}
	$detail = "last ${ForeignMinutes}m: $($foreign.Count) foreign"
	if ($foreign.Count -gt 0) { $detail = "$detail (" + (($foreign | Select-Object -First 3) -join ', ') + ')' }
	Add-Check 'foreign' ($foreign.Count -eq 0) $detail
}

# required controls
if ($RequireControls.Count -gt 0) {
	$running = @($checks | Where-Object { $_.name -eq 'instances' })[0]
	if (-not $running.ok) {
		Add-Check 'controls' $false 'not checked: the expected instance is not running alone'
	} else {
		try {
			$r = Invoke-AccUi -UiArgs @('actions', '--window', $Window)
			$controls = Get-AccControls $r
			$absent = @($RequireControls | Where-Object { (Find-AccControl $controls $_).Count -eq 0 })
			if (-not $r.Ok) {
				Add-Check 'controls' $false "ui actions failed: $($r.Code)"
			} else {
				Add-Check 'controls' ($absent.Count -eq 0) $(if ($absent.Count -eq 0) { "all $($RequireControls.Count) present" } else { "absent: $($absent -join ', ')" })
			}
		} catch {
			Add-Check 'controls' $false "$_"
		}
	}
}

# Zotero data directory must not change during a run
$zotero = $null
if ($ZoteroDir) {
	$db = Get-Item -LiteralPath (Join-Path $ZoteroDir 'zotero.sqlite') -ErrorAction SilentlyContinue
	if ($db) {
		$zotero = $db.LastWriteTimeUtc.ToString('o')
		Add-Check 'zotero' $true "baseline mtime $zotero"
	} else {
		Add-Check 'zotero' $false 'zotero.sqlite not found in -ZoteroDir'
	}
}
if ($ZoteroBaseline) {
	$base = Get-Content -LiteralPath $ZoteroBaseline -Raw | ConvertFrom-Json
	$before = $base.zoteroMtime
	if (-not $before) {
		Add-Check 'zotero-unchanged' $false 'baseline has no zoteroMtime'
	} elseif (-not $zotero) {
		Add-Check 'zotero-unchanged' $false 'pass -ZoteroDir together with -ZoteroBaseline'
	} else {
		Add-Check 'zotero-unchanged' ($before -eq $zotero) "before $before, now $zotero"
	}
}

$allOk = @($checks | Where-Object { -not $_.ok }).Count -eq 0
$result = [ordered]@{
	ok          = $allOk
	at          = (Get-Date).ToString('o')
	commit      = Get-AccCommit $Commit
	owner       = $Owner
	zoteroMtime = $zotero
	checks      = $checks
}
Write-AccJsonFile (Join-Path $paths.OutDir 'preflight.json') $result
$result | ConvertTo-Json -Compress -Depth 6
if ($allOk) { exit 0 }
exit 1
