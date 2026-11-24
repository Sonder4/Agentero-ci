<#
.SYNOPSIS
  Scripted playbook: right-rail web chat sites (ChatGPT / Claude / Gemini).

.DESCRIPTION
  Prototype of a scripted acceptance playbook. Every UI call goes through
  Invoke-AccUi (always --json). Each check writes one line to results.ndjson;
  at the end summarize.mjs renders report.md (<= 40 lines).

  Phases (run all by default, or pick with -Phases):
    sites     each site button selects that site and only that site
    quote     with -Note: quote the active Markdown note, then check that the
              attach button exists only on ChatGPT and copy exists everywhere
    sidebar   collapsing the right rail or switching to an Agent hides the
              site buttons, and switching back restores them

  Not scripted (need a login, a restart, a clipboard or a visual check):
  login flow, restart remembers the site, PDF ask card, cross-window open.
  Those stay manual in the playbook.

  Precondition: run preflight.ps1 first. This script takes the GUI lock for
  -Owner, does not change settings, and leaves the ChatGPT site selected.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/acceptance/chat-sites.ps1 -Note notes/live-quote.md
#>
param(
	[string]$Cli,
	[string]$LogPath,
	[string]$OutDir,
	[string]$Owner,
	[string]$Note,
	[string[]]$Phases = @('sites', 'quote', 'sidebar'),
	[string]$BuildCommit
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')

$paths = Resolve-AccPaths -Cli $Cli -LogPath $LogPath -OutDir $OutDir -RunId ('chat-sites-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
if (-not $Owner) { $Owner = Get-AccDefaultOwner }
$Phases = Split-AccList $Phases
$sites = @('chatgpt', 'claude', 'gemini')
$meta = [ordered]@{
	playbook     = 'chat-sites'
	buildCommit  = $(if ($BuildCommit) { $BuildCommit } else { 'unknown' })
	repoCommit   = Get-AccCommit
	startedAt    = (Get-Date).ToString('o')
	freeBeforeGB = Get-AccFreeGB $paths.Target
	phases       = $Phases
}

function Get-MainControls {
	return Get-AccControls (Invoke-AccUi -UiArgs @('actions', '--window', 'main'))
}

function Test-SiteSelected([string]$Expected) {
	$controls = Get-MainControls
	$states = @()
	$pass = $true
	foreach ($site in $sites) {
		$match = Find-AccControl $controls "chat.site.$site"
		if ($match.Count -ne 1) {
			$pass = $false
			$states += "${site}=missing"
			continue
		}
		$pressed = "$(Get-AccState $match[0] 'pressed')"
		$states += "${site}=$pressed"
		if (($site -eq $Expected) -ne ($pressed -eq 'True')) { $pass = $false }
	}
	return @{ Pass = $pass; Evidence = "expected $Expected; " + ($states -join ' ') }
}

function Test-SiteButtonsVisible([bool]$Visible) {
	$controls = Get-MainControls
	$count = @($controls | Where-Object { "$($_.id)" -like 'chat.site.*' }).Count
	if ($Visible) { return @{ Pass = ($count -eq 3); Evidence = "chat.site.* count=$count, expected 3" } }
	return @{ Pass = ($count -eq 0); Evidence = "chat.site.* count=$count, expected 0" }
}

function Test-QuoteButtons([string]$Site) {
	$controls = Get-MainControls
	$attach = (Find-AccControl $controls 'chatgpt.quote.attach').Count
	# zh-CN label is matched via escapes so this file stays ASCII-only.
	# zh-CN label is matched via escapes so this file stays ASCII-only.
	$copy = @($controls | Where-Object { "$($_.label)" -match 'Copy quote|\u590D\u5236\u5F15\u7528' }).Count
	if ($Site -eq 'chatgpt') {
		return @{ Pass = ($attach -eq 1); Evidence = "attach=$attach copy=$copy on $Site" }
	}
	return @{ Pass = (($attach -eq 0) -and ($copy -ge 1)); Evidence = "attach=$attach copy=$copy on $Site" }
}

$exitCode = 0
Enter-AccLock -Lock $paths.Lock -Owner $Owner
try {
	if (-not (Invoke-AccAction 'setup' 'open-sidebar' @('command', 'chatgpt.open'))) {
		throw 'ACC_ABORT: chatgpt.open failed; the right rail is required by every phase'
	}

	if ($Phases -contains 'sites') {
		foreach ($site in @('claude', 'gemini', 'chatgpt')) {
			if (Invoke-AccAction 'sites' "click-$site" @('click', "chat.site.$site")) {
				[void](Invoke-AccCheck 'sites' "selected-$site" { Test-SiteSelected $site })
			}
		}
	}

	if ($Phases -contains 'quote') {
		if (-not $Note) {
			Write-AccSkip 'quote' 'all' 'pass -Note <vault-relative .md> to run this phase'
		} elseif ((Invoke-AccAction 'quote' 'open-note' @('open', $Note)) -and
			(Invoke-AccAction 'quote' 'ask' @('command', 'chatgpt.selection.ask'))) {
			foreach ($site in $sites) {
				if (Invoke-AccAction 'quote' "click-$site" @('click', "chat.site.$site")) {
					[void](Invoke-AccCheck 'quote' "buttons-$site" { Test-QuoteButtons $site })
				}
			}
		}
	}

	if ($Phases -contains 'sidebar') {
		if (Invoke-AccAction 'sidebar' 'collapse' @('click', 'ai.sidebar.toggle')) {
			[void](Invoke-AccCheck 'sidebar' 'hidden-when-collapsed' { Test-SiteButtonsVisible $false })
			[void](Invoke-AccAction 'sidebar' 'expand' @('click', 'ai.sidebar.toggle'))
		}
		if (Invoke-AccAction 'sidebar' 'agent-mode' @('click', 'ai.sidebar.mode.codex')) {
			[void](Invoke-AccCheck 'sidebar' 'hidden-in-agent-mode' { Test-SiteButtonsVisible $false })
		}
		if (Invoke-AccAction 'sidebar' 'chat-mode' @('click', 'ai.sidebar.mode.chat')) {
			[void](Invoke-AccCheck 'sidebar' 'restored-in-chat-mode' { Test-SiteButtonsVisible $true })
		}
	}

	[void](Invoke-AccAction 'teardown' 'select-chatgpt' @('click', 'chat.site.chatgpt'))
} catch {
	$message = "$_"
	Write-AccResult 'abort' 'run' 'FAIL' 1 0 $message
	$meta['aborted'] = $message
	$exitCode = 2
} finally {
	Exit-AccLock -Lock $paths.Lock -Owner $Owner
}

$summaryExit = Complete-AccRun $paths $meta
if ($exitCode -ne 0) { exit $exitCode }
exit $summaryExit
