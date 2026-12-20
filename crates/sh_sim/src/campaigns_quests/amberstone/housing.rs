use sh_assets::i18n::{self as lang, ExpectText as _};
use crate::PlacedFurniture;
use super::{BulletinKind, GameWorld, State, EVT_AMBERSTONE_1, P_BUNNY_ENVOY};

//每座基座独立记录可分配的床位，面板和入住确认共用同一份判定。
pub struct ClanHousing {
    pub pedestal: u32,
    pub pos: glam::Vec3,
    pub beds: Vec<u32>,
    pub unreachable: Vec<(u32, glam::Vec3)>,
    pub has_entry: bool,
    pub required: usize,
    pub appeal: f32,
    pub min_appeal: f32,
    pub radius: i32,
}

impl ClanHousing {
    //床位和环境必须在同一处达标。
    pub fn ready(&self) -> bool {
        self.beds.len() >= self.required && self.appeal >= self.min_appeal
    }
}

impl GameWorld {
    //已打包、准备拆除或正在搬迁的设施不能用于接待新居民。
    fn clan_fixture_in_place(&self, f: &PlacedFurniture) -> bool {
        f.built && !f.should_restock && !self.dismantling_fixture(f)
            && !self.fixture_relocating(f.id)
    }

    //只有从迁入点走得到的空床才计入，记录其余空床供玩家定位。
    pub fn amberstone_housing_at(&self, base: &PlacedFurniture) -> Option<ClanHousing> {
        let h = &self.resources.vanilla.as_ref()?.amberstone.housing;
        if base.uri != h.pedestal || !self.clan_fixture_in_place(base) { return None; }
        let entry = self.arrival_ground(base.owner).map(|(_, _, region)| region);
        let mut beds = Vec::new();
        let mut unreachable = Vec::new();
        for bed in self.furniture.iter().filter(|f| {
            f.owner == base.owner && f.is_bed && !f.for_travelers && !f.priority_care && f.owner_citizen.is_none()
                && f.occupant_citizen.is_none() && f.reserved_by.is_none()
                && (f.cell - base.cell).abs().max_element() <= h.radius
                && self.clan_fixture_in_place(f) && !self.traveler_has_bed(f.id)
        }) {
            if entry.is_some_and(|region| self.installation_stands(bed).into_iter()
                .any(|p| self.topology.region_of(p) == region)) {
                beds.push(bed.id);
            } else {
                unreachable.push((bed.id, bed.pos));
            }
        }
        Some(ClanHousing {
            pedestal: base.id, pos: base.pos, beds, unreachable, has_entry: entry.is_some(), required: h.residents.len(), radius: h.radius,
            appeal: crate::survival::local_appeal_score(self, base.pos), min_appeal: h.min_appeal,
        })
    }

    //优先选择能立即入住的基座，尚未达标时显示床位最齐、魅力最高的一处。
    pub fn amberstone_housing(&self, owner: u8) -> Option<ClanHousing> {
        self.furniture.iter().filter(|f| f.owner == owner).filter_map(|f| self.amberstone_housing_at(f)).max_by(|a, b| {
            a.ready().cmp(&b.ready())
                .then_with(|| a.beds.len().min(a.required).cmp(&b.beds.len().min(b.required)))
                .then_with(|| a.appeal.total_cmp(&b.appeal))
        })
    }

    //接受邀请时赠送一次基座，后续复查只更新安置进度。
    pub(super) fn offer_housing(&mut self, owner: u8) {
        self.clan_loot(owner, "21_residents_spawn_a");
        let h = &self.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.definition_clan_yet_loaded").amberstone.housing;
        let text = lang::message("sim.campaigns_quests.places_clan_s_gift_base", &[format_args!("{}", h.radius),
                            format_args!("{}", h.residents.len()),
                            format_args!("{}", h.min_appeal)]);
        self.clan_message(owner, BulletinKind::Quest, "i18n(sim.campaigns_quests.amber_stones_want_settle_here)",
            &text, P_BUNNY_ENVOY, None, Vec::new(), Some(self.player_camp(owner).to_array()));
    }

    //基座达标后由代表来信，等待玩家确认。
    pub(super) fn check_clan_housing(&mut self, owner: u8) {
        if self.amberstone_housing(owner).is_some_and(|home| home.ready()) {
            self.begin_clan_dialog(owner, EVT_AMBERSTONE_1, "21_residents_outro_a");
        }
    }

    //来信期间可能有居民占床或搬走设施，确认时重新核对并绑定两位新住户。
    pub(super) fn settle_rabbit_families(&mut self, owner: u8) {
        if self.towns[owner as usize].story.rabbit_residents_settled { return; }
        self.topology.ensure_fresh(&mut self.terrain);
        let Some(home) = self.amberstone_housing(owner).filter(ClanHousing::ready) else {
            self.towns[owner as usize].story.amberstone = State::Housing;
            self.clan_note(owner, "i18n(sim.campaigns_quests.changes_placement_conditions)", "i18n(sim.campaigns_quests.check_base_seat_empty_bed)", P_BUNNY_ENVOY);
            return;
        };
        let names = self.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.definition_clan_yet_loaded").amberstone.housing.residents.clone();
        let mut arrivals = Vec::new();
        for (name, bed) in names.iter().zip(home.beds) {
            let (id, label) = self.spawn_rabbit_clan_ally(owner, name);
            let bed = self.furniture.iter_mut().find(|f| f.id == bed).expect_text("sim.campaigns_quests.bed_should_remain_where_time");
            bed.owner_citizen = Some(id);
            arrivals.push(label);
        }
        self.towns[owner as usize].story.rabbit_residents_settled = true;
        self.refresh_town_caps(owner);
        self.clan_note(owner, "i18n(sim.campaigns_quests.amber_stone_settlement)", &lang::message("sim.campaigns_quests.joined_town_assigned_beds", &[format_args!("{}", arrivals.join("i18n(sim.campaigns_quests.and)"))]), P_BUNNY_ENVOY);
        self.wait_for_clan(owner, 22.0, 28.0);
    }
}
