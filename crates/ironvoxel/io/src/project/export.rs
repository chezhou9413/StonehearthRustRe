use super::Game;
use std::{collections::BTreeSet, fs::{self, File}, io::{self, Write}, path::Path};
use zip::{ZipWriter, write::SimpleFileOptions};

//同一可执行文件在各平台有不同后缀，动态库在 Unix 构建目录还带 lib 前缀。
struct Package {
    zip: ZipWriter<File>,
    names: BTreeSet<String>,
}

impl Package {
    //写入可执行位，确保 Linux 和 macOS 解压后能直接运行。
    fn entry(&mut self, path: &str, executable: bool) -> Result<(), String> {
        if !self.names.insert(path.to_lowercase()) { return Err(format!("重复的导出路径 {path}")); }
        let opt = SimpleFileOptions::default().unix_permissions(if executable { 0o755 } else { 0o644 });
        self.zip.start_file(path, opt).map_err(|e| e.to_string())
    }

    //只导出清单内的资源，不跟随链接或复制本机原生库和缓存。
    fn assets(&mut self, source: &Path, target: &str) -> Result<(), String> {
        let meta = source.symlink_metadata().map_err(|e| format!("{} {e}", source.display()))?;
        if meta.is_symlink() { return Err(format!("资源目录中包含链接 {}", source.display())); }
        if meta.is_dir() {
            let mut files = fs::read_dir(source).map_err(|e| e.to_string())?
                .collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
            files.sort_by_key(|entry| entry.file_name());
            for file in files {
                let name = file.file_name().into_string().map_err(|_| "资源名不是 UTF-8")?;
                if name.starts_with('.') || matches!(name.as_str(), "target" | "saves" | "settings.json" | "asset_paths.json" |
                    "mods_config.json") { continue; }
                self.assets(&file.path(), &format!("{target}/{name}"))?;
            }
        } else if !matches!(source.extension().and_then(|s| s.to_str()), Some("exe" | "dll" | "dylib" | "so" | "pdb")) {
            self.file(source, target, false)?;
        }
        Ok(())
    }

    //流式拷贝，资源包不会整体进入内存。
    fn file(&mut self, source: &Path, target: &str, executable: bool) -> Result<(), String> {
        let mut file = File::open(source).map_err(|e| format!("{} {e}", source.display()))?;
        self.entry(target, executable)?;
        io::copy(&mut file, &mut self.zip).map_err(|e| format!("{target} {e}"))?;
        Ok(())
    }
}

impl Game {
    //最后才提交完整的发行包，禁止把旧目标混入新的压缩包。
    pub(super) fn export(&self, target: &str, release: &Path, destination: &Path) -> Result<std::path::PathBuf, String> {
        let m = &self.manifest;
        fs::create_dir_all(destination).map_err(|e| e.to_string())?;
        let path = destination.join(format!("{}-{}-{target}.zip", m.name, m.version));
        let tmp = path.with_extension(format!("{}.partial", std::process::id()));
        let file = File::create_new(&tmp).map_err(|e| format!("{} {e}", tmp.display()))?;
        let pack = Package { zip: ZipWriter::new(file), names: BTreeSet::new() };
        if let Err(e) = self.populate(pack, target, release) {
            fs::remove_file(&tmp).map_err(|cleanup| format!("{e}，清理导出临时文件失败 {cleanup}"))?;
            return Err(e);
        }
        fs::rename(&tmp, &path).map_err(|e| format!("{} {e}", path.display()))?;
        Ok(path)
    }

    //macOS 的应用入口位于包内，外部共享资源和服务端可以独立更新。
    fn populate(&self, mut pack: Package, target: &str, release: &Path) -> Result<(), String> {
        let m = &self.manifest;
        let mac = target.ends_with("apple-darwin");
        let windows = target.contains("windows");
        let exe = if windows { ".exe" } else { "" };
        let ext = if windows { "dll" } else if mac { "dylib" } else { "so" };
        let prefix = if windows { "" } else { "lib" };
        let folder = &m.name;
        let entry = if mac {
            let bundle = format!("{folder}/{folder}.app/Contents");
            pack.entry(&format!("{bundle}/Info.plist"), false)?;
            let version = m.version.split(['-', '+']).next().unwrap();
            let xml = format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>{folder}</string>
<key>CFBundleExecutable</key><string>{folder}</string>
<key>CFBundleIdentifier</key><string>org.ironvoxel.{}</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
<key>CFBundleVersion</key><string>{version}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>"#, folder.replace('_', "-").to_ascii_lowercase());
            pack.zip.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
            format!("{bundle}/MacOS/{folder}")
        } else { format!("{folder}/{folder}{exe}") };
        pack.file(&release.join(format!("{}{exe}", m.client)), &entry, true)?;
        for name in m.server.iter().chain(&m.tools) {
            let name = format!("{name}{exe}");
            pack.file(&release.join(&name), &format!("{folder}/{name}"), true)?;
        }
        for (lib, dir) in &m.libraries {
            pack.file(&release.join(format!("{prefix}{lib}.{ext}")), &format!("{folder}/{dir}/{lib}.{ext}"), true)?;
        }
        for rel in &m.assets { pack.assets(&self.root.join(rel), &format!("{folder}/{rel}"))?; }
        if let Some(scene) = &m.scene {
            let path = self.root.join(scene);
            if path.try_exists().map_err(|e| e.to_string())? {
                pack.assets(&path, &format!("{folder}/{scene}"))?;
                let regions = path.with_extension("regions");
                if regions.try_exists().map_err(|e| e.to_string())? {
                    let rel = std::path::Path::new(scene).with_extension("regions");
                    pack.assets(&regions, &format!("{folder}/{}", rel.display()))?;
                }
            }
        }
        pack.zip.finish().map_err(|e| e.to_string())?.sync_all().map_err(|e| e.to_string())
    }
}
