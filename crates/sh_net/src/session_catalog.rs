use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use sh_assets::defs::{CatalogKeys, CropCatalog, ResourceCatalog};
use sh_assets::mod_manager::ModVersion;

//联机双方必须使用同一套玩法，单机存档仍单独保存数字句柄对应的目录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCatalog {
    //保留旧握手的解析能力，使旧端能收到明确的协议版本错误。
    #[serde(default)]
    engine: String,
    catalog: CatalogKeys,
    mods: Vec<ModVersion>,
    definition_stamp: u64,
}

impl SessionCatalog {
    //只在加入游戏或重载时取得当前的包顺序和定义摘要。
    pub fn capture(resources: &ResourceCatalog, crops: &CropCatalog) -> Self {
        Self {
            engine: ironvoxel::VERSION.to_owned(),
            catalog: CatalogKeys::capture(resources, crops),
            mods: resources.active_mods.clone(),
            definition_stamp: resources.definition_stamp,
        }
    }

    //先定位模组或物品差异，再检查同版本下的实际玩法定义。
    pub fn check(&self, resources: &ResourceCatalog, crops: &CropCatalog) -> Result<(), String> {
        if self.engine != ironvoxel::VERSION {
            return Err(lang::trf("net.session_catalog.engine", &[format_args!("{}", ironvoxel::VERSION),
                format_args!("{}", self.engine)]));
        }
        if self.mods != resources.active_mods {
            let index = self.mods.iter().zip(&resources.active_mods).take_while(|(a, b)| a == b).count();
            let entry = |mods: &[ModVersion]| mods.get(index)
                .map_or_else(|| lang::tr("net.session_catalog.none").to_owned(), |m| format!("{} v{}", m.namespace, m.version));
            return Err(lang::trf("net.session_catalog.i_don_t_think_so", &[format_args!("{}", index + 1),
                    format_args!("{}", entry(&resources.active_mods)),
                    format_args!("{}", entry(&self.mods))]));
        }
        self.catalog.check(resources, crops)?;
        if self.definition_stamp != resources.definition_stamp {
            log::warn!("{}", lang::trf("net.session_catalog.online_playbook_data_validation_different", &[format_args!("{:016x}", resources.definition_stamp),
                        format_args!("{:016x}", self.definition_stamp)]));
            return Err(format!("{}（{:016x} / {:016x}）", lang::tr("net.session_catalog.different_validation_values_playbook_data"),
                self.definition_stamp, resources.definition_stamp));
        }
        Ok(())
    }
}
