#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $env:LOCALAPPDATA 'StonehearthRustRe\target'
$triple = rustc --print host-tuple
if ($LASTEXITCODE -ne 0 -or $triple -notlike 'x86_64-pc-windows-*') {
    throw '请使用 Windows x64 Rust 工具链'
}

#引擎与编辑器独立构建，游戏和模组工具通过锁文件复用同一版本。
foreach ($manifest in '../IronVoxel/Cargo.toml', 'Cargo.toml', 'ModSDK/Cargo.toml') {
    cargo build --workspace --locked --release --target $triple --target-dir $target --manifest-path (Join-Path $root $manifest)
    if ($LASTEXITCODE -ne 0) { throw "编译失败 $manifest" }
}

$release = Join-Path $target "$triple/release"
$files = [ordered]@{
    'sh_core.dll'   = 'assets/core/bin/sh_core.dll'
    'sh_gunner.dll' = 'ModSDK/gunner/bin/sh_gunner.dll'
    'sh_inspector.dll' = 'ModSDK/sh_inspector/bin/sh_inspector.dll'
    'api13_probe.dll' = 'ModSDK/api13_probe/bin/api13_probe.dll'
    'sh_caves.dll' = 'ModSDK/sh_caves/bin/sh_caves.dll'
    'sh_dragon_call.dll' = 'ModSDK/sh_dragon_call/bin/sh_dragon_call.dll'
    'sh_banter.dll' = 'ModSDK/sh_banter/bin/sh_banter.dll'
    'sh_workbench.exe' = 'ModSDK/tools/sh_workbench.exe'
    'sh_patch.exe'  = 'ModSDK/tools/sh_patch.exe'
    'sh_server.exe' = 'sh_server.exe'
    'sh_client.exe' = 'StonehearthRustRe.exe'
}
foreach ($entry in $files.GetEnumerator()) {
    $dest = Join-Path $root $entry.Value
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
    Copy-Item -LiteralPath (Join-Path $release $entry.Key) -Destination $dest -Force
    Write-Host "已生成 $($entry.Value)"
}
