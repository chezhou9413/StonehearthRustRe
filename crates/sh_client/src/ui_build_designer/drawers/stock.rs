use sh_assets::i18n as lang;
use std::collections::HashMap;

use sh_assets::building_template::BlueprintFixture;
use sh_sim::{FixtureSupply, ResourceId};

//缓存当前草图各配件按物品编号与品质聚合后的用量统计。
pub(super) struct DraftStock {
    needs: HashMap<ResourceId, [u32; 5]>,
}

impl DraftStock {
    //按物品编号合并同一配件的不同名称，再按品质累计草图用量。
    pub(super) fn new(assets: &sh_assets::AssetDatabase, fixtures: &[BlueprintFixture]) -> Self {
        let mut needs = HashMap::new();
        for fixture in fixtures {
            //未知配件由造价清单单独提示，此处不计入家具目录库存估算。
            let Some(id) = assets.resources.find(&fixture.uri) else {
                continue;
            };
            let slot = FixtureSupply::quality_slot(fixture.quality);
            let counts = needs.entry(id).or_insert([0; 5]);
            counts[slot] += 1;
        }
        Self { needs }
    }

    //评估指定配件编号与品质的草图需求、可领数量、富余量与再放一件后的总缺口。
    pub(super) fn assess(
        &self,
        supply: &FixtureSupply,
        id: ResourceId,
        quality: Option<u8>,
    ) -> Availability {
        let needs = self.needs.get(&id).copied().unwrap_or([0; 5]);
        let slot = FixtureSupply::quality_slot(quality);
        let avail = supply.for_design(id, &needs);
        let need = needs[slot];
        let have = avail[slot];
        let general_spare = avail[0].saturating_sub(needs[0]);
        let spare = if slot == 0 {
            general_spare
        } else {
            general_spare.min(have.saturating_sub(need))
        };
        //无余量时，多放一件只会增加一个缺口，可能落在不限品质的那一栏。
        let prior: u32 = needs
            .into_iter()
            .zip(avail)
            .map(|(n, count)| n.saturating_sub(count))
            .sum();
        let missing = prior + u32::from(spare == 0);
        Availability {
            need,
            have,
            spare,
            missing,
        }
    }
}

//保存单个配件卡片在当前品质下的草图备料估算结果。
#[derive(Clone, Copy)]
pub(super) struct Availability {
    pub(super) need: u32,
    pub(super) have: u32,
    pub(super) spare: u32,
    pub(super) missing: u32,
}

impl Availability {
    //判断选定品质在该档仍有余量，但再放一件会挤占本草图不限品质需求。
    pub(super) fn displaced(self) -> bool {
        self.spare == 0 && self.have > self.need
    }

    //绘制家具目录卡片悬停时的草图备料估算、可续放数量与普通需求占用提示。
    pub(super) fn tip(self, ui: &mut egui::Ui, quality: Option<u8>) {
        let scope = if FixtureSupply::quality_slot(quality) == 0 {
            lang::tr("ui.build_designer.unlimited_quality")
        } else {
            lang::tr("ui.build_designer.specify_quality")
        };
        ui.separator();
        ui.label(lang::trf("ui.build_designer.sketches_yes_items_accessible_items", &[format_args!("{scope}"), format_args!("{}", self.need), format_args!("{}", self.have)]));
        if self.spare > 0 {
            ui.colored_label(
                egui::Color32::LIGHT_GREEN,
                lang::trf("ui.build_designer.ll_play_again_items", &[format_args!("{}", self.spare)]),
            );
            let occupied = self
                .have
                .saturating_sub(self.need)
                .saturating_sub(self.spare);
            if occupied > 0 {
                ui.weak(lang::trf("ui.build_designer.same_quality_unlimited_quality_needs", &[format_args!("{}", occupied)]));
            }
        } else if self.displaced() {
            ui.weak(lang::tr("ui.build_designer.one_more_ll_crowd_out"));
        } else {
            ui.weak(lang::tr("ui.build_designer.surplus_time_one_more_need"));
        }
        if self.missing > 0 {
            ui.colored_label(
                super::PAPER_GOLD,
                lang::trf("ui.build_designer.after_another_one_parts_all", &[format_args!("{}", self.missing)]),
            );
        }
        ui.weak(lang::tr("ui.build_designer.requirement_retain_specified_quality_constructio"));
    }
}
