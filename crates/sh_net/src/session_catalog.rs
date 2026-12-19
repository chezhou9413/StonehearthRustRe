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
            let index = self.mods.iter().zip(&resources.active_mods).take_while(|(a, b)| a == b).count();
            let entry = |mods: &[ModVersion]| mods.get(index)
                .map_or_else(|| "无".to_owned(), |m| format!("{} v{}", m.namespace, m.version));
            return Err(format!(
                "第 {} 个模组不一致，房主为 {}，客机为 {}。请核对启用列表、版本和加载顺序。",
                index + 1, entry(&resources.active_mods), entry(&self.mods)
            ));
        }
        self.catalog.check(resources, crops)?;
        if self.definition_stamp != resources.definition_stamp {
            log::warn!("联机玩法数据校验值不同，房主 {:016x}，客机 {:016x}", resources.definition_stamp, self.definition_stamp);
            return Err("玩法数据校验值不同，请确认双方使用同一安装包、模组文件和源码补丁。".into());
        }
        Ok(())
    }
}
