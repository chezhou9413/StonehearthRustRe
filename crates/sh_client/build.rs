use naga::valid::{Capabilities, ValidationFlags, Validator};

#[path = "../windows/icon.rs"]
mod icon;

//客户端校验地图标记、居民路线和选中轮廓，场景着色器由引擎校验。
fn main() {
    icon::main();
    for paths in [&["src/renderer/selection.wgsl"][..], &["src/map_marks/marks.wgsl"][..], &["src/map_marks/paths.wgsl"][..]] {
        let source = paths.iter().map(|path| {
            println!("cargo:rerun-if-changed={path}");
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path} 读取失败，{e}"))
        }).collect::<Vec<_>>().join("\n");
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{paths:?}\n{}", e.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&module)
            .unwrap_or_else(|e| panic!("{paths:?}\n{}", e.emit_to_string(&source)));
    }
}
