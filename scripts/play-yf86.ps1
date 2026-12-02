[CmdletBinding()]
param(
    [Parameter(Mandatory, Position=0)] [string] $Title,
    [string] $Runtime,
    [string] $State = (Join-Path $env:LOCALAPPDATA 'Victory_yf86'),
    [string] $Streamline = $env:VICTORY_STREAMLINE_DIR,
    [ValidateSet('4k','1440','1080to1440')] [string] $Res = '4k',
    [ValidateSet('off','dlaa','quality','balanced','performance')] [string] $Dlss = 'quality',
    [switch] $V3Adapt,
    [switch] $LimitResolvedReflections,
    [string] $WriteSites,
    [switch] $WarmUsed,
    [ValidateRange(1, 32)] [int] $WarmJobs = 4,
    [switch] $CheckOnly
)
$ErrorActionPreference = 'Stop'
if (!$Runtime) { $Runtime = Join-Path $PSScriptRoot '..\target\release\victory.exe' }
$program = (Get-Item -LiteralPath $Runtime -ErrorAction Stop).FullName
$titleFile = Get-Item -LiteralPath $Title -ErrorAction Stop
if ($titleFile.PSIsContainer -or $titleFile.Name -ne 'game_scarlett_master.exe') { throw 'Pass the path to game_scarlett_master.exe.' }
$game = $titleFile.DirectoryName
if (!(Test-Path -LiteralPath (Join-Path $game 'shaders.rpf') -PathType Leaf)) { throw 'Missing shaders.rpf in the title directory.' }
if ($Dlss -ne 'off' -and (!$Streamline -or !(Test-Path -LiteralPath (Join-Path $Streamline 'sl.common.dll') -PathType Leaf))) {
    throw 'Pass -Streamline with the Streamline bin\x64 directory (or use -Dlss off).'
}
$stateRoot = [IO.Path]::GetFullPath($State)
if ($CheckOnly) { Write-Output "Runtime, title, shader archive and Streamline paths verified ($Res, DLSS=$Dlss, V3Adapt=$V3Adapt)."; return }

$env:VICTORY_GAME_DIR = $game
if ($Streamline) { $env:VICTORY_STREAMLINE_DIR = (Get-Item -LiteralPath $Streamline).FullName }
$env:VICTORY_CACHE_DIR = Join-Path $stateRoot 'cache'
$env:VICTORY_PROFILE_DIR = Join-Path $stateRoot 'profile'
$env:VICTORY_DATA_DIR = Join-Path $stateRoot 'data'
[IO.Directory]::CreateDirectory($env:VICTORY_CACHE_DIR) | Out-Null
[IO.Directory]::CreateDirectory($env:VICTORY_PROFILE_DIR) | Out-Null
$save = Join-Path $env:VICTORY_DATA_DIR '7952987A\saves'
if (Test-Path -LiteralPath $save -PathType Container) {
    $backups = [IO.Directory]::CreateDirectory((Join-Path $stateRoot 'backups'))
    Copy-Item -LiteralPath $save -Recurse -Destination (Join-Path $backups.FullName ([Guid]::NewGuid().ToString('N')))
}
$awake = Join-Path $env:VICTORY_PROFILE_DIR 'card-awake.txt'
if (!(Test-Path -LiteralPath $awake)) { [IO.File]::WriteAllText($awake, 'on') }
$settings = @(
    'VICTORY_HOST_WAVE=32', 'VICTORY_FULLSCREEN=1', 'VICTORY_STREAMLINE_PRESENT=1',
    'VICTORY_AMBIENT_ONCE=1', 'VICTORY_REFRESH_BATCH=1', 'VICTORY_FRAME_TIMES=1',
    'VICTORY_PIPELINE_WAIT_MS=32', 'VICTORY_CARD_BUFFERS_MIN_KB=64', 'VICTORY_LOG_CONSOLE=0',
    'VICTORY_RESOURCE_LOG_SAMPLE=1', 'VICTORY_AUDIO_TIMES=1', 'VICTORY_SYNC_BUDGET_MS=8',
    'VICTORY_AUDIO_RESPONSIVE=1', 'VICTORY_CARD_AWAKE=live', 'VICTORY_TEXTURE_ROOM_PERCENT=80'
)
if ($V3Adapt) {
    $settings = @(
        'VICTORY_HOST_WAVE=32', 'VICTORY_FULLSCREEN=1', 'VICTORY_STREAMLINE_PRESENT=1',
        'VICTORY_AMBIENT_ONCE=1', 'VICTORY_AMBIENT_SPECULAR=0.7,1', 'VICTORY_AMBIENT_SPECULAR_ALPHA=1',
        'VICTORY_KEEP_SHOWN=1', 'VICTORY_INLINE_MATERIAL_DEPTH=1', 'VICTORY_CLEAR_STALE_SPECULAR=1',
        'VICTORY_FAULT_UNLOCKED=1', 'VICTORY_COPY_BESIDE=1', 'VICTORY_STORE_BESIDE=1',
        'VICTORY_STATIC_SAMPLER_REPLAY=1', 'VICTORY_COMPACT_LIGHT_GRID=1',
        'VICTORY_JOIN_PARTS=16', 'VICTORY_JOIN_LISTS=96', 'VICTORY_SYNC_BUDGET_MS=0',
        'VICTORY_TEXTURE_STAGE_MS=4', 'VICTORY_REFRESH_BATCH=1', 'VICTORY_FRAME_TIMES=1',
        'VICTORY_PIPELINE_WAIT_MS=32', 'VICTORY_CARD_BUFFERS_MIN_KB=64', 'VICTORY_LOG_CONSOLE=0',
        'VICTORY_RESOURCE_LOG_SAMPLE=1', 'VICTORY_AUDIO_TIMES=1', 'VICTORY_AUDIO_RESPONSIVE=1',
        'VICTORY_CARD_AWAKE=live', 'VICTORY_TEXTURE_ROOM_PERCENT=80'
    )
    if (!$WriteSites) { $WriteSites = Join-Path $env:VICTORY_CACHE_DIR 'write-sites.txt' }
    $settings += "VICTORY_WRITE_SITES=$WriteSites"
} elseif ($WriteSites) {
    $settings += "VICTORY_WRITE_SITES=$WriteSites"
}
if ($LimitResolvedReflections) {
    $settings += 'VICTORY_SCREEN_REFLECTION_CAP=2'
}
$launch = @('play', $titleFile.FullName, '--res', $Res, '--dlss', $Dlss, '--fps', '60', '--no-framegen-ready')
foreach ($setting in $settings) { $launch += @('--set', $setting) }
if ($WarmUsed) {
    $launch += @('--set', "VICTORY_PREWARM_USED_JOBS=$WarmJobs")
}
& $program @launch
exit $LASTEXITCODE
