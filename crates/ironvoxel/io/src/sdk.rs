use crate::vfs::valid_relative_path;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

//每个扩展一个目录，组件和资源的短名只在自己的命名空间有效。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    api: u32,
    namespace: String,
    #[serde(default)]
    components: BTreeMap<String, i64>,
    #[serde(default)]
    events: BTreeMap<String, Vec<Instruction>>,
    #[serde(default)]
    assets: BTreeMap<String, String>,
}

//无循环的事件脚本。条件不通过只结束本段，其他扩展继续处理事件。
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Instruction {
    Set { key: String, value: i64 },
    Add { key: String, value: i64 },
    Input { key: String, factor: i64 },
    Require { key: String, min: i64 },
    Limit { key: String, max: i64 },
    Floor { key: String, min: i64 },
}

//扩展数据和普通组件一起存档、休眠和跨图迁移。
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Fields(pub BTreeMap<String, i64>);

//只在加载时读清单、编译事件和读取资源，事件不能访问任意文件或执行宿主命令。
#[derive(Default)]
pub struct Registry {
    defaults: BTreeMap<String, i64>,
    scripts: BTreeMap<String, Vec<Vec<Instruction>>>,
    assets: BTreeMap<String, Vec<u8>>,
}

//扩展名、事件名和短键遵循同一套标识规则。
fn identifier(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

impl Registry {
    //按目录名固定加载顺序，任意包错误都会终止整轮装载。
    pub fn load(root: &Path) -> Result<Self, String> {
        let mut registry = Self::default();
        if !root.try_exists().map_err(|e| e.to_string())? { return Ok(registry); }
        let mut dirs = fs::read_dir(root).map_err(|e| e.to_string())?
            .map(|e| e.map(|entry| entry.path())).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        dirs.sort();
        for dir in dirs {
            if !dir.is_dir() { continue; }
            registry.mount(&dir).map_err(|e| format!("{} · {e}", dir.display()))?;
        }
        Ok(registry)
    }

    //把局部字段解析为持久键，不接受跨包覆写。
    fn mount(&mut self, dir: &Path) -> Result<(), String> {
        let bytes = fs::read(dir.join("mod.json")).map_err(|e| format!("mod.json {e}"))?;
        let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let ns = manifest.namespace;
        if manifest.api != 1 || !identifier(&ns) || dir.file_name().and_then(|s| s.to_str()) != Some(&ns) {
            return Err("接口等级或命名空间与目录不符".into());
        }
        for (name, initial) in manifest.components {
            if !identifier(&name) { return Err(format!("组件名无效 {name}")); }
            self.defaults.insert(format!("{ns}:{name}"), initial);
        }
        for (event, mut code) in manifest.events {
            if !identifier(&event) { return Err(format!("事件名无效 {event}")); }
            for inst in &mut code {
                let key = match inst {
                    Instruction::Set { key, .. } | Instruction::Add { key, .. } | Instruction::Limit { key, .. }
                    | Instruction::Floor { key, .. }
                    | Instruction::Require { key, .. } | Instruction::Input { key, .. } => key,
                };
                *key = format!("{ns}:{key}");
                if !self.defaults.contains_key(key) { return Err(format!("未声明的组件 {key}")); }
            }
            self.scripts.entry(event).or_default().push(code);
        }
        let base = dir.canonicalize().map_err(|e| e.to_string())?;
        for (name, path) in manifest.assets {
            if !identifier(&name) || !valid_relative_path(&path) { return Err(format!("无效的资源 {name} {path}")); }
            let real = dir.join(&path).canonicalize().map_err(|e| format!("{path} {e}"))?;
            if !real.starts_with(&base) { return Err(format!("资源越出扩展目录 {path}")); }
            let data = fs::read(real).map_err(|e| format!("{path} {e}"))?;
            self.assets.insert(format!("{ns}:{name}"), data);
        }
        Ok(())
    }

    //新实体先初始化默认值，再接收出生事件。
    pub fn spawn(&self) -> Fields {
        let mut fields = Fields(self.defaults.clone());
        self.emit(&mut fields, "spawn", 0);
        fields
    }

    //热加载后只补充尚未出现的字段，重载时不会重置已完成的进度。
    pub fn reconcile(&self, fields: &mut Fields) {
        for (key, &value) in &self.defaults {
            if !fields.0.contains_key(key) { fields.0.insert(key.clone(), value); }
        }
    }

    //整数运算使用饱和边界，保证发布和开发构建中相同。
    pub fn emit(&self, fields: &mut Fields, event: &str, input: i64) {
        let Some(scripts) = self.scripts.get(event) else { return };
        self.reconcile(fields);
        for code in scripts {
            for op in code {
                match op {
                    Instruction::Set { key, value } => *fields.0.get_mut(key).unwrap() = *value,
                    Instruction::Add { key, value } => *fields.0.get_mut(key).unwrap() = fields.0[key].saturating_add(*value),
                    Instruction::Input { key, factor } => {
                        *fields.0.get_mut(key).unwrap() = fields.0[key].saturating_add(input.saturating_mul(*factor));
                    }
                    Instruction::Limit { key, max } => *fields.0.get_mut(key).unwrap() = fields.0[key].min(*max),
                    Instruction::Floor { key, min } => *fields.0.get_mut(key).unwrap() = fields.0[key].max(*min),
                    Instruction::Require { key, min } if fields.0[key] < *min => break,
                    Instruction::Require { .. } => {}
                }
            }
        }
    }

    //按命名空间查看二进制资源，解码由使用资源的系统处理。
    pub fn asset(&self, key: &str) -> Option<&[u8]> { self.assets.get(key).map(Vec::as_slice) }

    //资源浏览器只读取名称和大小。
    pub fn assets(&self) -> impl Iterator<Item = (&str, usize)> {
        self.assets.iter().map(|(key, value)| (key.as_str(), value.len()))
    }

    //事件浏览器列出成功编译的入口。
    pub fn events(&self) -> impl Iterator<Item = &str> { self.scripts.keys().map(String::as_str) }
}
