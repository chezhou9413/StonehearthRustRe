use sh_assets::i18n as lang;
use std::collections::HashMap;
use std::sync::Arc;

use sh_assets::AssetDatabase;
use sh_assets::vanilla::recipes::work::{Action, effect_uri};

use super::CitizenRigKind;

//相同工作动作只加载一次。配方索引与工单使用同一份目录。
pub(crate) struct Actions {
    pub entries: Vec<Arc<Action>>,
    recipes: Vec<Option<usize>>,
}

impl Actions {
    //普通施工锤和地术师已有专用骨架及粒子轨道。
    pub(crate) fn load(assets: &AssetDatabase) -> Self {
        let mut entries = Vec::new();
        let mut cache = HashMap::new();
        let recipes = assets.vanilla.recipes.recipes.iter().map(|r| {
            let name = r.work_effect.as_str();
            if matches!(name, "" | "work" | "work_geomancer") { return None; }
            *cache.entry(name).or_insert_with(|| {
                let uri = effect_uri(name);
                let action = match Action::load(assets, &uri) {
                    Ok(action) => action?,
                    Err(e) => {
                        log::warn!("{}", lang::trf("client.model_cache.workshop_actions_loading_failed_because", &[format_args!("{name}"), format_args!("{e}")]));
                        return None;
                    }
                };
                let index = entries.len();
                entries.push(Arc::new(action));
                Some(index)
            })
        }).collect();
        Self { entries, recipes }
    }

    //只有共用人形骨架的居民才使用这组剪辑。
    pub(crate) fn index(&self, recipe: Option<usize>, rig: CitizenRigKind) -> Option<usize> {
        if !matches!(rig, CitizenRigKind::HumanMale | CitizenRigKind::HumanFemale) { return None; }
        self.recipes[recipe?]
    }

    //预加载与绘制使用同一组道具。
    pub(crate) fn get(&self, recipe: Option<usize>, rig: CitizenRigKind) -> Option<&Arc<Action>> {
        Some(&self.entries[self.index(recipe, rig)?])
    }
}
