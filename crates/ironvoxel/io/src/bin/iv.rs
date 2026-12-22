use ironvoxel_io::project::{Action, Game};
use std::path::Path;

//命令行与编辑器调用同一构建器，可在没有图形环境的构建机上导出。
fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let usage = "iv <check|build|export> 工程.ivproject [native|目标三元组] [导出目录]，iv new 新目录 引擎源码目录，iv measure";
    let command = args.next().ok_or(usage)?;
    if command == "measure" { return ironvoxel_io::measure::report(); }
    let input = args.next().ok_or(usage)?;
    if command == "new" {
        let engine = args.next().ok_or(usage)?;
        let path = Game::create(Path::new(&input), Path::new(&engine))?;
        println!("{}", path.display());
        return Ok(());
    }
    let action = match command.as_str() {
        "check" => Action::Check, "build" => Action::Build, "export" => Action::Export,
        _ => return Err(usage.into()),
    };
    let game = Game::open(Path::new(&input))?;
    let target = args.next().unwrap_or_else(|| "native".into());
    let output = args.next();
    println!("{}", game.build(action, &target, output.as_deref().map(Path::new))?.display());
    Ok(())
}
