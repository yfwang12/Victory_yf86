[CmdletBinding()]
param(
    [string] $RuntimeDir = (Join-Path $PSScriptRoot '..\sm86-5090'),
    [string] $GameExe = $env:VI_GAME_EXE,
    [string] $Program,
    [string] $State,
    [string] $CacheDir,
    [string] $DataDir,
    [ValidateRange(0,600)] [int] $StartupSeconds = 180,
    [switch] $Check
)
$ErrorActionPreference = 'Stop'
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
if ($Check) {
    Write-Output "Profile: $profileDir", "Session logs: $logDir", "Cache: $CacheDir", "Saves: $DataDir", "Save backups: $backupDir"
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
$launch = @('play',$GameExe,'--res','4k','--dlss','quality','--fps','60','--no-framegen-ready',
    '--set','VICTORY_HOST_WAVE=32','--set','VICTORY_FULLSCREEN=1','--set','VICTORY_PREWARM_USED_JOBS=6',
    '--set',"VICTORY_STARTUP_PSO_SECONDS=$StartupSeconds")
& $exe @launch
exit $LASTEXITCODE
