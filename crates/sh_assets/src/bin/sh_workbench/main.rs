mod catalog;

use sh_assets::{AssetDatabase, AssetPaths, loading::Progress};
use std::{env, fs, io::{BufWriter, Write}, path::PathBuf};

const MARKER: &str = "<!doctype html>\n<!-- StonehearthRustRe sh_workbench -->";

//既支持安装目录里的工具，也支持在项目目录调用独立编译产物。
fn project() -> Result<PathBuf, String> {
    for start in [env::current_dir(), env::current_exe()] {
        let base = start.map_err(|e| e.to_string())?;
        if let Some(dir) = base.ancestors().find(|d| d.join("assets/core/manifest.json").is_file()) {
            return Ok(dir.to_owned());
        }
    }
    Err("未找到 assets/core/manifest.json，请用 --root 选择游戏目录".into())
}

//生成单文件离线工具。包内字符串只作为 JSON 数据写入，不能关闭脚本标签。
fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let (mut root, mut html) = (None, None);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--root") => root = Some(PathBuf::from(args.next().ok_or("--root 后需要游戏目录")?)),
            Some("--output") => html = Some(PathBuf::from(args.next().ok_or("--output 后需要 .html 文件路径")?)),
            Some("--help" | "-h") => {
                println!("sh_workbench.exe [--root 游戏目录] [--output 工作台.html]");
                return Ok(());
            }
            _ => return Err(format!("无法识别参数 {}", arg.to_string_lossy())),
        }
    }
    let root = match root { Some(path) => path, None => project()? };
    let paths = AssetPaths::resolve(root, None).map_err(|e| e.to_string())?;
    let output = html.unwrap_or_else(|| paths.root.join("ModSDK/数据工作台.html"));
    if output.extension().is_none_or(|s| s != "html") { return Err("输出文件应使用 .html 后缀".into()); }
    if output.exists() {
        use std::io::Read;
        let mut start = vec![0; MARKER.len()];
        let mut file = fs::File::open(&output).map_err(|e| format!("读取 {} 失败，{e}", output.display()))?;
        if file.read_exact(&mut start).is_err() || start != MARKER.as_bytes() {
            return Err(format!("{} 不是本工具生成的页面，请更换输出文件名", output.display()));
        }
    }
    let mut report = |_: u8, line: &str| println!("{line}");
    let (vfs, registry) = AssetDatabase::offline_definitions(&paths, "zh-CN", &mut Progress::new(&mut report))
        .map_err(|e| e.to_string())?;
    let data = catalog::collect(&registry, &vfs);
    let json = serde_json::to_string(&data).map_err(|e| format!("编码定义目录失败，{e}"))?.replace('<', "\\u003c");
    let file = fs::File::create(&output).map_err(|e| format!("创建 {} 失败，{e}", output.display()))?;
    let mut out = BufWriter::new(file);
    let parts = [
        MARKER, include_str!("index.html"), "<style>", include_str!("style.css"), "</style>",
        "<script type=\"application/json\" id=\"catalog\">", &json, "</script><script>",
        include_str!("fields.js"), include_str!("export.js"), include_str!("editor.js"), "</script></body></html>"
    ];
    for part in parts {
        out.write_all(part.as_bytes()).map_err(|e| format!("写入 {} 失败，{e}", output.display()))?;
    }
    out.flush().map_err(|e| e.to_string())?;
    println!("已收录 {} 个定义，{} 条诊断。请在浏览器中打开 {}", data.entries.len(), data.errors.len(), output.display());
    Ok(())
}

//失败时返回非零状态，双击启动也能从控制台看到具体路径。
fn main() {
    if let Err(reason) = run() {
        eprintln!("导出工作台失败，{reason}");
        std::process::exit(1);
    }
}
