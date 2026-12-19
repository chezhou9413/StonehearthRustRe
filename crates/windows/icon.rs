use std::{env, path::PathBuf, process::Command};

//客户端、服务端和补丁工具共用同一组图标，资源目标文件各自写入构建目录。
pub fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    println!("cargo:rerun-if-changed=../windows/icon.rc");
    println!("cargo:rerun-if-changed=../windows/StonehearthRustRe.ico");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let (mut compiler, resource) = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        let sdk = find_msvc_tools::find_windows_sdk("x86_64").expect("编译程序图标需要 Windows SDK");
        let rc = sdk.path().map(|dir| dir.join("rc.exe")).find(|path| path.is_file())
            .expect("Windows SDK 中缺少 rc.exe");
        let mut cmd = Command::new(rc);
        cmd.args(["/nologo", "/fo"]);
        (cmd, out.join("icon.res"))
    } else {
        let mut cmd = Command::new("x86_64-w64-mingw32-windres");
        cmd.args(["-O", "coff", "-o"]);
        (cmd, out.join("icon.o"))
    };
    let status = compiler.current_dir("../windows").arg(&resource).arg("icon.rc")
        .status().unwrap_or_else(|err| panic!("无法启动图标资源编译器 {compiler:?}，{err}"));
    assert!(status.success(), "图标资源编译失败，{status}");
    println!("cargo:rustc-link-arg-bins={}", resource.display());
}
