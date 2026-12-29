use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Vec3};
use sh_assets::vanilla::{VanillaData, raids::wild::Kind};

use crate::{CampKind, CampaignState, EnemyCamp, GameWorld, VoxelWorld};

impl CampKind {
    //普通袭击用十五格见方的集结地，战役据点沿用各自定义的范围。
    pub(crate) fn site_radius(self, data: &VanillaData) -> u32 {
        match self {
            Self::UndeadCrypt => data.crypt.radius,
            Self::GoblinWolfOutpost => data.tribute.aftermath.outpost.radius,
            Self::GoblinRaidCamp => data.tribute.camp_radius,
            Self::Khan(tier) => data.orc_war.camps[&tier].radius,
            Self::Wild(kind) => data.raid_parties.wild.sites[&kind].radius,
            //已落地的裂隙不保存守军变种，按最大的传送营地留空。
            Self::TitanRift => data.orc_war.titan_sites.iter().map(|s| s.1).max().unwrap(),
            _ => 7,
        }
    }
}

impl EnemyCamp {
    //采用实体布局的营地在放置时固定高度，挖掘后仍能按原位置移除碰撞。
    pub fn has_layout(&self) -> bool {
        matches!(self.kind, CampKind::UndeadCrypt | CampKind::GoblinWolfOutpost | CampKind::Ruin(_)
            | CampKind::Wild(Kind::Thieves | Kind::Raiders | Kind::Scouts))
    }

    //索敌先按整座营地的范围筛选，再检查各个构件。
    pub(crate) fn layout_radius(&self, data: &VanillaData) -> f32 {
        (match self.kind {
            CampKind::Ruin(color) => self.ruin_piece(data, color).bounds.iter()
                .map(|&(lo, hi)| lo.abs().max(hi.abs()).max_element() as u32).max().unwrap_or(1),
            kind => kind.site_radius(data),
        }) as f32
    }

    //烛台在墓室倒塌后熄灭，不单独作为攻击目标或视线遮挡。
    pub fn is_decoration(&self, data: &VanillaData, part: usize) -> bool {
        self.kind == CampKind::UndeadCrypt && data.crypt.parts[part].candle
    }

    //鼠标拾取、服务端验令和清剿都跳过已拆除的构件与纯装饰。
    pub fn attackable_piece(&self, data: &VanillaData, part: usize) -> bool {
        !self.peaceful_truce && self.props.get(part).is_some_and(|p| p.hp > 0.0) && !self.is_decoration(data, part)
    }

    //同一座营地中也可能混有未定义碰撞盒的火塘等构件。
    pub fn has_piece_bounds(&self, data: &VanillaData, part: usize) -> bool {
        self.has_layout() && self.piece_boxes(data, part).next().is_some()
    }

    //模型、碰撞和拆除共用选址时核对过的布局原点。
    pub(crate) fn install_layout(&self, terrain: &mut VoxelWorld, data: &VanillaData) {
        self.sync_layout(terrain, data, None, true);
    }

    //遗迹的角度在放置时确定，读档沿用同一组碰撞盒。
    fn ruin_piece<'a>(&self, data: &'a VanillaData, color: [u8; 3]) -> &'a sh_assets::vanilla::goblin_tribute::Piece {
        let turn = (self.props[0].yaw / std::f32::consts::FRAC_PI_2).round() as i32;
        let ruin = data.landmarks.entities[&color].ruin.as_ref().expect_text("sim.campaigns.relics_need_definition_landmark");
        &ruin.rotations[turn.rem_euclid(4) as usize]
    }

    //查询世界坐标下的占地，独立保留栏杆之间和门洞内的空格。
    pub fn piece_boxes<'a>(&self, data: &'a VanillaData, part: usize)
        -> impl Iterator<Item = (IVec3, IVec3)> + use<'a>
    {
        let base = (Vec3::from_array(self.center) + Vec3::from_array(self.props[part].offset)).floor().as_ivec3();
        let bounds: &[(IVec3, IVec3)] = match self.kind {
            CampKind::UndeadCrypt => &data.crypt.parts[part].piece.bounds,
            CampKind::GoblinWolfOutpost => &data.tribute.aftermath.outpost.pieces()[part].bounds,
            CampKind::Wild(kind) => &data.raid_parties.wild.sites[&kind].fire.as_ref().expect_text("sim.campaigns.field_camp_needs_fire_pond").bounds,
            CampKind::Ruin(color) => &self.ruin_piece(data, color).bounds,
            CampKind::PlacedScenery => &[],
            _ => unreachable!("{}", lang::tr("sim.campaigns.only_physical_camps_have_collision")),
        };
        bounds.iter().map(move |&(lo, hi)| (base + lo, base + hi))
    }

    //构件被毁和烛台熄灭都只释放自身的碰撞盒。
    pub(crate) fn set_camp_piece(&self, terrain: &mut VoxelWorld, data: &VanillaData, part: usize, present: bool) {
        for (lo, hi) in self.piece_boxes(data, part) {
            terrain.update_collision(lo, hi, present, !self.is_decoration(data, part));
        }
    }

    //增量快照只更新实际改变的构件。主墓室清场后转入遗迹的围栏不重复占地。
    pub(crate) fn sync_layout(&self, terrain: &mut VoxelWorld, data: &VanillaData, other: Option<&Self>, present: bool) {
        for (part, piece) in self.props.iter().enumerate() {
            if piece.hp <= 0.0 { continue; }
            if let Some(camp) = other && self.kind == camp.kind && self.center == camp.center
                && camp.props.get(part).is_some_and(|p| p.hp > 0.0 && p.offset == piece.offset) { continue; }
            self.set_camp_piece(terrain, data, part, present);
        }
    }

    //从攻击者一侧寻找最近的墙面，留在外侧以免最后一段飞行被目标自身截断。
    pub(crate) fn piece_contact(&self, data: &VanillaData, part: usize, from: Vec3) -> Vec3 {
        let anchor = Vec3::from_array(self.center) + Vec3::from_array(self.props[part].offset);
        let mut point = anchor;
        let mut distance = f32::INFINITY;
        for (lo, hi) in self.piece_boxes(data, part) {
            let lo = lo.as_vec3();
            let hi = hi.as_vec3();
            let candidate = Vec3::new(
                from.x.clamp(lo.x - 0.01, hi.x + 0.01),
                from.y.clamp(lo.y, (hi.y - 1.5).max(lo.y)),
                from.z.clamp(lo.z - 0.01, hi.z + 0.01),
            );
            let d2 = candidate.distance_squared(from);
            if d2 < distance {
                point = candidate;
                distance = d2;
            }
        }
        point
    }
}

impl GameWorld {
    //仍有敌情的营地和清剿后留下的建筑共用渲染和命中查询。
    pub fn camp_scenery(&self) -> impl Iterator<Item = &EnemyCamp> {
        self.enemy_camps.iter().chain(&self.campaigns.crypt_ruins)
    }

    //读档和开发指令清场分别重建或移除全部营地占地。
    pub(crate) fn sync_all_camp_layouts(&mut self, present: bool) {
        for camp in self.enemy_camps.iter().chain(&self.campaigns.crypt_ruins)
            .filter(|c| c.has_layout()) {
            let data = self.resources.vanilla.as_ref().expect_text("sim.campaigns.camp_needs_battle_data");
            camp.sync_layout(&mut self.terrain, data, None, present);
        }
    }

    //客机在替换世界状态前比较新旧营地，避免每次同步都重做寻路区域。
    pub fn sync_remote_camp_layouts(&mut self, incoming: &[EnemyCamp], campaigns: &CampaignState) {
        let previous = self.enemy_camps.iter().chain(&self.campaigns.crypt_ruins)
            .filter(|camp| camp.has_layout());
        let current = incoming.iter().chain(&campaigns.crypt_ruins)
            .filter(|camp| camp.has_layout());
        let data = self.resources.vanilla.as_ref().expect_text("sim.campaigns.camp_needs_battle_data");
        for camp in previous.clone() {
            let other = current.clone().find(|c| c.id == camp.id);
            camp.sync_layout(&mut self.terrain, data, other, false);
        }
        for camp in current {
            let other = previous.clone().find(|c| c.id == camp.id);
            camp.sync_layout(&mut self.terrain, data, other, true);
        }
    }
}
