use naga::valid::{Capabilities, ValidationFlags, Validator};

#[path = "../windows/icon.rs"]
mod icon;

//编译客户端时校验场景、后处理和地图标记着色器。
fn main() {
    icon::main();
    for paths in [&["src/shader.wgsl", "src/renderer/optics.wgsl"][..],
        &["src/renderer/post.wgsl"][..], &["src/map_marks/marks.wgsl"][..]] {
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
