# Starts Leonida 6 with the configured fidelity, pacing, and overlay settings.
# Logs are written to logs\leonida6-<cap>fps-<timestamp>-p<pid>.log beside the installation.
param(
    [ValidateRange(20, 240)][int]$FrameRate = 60,
    [string]$Test = 'none'
)
$ErrorActionPreference = 'Stop'
$tests = @($Test -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ -and $_ -ne 'none' })
$known = 'asynccompute', 'larpwater', 'larprefl', 'noreplace', 'barriers', 'heapdirect', 'optlean',
    'lean1', 'lean2', 'lean3', 'translean', 'gates', 'skiptv', 'skiptvtiled', 'stock'
if (@($tests | Where-Object { $_ -in 'larpwater', 'larprefl', 'noreplace' }).Count -gt 1) {
    throw 'larpwater, larprefl and noreplace are separate replacement folders: one at a time'
}
foreach ($t in $tests) { if ($t -notin $known) { throw "unknown -Test $t (known: $($known -join ', '))" } }

$capByVariable = $PSBoundParameters.ContainsKey('FrameRate')
$capText = if ($capByVariable) { "$FrameRate" } else { 'f10' }
$home_ = Split-Path -Parent $PSScriptRoot

$gameDirFile = Join-Path $home_ 'game-dir.txt'
if (-not (Test-Path -LiteralPath $gameDirFile)) {
    throw "Create $gameDirFile containing the path to your game directory."
}
$gameDir = (Get-Content -LiteralPath $gameDirFile -TotalCount 1).Trim()
$title = $null
$manifest = Join-Path $gameDir 'MicrosoftGame.config'
if (Test-Path -LiteralPath $manifest) {
    try {
        [xml]$cfg = Get-Content -LiteralPath $manifest -Raw
        $exeName = ($cfg.SelectSingleNode('//Executable/@Name')).Value
        if ($exeName) {
            $cand = Join-Path $gameDir $exeName
            if (Test-Path -LiteralPath $cand) { $title = $cand }
        }
    } catch {}
}
if (-not $title) {
    $cand = Get-ChildItem -LiteralPath $gameDir -Filter '*.exe' -File -ErrorAction SilentlyContinue |
        Sort-Object Length -Descending | Select-Object -First 1
    if ($cand) { $title = $cand.FullName }
}
if (-not $title -or -not (Test-Path -LiteralPath $title)) { throw "no title executable found in $gameDir" }

$exe = Join-Path $home_ 'leonida6.exe'
$fsr = Join-Path $home_ 'fsr'

Get-ChildItem env:LARP_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
$env:LARP_CACHE_DIR = Join-Path $home_ 'cache'
$env:LARP_DATA_DIR = Join-Path $home_ 'data'
$env:LARP_FSR_PATH = $fsr
if ($capByVariable) { $env:LARP_FRAME_RATE = "$FrameRate" }
$env:LARP_RESOLUTION = '1920x1080'
$env:LARP_EVEN_PACING = '1'
$env:LARP_CONTROLS = 'pad'
$env:LARP_KEPT_MIPS_MB = '2560'
$env:LARP_PROMPTS = 'auto'
$env:LARP_DS_TRIGGERS = '1'
$env:LARP_SKIP_PIPELINES = '6f225b641c5b0708'
$env:LARP_ANISO = '16'
$env:LARP_WEATHER_FIX = '1'
$env:LARP_OVERLAY_THEME = 'accent=#7851A9;ok=#A78BDA;bg=#0E0A14;bg-elevated=#150F1E;surface=#1D1529;surface-hover=#271C37;border=#2D2240;border-strong=#4A3A66'
if (Test-Path -LiteralPath (Join-Path $home_ 'shader-replace-fidelity')) {
    $env:LARP_SHADER_REPLACE = Join-Path $home_ 'shader-replace-fidelity'
}

if ('asynccompute' -in $tests) { $env:LARP_ASYNC_COMPUTE = '0' }
if ('barriers' -in $tests) {
    'LARP_BARRIER_MERGE', 'LARP_COALESCE_LIST_BARRIERS', 'LARP_TRANSITION_RUNS', 'LARP_TWIN_VERSIONING',
    'LARP_TWIN_STRIPS' | ForEach-Object { Set-Item "env:$_" '0' }
}
if ('heapdirect' -in $tests) { $env:LARP_HEAP_DIRECT = '1' }

$procName = [System.IO.Path]::GetFileNameWithoutExtension($exe)
if (Get-Process -Name $procName -ErrorAction SilentlyContinue) {
    Write-Host "$procName is already running; skipping duplicate launch."
    exit 0
}
$logs = Join-Path $home_ 'logs'
New-Item -ItemType Directory -Force $logs | Out-Null
$tag = if ($tests) { '-' + ($tests -join '-') } else { '' }
$log = Join-Path $logs ("leonida6{0}-{1}fps-{2:yyyyMMdd-HHmmss}-p{3}.log" -f $tag, $capText, (Get-Date), $PID)
Set-Location -LiteralPath $home_
Write-Host "Leonida 6 at a $capText fps cap; log: $log"
$p = Start-Process -FilePath $exe -ArgumentList @('run', "`"$title`"", '--execute', '--', '-skipToIIS') `
    -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err"
$null = $p.Handle
$p.WaitForExit()
Get-Content -LiteralPath "$log.err" | Add-Content -LiteralPath $log
Remove-Item -LiteralPath "$log.err"
Write-Host "exit $($p.ExitCode)"
exit $p.ExitCode
