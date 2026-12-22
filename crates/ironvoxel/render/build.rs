use naga::valid::{Capabilities, ValidationFlags, Validator};

//编译引擎时校验主场景、后处理和独立视口着色器。
fn main() {
    for paths in [&["src/shader.wgsl", "src/optics.wgsl"][..], &["src/post.wgsl"][..], &["src/viewport.wgsl"][..]] {
        let source = paths
            .iter()
            .map(|path| {
                println!("cargo:rerun-if-changed={path}");
                std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path} 读取失败，{e}"))
            })
            .collect::<Vec<_>>()
            .join("\n");
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{paths:?}\n{}", e.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{paths:?}\n{}", e.emit_to_string(&source)));
    }
}
