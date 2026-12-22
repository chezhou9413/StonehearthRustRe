//工程和独立场景共用同一个可视化编辑器。
fn main() -> Result<(), String> {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from)
        .unwrap_or_else(|| "world.ivworld".into());
    ironvoxel_editor::studio::open(&path)
}
