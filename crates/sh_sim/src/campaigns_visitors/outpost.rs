use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use sh_assets::encounters::Camp;
use super::{GameWorld, VisitorPose, walking::{Meeting, Walker, foot}};

//营地绑定下一阶段委托。保留中心坐标，陈设由定义还原。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Outpost {
    key: String,
    center: IVec3,
}

//局部坐标按世界水平面展开。
fn at(center: IVec3, [x, z]: [i8; 2]) -> IVec3 {
    center + IVec3::new(i32::from(x), 0, i32::from(z))
}

impl GameWorld {
    //在可达的平地上一次核对所有站位、铺盖和临时物资。
    fn outpost_site(&mut self, owner: u8, camp: &Camp) -> Option<IVec3> {
        let fits = |world: &Self, center: IVec3, region: u32| {
            camp.anchors.iter().chain(camp.pieces.iter().map(|p| &p.offset)).all(|&offset| {
                let p = at(center, offset);
                world.terrain.surface_y(p.x, p.z) == Some(p.y - 1)
                    && world.terrain.is_walkable(p.x, p.y, p.z) && world.terrain.is_dry_ground(p.x, p.z)
                    && world.topology.region_of(p) == region && !world.is_plot_blocked_by_obstacle(p)
                    && !world.stockpile_lookup.contains_key(&p)
                    && !world.mining_zones.iter().any(|z| p.cmpge(z.min).all() && p.cmple(z.max).all())
                    && !world.furniture.iter().any(|f| f.cell == p)
            })
        };
        let range = camp.spawn_range.map(i32::from);
        let spread = camp.pieces.iter().flat_map(|p| p.offset).map(|n| i32::from(n).abs()).max()?;
        if let Some(p) = self.outside_town(owner, range, spread, fits) { return Some(p); }
        //边缘聚落或小地图容不下长途来客时，在同一片可达地面上向城镇收近。
        let (home, _, region) = self.arrival_ground(owner)?;
        let far = range[0].min(self.terrain.size_x().max(self.terrain.size_z()));
        let near = spread + 4;
        if far < near { return None; }
        self.placement_cells(home.floor().as_ivec3(), near, far).find_map(|p| {
            let (pos, area) = self.encounter_ground(p.x, p.z)?;
            let center = glam::Vec3::from_array(pos).floor().as_ivec3();
            (region == area && fits(self, center, area)).then_some(center)
        })
    }

    //交货后同行者在野外会合，来过城里的队员沿原位置返回。
    pub(crate) fn resolve_quest_visitors(&mut self, owner: u8, id: u32, key: &str, completed: bool) {
        let resources = self.resources.clone();
        let Some(quest) = resources.encounters.quests.get(key) else { return };
        if quest.camp.is_some() {
            self.town_mut(owner).story.visits.outposts.retain(|p| p.key != key);
        }
        if completed {
            for (next, def) in &resources.encounters.quests {
                let Some(camp) = &def.camp else { continue };
                if def.arrival.as_ref().and_then(|a| a.after.as_deref()) != Some(key)
                    || self.town(owner).story.visits.outposts.iter().any(|c| c.key == *next)
                    || self.delivery_completed(owner, next) { continue; }
                let Some(center) = self.outpost_site(owner, camp) else {
                    log::warn!("{}", lang::trf("sim.campaigns_visitors.town_s_accessible_camps_nearby", &[format_args!("{owner}"), format_args!("{next}")]));
                    continue;
                };
                self.town_mut(owner).story.visits.outposts.push(Outpost { key: next.clone(), center });
                for (model, &offset) in def.actors.iter().zip(&camp.anchors) {
                    let walkers = &mut self.town_mut(owner).story.visits.walkers;
                    let goal = at(center, offset);
                    let meeting = Meeting::Outpost(next.clone());
                    let mut actor = if let Some(i) = walkers.iter().position(|a|
                        a.meeting == Meeting::Quest(id) && a.model == *model) {
                        walkers.remove(i)
                    } else {
                        Walker::new(self, model, meeting.clone(), goal)
                    };
                    actor.meeting = meeting;
                    actor.walk_to(self, goal, foot(center));
                    self.town_mut(owner).story.visits.walkers.push(actor);
                }
            }
        }
        self.depart_visitors(owner, id, !completed);
    }

    //临时营具单独绘制，不能当成玩家的家具收回。地表被挖掉时让陈设随地面下落。
    pub(super) fn outpost_poses(&self) -> impl Iterator<Item = (Option<u32>, VisitorPose<'_>)> {
        self.visits().flat_map(|v| &v.outposts).flat_map(move |post| {
            let camp = self.resources.encounters.quests[&post.key].camp.as_ref().expect_text("sim.campaigns_visitors.visitor_camps_verified");
            camp.pieces.iter().filter_map(move |piece| {
                let mut p = at(post.center, piece.offset);
                p.y = self.terrain.landing_y(p);
                if p.y <= 0 { return None; }
                p.y += i32::from(piece.height);
                let mut pose = VisitorPose::standing(&piece.model, foot(p).to_array(), 0.1);
                pose.yaw = Some(f32::from(piece.turns) * std::f32::consts::FRAC_PI_2);
                Some((None, pose))
            })
        })
    }
}
