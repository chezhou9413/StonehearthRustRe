use serde::{Deserialize, Serialize};
use sh_assets::defs::{CatalogKeys, CropCatalog, ResourceCatalog};
use sh_assets::mod_manager::ModVersion;

//联机双方必须使用同一套玩法，单机存档仍单独保存数字句柄对应的目录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCatalog {
    catalog: CatalogKeys,
    mods: Vec<ModVersion>,
    definition_stamp: u64,
}

impl SessionCatalog {
    //只在加入游戏或重载时取得当前的包顺序和定义摘要。
    pub fn capture(resources: &ResourceCatalog, crops: &CropCatalog) -> Self {
        Self {
            catalog: CatalogKeys::capture(resources, crops),
            mods: resources.active_mods.clone(),
            definition_stamp: resources.definition_stamp,
        }
    }

    //先定位模组或物品差异，再检查同版本下的实际玩法定义。
    pub fn check(&self, resources: &ResourceCatalog, crops: &CropCatalog) -> Result<(), String> {
        if self.mods != resources.active_mods {
            return Err("启用的模组、版本或加载顺序不同".into());
        }
        self.catalog.check(resources, crops)?;
        if self.definition_stamp != resources.definition_stamp {
            return Err("核心玩法或定义脚本的结果不同，请检查本机数据和补丁".into());
        }
        Ok(())
    }
}
