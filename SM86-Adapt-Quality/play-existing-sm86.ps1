[CmdletBinding()]
param(
    [string] $RuntimeDir,
    [string] $GameExe = $env:VI_GAME_EXE,
    [string] $Program,
    [string] $State,
    [string] $CacheDir,
    [string] $DataDir,
    [ValidateSet('4k','1440','1080to1440')] [string] $Res = '4k',
    [ValidateSet('off','dlaa','quality','balanced','performance')] [string] $Dlss = 'quality',
    [ValidateRange(0,600)] [int] $StartupSeconds = 180,
    [switch] $IndoorReflections,
    [switch] $LimitResolvedReflections,
    [switch] $SyncMaterialDepth,
    [switch] $V3Adapt,
    [string] $WriteSites,
    [switch] $NoWriteSites,
    [switch] $Check
)
$ErrorActionPreference = 'Stop'
if (!$RuntimeDir) { $RuntimeDir = Join-Path $PSScriptRoot '..\sm86-5090' }
if (!$State) { $State = $PSScriptRoot }
if (!$Program) { $Program = Join-Path $PSScriptRoot 'victory-sm86-adapt.exe' }
if (!$PSBoundParameters.ContainsKey('Program') -and !(Test-Path -LiteralPath $Program -PathType Leaf)) {
    $Program = Join-Path $PSScriptRoot '..\target\release\victory.exe'
}
if (!$GameExe) {
    if ($env:VICTORY_GAME_DIR) { $GameExe = Join-Path $env:VICTORY_GAME_DIR 'game_scarlett_master.exe' }
    else {
        throw 'Pass -GameExe or set VI_GAME_EXE to the installed title executable.'
    }
}
$game = (Get-Item -LiteralPath $GameExe).DirectoryName
$exe = (Get-Item -LiteralPath $Program).FullName
$profileSource = Join-Path $RuntimeDir 'Frametime\Stable64V8M'
$settingsSource = Join-Path $profileSource 'victory-settings.txt'
$streamline = Join-Path $RuntimeDir 'Streamline'
if (!$DataDir) { $DataDir = Join-Path $RuntimeDir 'Saves' }
foreach ($file in @($settingsSource,(Join-Path $game 'shaders.rpf'),(Join-Path $streamline 'sl.common.dll'))) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing $file" }
}
if (!(Test-Path -LiteralPath $DataDir -PathType Container)) { throw "Missing save directory $DataDir" }
$profileDir = Join-Path $State 'profile'
$logDir = Join-Path $profileDir 'logs'
if (!$CacheDir) { $CacheDir = Join-Path $State 'cache' }
$backupDir = Join-Path $State 'save-backups'

$extraSettings = @()
if ($IndoorReflections) {
    # Single-bounce indoor ambient adaptation with alpha reflection stand-in and
    # texture retention during upload to avoid grey/refresh popping.
    $extraSettings += @(
        '--set','VICTORY_AMBIENT_ONCE=1',
        '--set','VICTORY_AMBIENT_SPECULAR=0.7,1',
        '--set','VICTORY_AMBIENT_SPECULAR_ALPHA=1',
        '--set','VICTORY_KEEP_SHOWN=1'
    )
}
if ($LimitResolvedReflections) {
    $extraSettings += @('--set','VICTORY_SCREEN_REFLECTION_CAP=2')
}
if ($SyncMaterialDepth) {
    $extraSettings += @('--set','VICTORY_INLINE_MATERIAL_DEPTH=1')
}
if ($V3Adapt) {
    # Wave-22 Indoor-V3 tuning: clear stale tiled specular/GI UAVs before indirect
    # dispatches, unlocked fault/beside-guard fast paths, static sampler replay,
    # compact light grid, wider submission coalescing (16 parts / 96 lists), and
    # bounded 4 ms texture staging. Audio DSP (chad.dll) partitioned FFT convolution
    # is active by default (override with VICTORY_DSP_MODE=off/passthrough).
    $extraSettings += @(
        '--set','VICTORY_CLEAR_STALE_SPECULAR=1',
        '--set','VICTORY_FAULT_UNLOCKED=1',
        '--set','VICTORY_COPY_BESIDE=1',
        '--set','VICTORY_STORE_BESIDE=1',
        '--set','VICTORY_STATIC_SAMPLER_REPLAY=1',
        '--set','VICTORY_COMPACT_LIGHT_GRID=1',
        '--set','VICTORY_JOIN_PARTS=16',
        '--set','VICTORY_JOIN_LISTS=96',
        '--set','VICTORY_SYNC_BUDGET_MS=0',
        '--set','VICTORY_TEXTURE_STAGE_MS=4'
    )
    if (!$NoWriteSites) {
        if (!$WriteSites) { $WriteSites = Join-Path $CacheDir 'write-sites.txt' }
        $extraSettings += @('--set',"VICTORY_WRITE_SITES=$WriteSites")
    }
} elseif ($WriteSites) {
    $extraSettings += @('--set',"VICTORY_WRITE_SITES=$WriteSites")
}

if ($Check) {
    Write-Output "Program: $exe", "Resolution: $Res (DLSS: $Dlss)", "Profile: $profileDir", "Session logs: $logDir", "Cache: $CacheDir", "Saves: $DataDir", "Save backups: $backupDir"
    if ($extraSettings.Count) { Write-Output ('Extra settings: ' + ($extraSettings -join ' ')) }
    return
}
$env:VICTORY_CACHE_DIR = $CacheDir
$env:VICTORY_PROFILE_DIR = $profileDir
$env:VICTORY_DATA_DIR = (Get-Item -LiteralPath $DataDir).FullName
$env:VICTORY_GAME_DIR = $game
$env:VICTORY_STREAMLINE_DIR = $streamline
$pipes = Join-Path $env:VICTORY_CACHE_DIR 'pipelines'
[IO.Directory]::CreateDirectory($pipes) | Out-Null
[IO.Directory]::CreateDirectory($env:VICTORY_PROFILE_DIR) | Out-Null
[IO.Directory]::CreateDirectory($logDir) | Out-Null
foreach ($file in @('known-shaders.bin','known-pipelines.bin','early-pipelines.txt','sampler-kinds.txt','slow-pipelines.txt','host-pipelines.bin')) {
    $src = Join-Path $RuntimeDir "Cache\pipelines\$file"
    $dst = Join-Path $pipes $file
    if ((Test-Path -LiteralPath $src -PathType Leaf) -and !(Test-Path -LiteralPath $dst)) {
        $tmp = "$dst.$([guid]::NewGuid()).tmp"
        try {
            [IO.File]::Copy($src,$tmp)
            try { [IO.File]::Move($tmp,$dst) } catch [IO.IOException] { if (![IO.File]::Exists($dst)) { throw } }
        } finally { if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) } }
    }
}
foreach ($file in @('victory-settings.txt','card-awake.txt')) {
    $src = Join-Path $profileSource $file
    $dst = Join-Path $env:VICTORY_PROFILE_DIR $file
    if ((Test-Path -LiteralPath $src -PathType Leaf) -and !(Test-Path -LiteralPath $dst)) { Copy-Item -LiteralPath $src -Destination $dst }
}
$save = Join-Path $env:VICTORY_DATA_DIR '7952987A\saves'
if (Test-Path -LiteralPath $save -PathType Container) {
    $backups = [IO.Directory]::CreateDirectory($backupDir)
    Copy-Item -LiteralPath $save -Recurse -Destination (Join-Path $backups.FullName ([guid]::NewGuid().ToString('N')))
}
$launch = @('play',$GameExe,'--res',$Res,'--dlss',$Dlss,'--fps','60','--no-framegen-ready',
    '--set','VICTORY_HOST_WAVE=32','--set','VICTORY_FULLSCREEN=1','--set','VICTORY_PREWARM_USED_JOBS=6',
    '--set',"VICTORY_STARTUP_PSO_SECONDS=$StartupSeconds")
& $exe @launch @extraSettings
exit $LASTEXITCODE
