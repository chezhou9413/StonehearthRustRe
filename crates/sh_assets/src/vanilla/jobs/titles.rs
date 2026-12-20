use crate::i18n as lang;
use serde_json::Value;

use super::VanillaJobDef;
use crate::error::{AssetError, Result};
use crate::i18n::t;
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//职业称号与升级公告共用居民定义。保留翻译键，切换语言后可以直接查询新文本。
#[derive(Debug, Clone)]
pub struct JobText {
    ranks: [String; 3],
    promotion: String,
    level_up: String,
    pub perk_description: String,
    pub perk_icon: String,
}

//加载时展开翻译标识，职业包直接填写的文字保留原样。
pub(super) fn text_key(raw: &str) -> String {
    if let Some(key) = raw.strip_prefix("i18n(").and_then(|s| s.strip_suffix(')')) {
        key.replace(':', ".")
    } else {
        raw.strip_prefix('@').unwrap_or(raw).to_owned()
    }
}

impl JobText {
    //从居民职业组件提取通用称号和升级时展示的奖励。
    pub(crate) fn read(vfs: &ModVfs, registry: &ModRegistry, human: &Value) -> Result<Self> {
        let job = &human["components"]["stonehearth:job"];
        let field = |path: &str| job.pointer(path).and_then(Value::as_str).filter(|s| !s.is_empty())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_definition_occupation_stonehearth_job", &[format_args!("{path}")])));
        let perk_icon = registry.resolve_uri(field("/level_up_data/level_up_perk_icon")?,
            "stonehearth/mixins/base_human/base_human.json")?;
        if !vfs.contains_file(&perk_icon) {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.unable_find_upgrade_incentive_icon", &[format_args!("{perk_icon}")])));
        }
        Ok(Self {
            ranks: [text_key(field("/starting_level_title")?), text_key(field("/mid_level_title")?),
                text_key(field("/max_level_title")?)],
            promotion: text_key(field("/default_promote_announcement")?),
            level_up: text_key(field("/default_level_announcement")?),
            perk_description: text_key(field("/level_up_data/level_up_perk_description")?),
            perk_icon,
        })
    }

    //专属称号优先，其他职业按当前职业等级划分三个阶段。
    pub fn title(&self, job: &VanillaJobDef, level: u8) -> String {
        let key = match job.level_titles.get(level as usize).and_then(Option::as_ref) {
            Some(title) => title,
            None if job.no_levels => return t(&job.name_key),
            None => &self.ranks[match level { 0..=2 => 0, 3..=4 => 1, _ => 2 }],
        };
        let title = t(key);
        if !title.contains("[str(") { return title; }
        let number = level.to_string();
        title.replace("[str(self.stonehearth:job.curr_job_level)]", &number)
            .replace("[str(i18n_data.level_number)]", &number)
            .replace("[str(self.stonehearth:job.curr_job_name)]", &t(&job.name_key))
    }

    //公告保留事件发生时的姓名、职业和等级，后续换职不影响旧公告。
    pub fn announcement(&self, job: &VanillaJobDef, name: &str, level: u8, promotion: bool) -> String {
        t(if promotion { &self.promotion } else { &self.level_up })
            .replace("[str(i18n_data.level_number)]", &level.to_string())
            .replace("[str(i18n_data.job_name)]", &t(&job.name_key))
            .replace("[name(i18n_data.entity)]", name)
    }
}
