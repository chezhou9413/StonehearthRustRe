#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$hostTriple = rustc --print host-tuple
if ($LASTEXITCODE -ne 0) { throw '无法读取 Rust 本机目标' }
$cache = if ($IsWindows) { $env:LOCALAPPDATA } else { Join-Path $HOME '.cache' }
$target = Join-Path $cache 'StonehearthRustRe/target'
$env:CARGO_TARGET_DIR = $target
cargo build --manifest-path "$root/crates/ironvoxel/Cargo.toml" --locked --release --target $hostTriple --bin ironvoxel-editor
if ($LASTEXITCODE -ne 0) { throw '无法编译 IronVoxel 编辑器' }
$editor = if ($IsWindows) { 'ironvoxel-editor.exe' } else { 'ironvoxel-editor' }
& "$target/$hostTriple/release/$editor" "$root/StonehearthRustRe.ivproject"
if ($LASTEXITCODE -ne 0) { throw '编辑器退出异常' }
