use naga::valid::{Capabilities, ValidationFlags, Validator};

#[path = "../windows/icon.rs"]
mod icon;

//让场景和后处理着色器在编译客户端时就给出语法和类型错误。
fn main() {
    icon::main();
    for paths in [&["src/shader.wgsl", "src/renderer/optics.wgsl"][..], &["src/renderer/post.wgsl"][..]] {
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
