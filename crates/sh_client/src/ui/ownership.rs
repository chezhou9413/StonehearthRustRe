use super::SelectedTarget;
use glam::Vec3;
use sh_sim::{CombatParty, ConnectedPlayer, GameWorld};

impl SelectedTarget {
    //采集和拾取标记属于下令玩家，不能直接按所在领地推断。
    pub(crate) fn command_owner(self, world: &GameWorld) -> Option<&ConnectedPlayer> {
        if world.players.len() < 2 { return None; }
        let owner = match self {
            Self::Party(_) => world.viewer,
            Self::AlliedParty(owner, _) | Self::Mount(owner) => owner,
            Self::Signal(id) => world.signal_pings.iter().find(|p| p.id == id)?.sender_id,
            Self::Citizen(id) => world.citizens.iter().find(|c| c.id == id)?.owner,
            Self::WildCritter(id) => world.pet_owner(world.wild_critters.iter().find(|w| w.id == id)?)?.owner,
            Self::Livestock(id) => {
                let pasture = world.livestock.iter().find(|a| a.id == id)?.pasture_id;
                world.pasture_zones.iter().find(|z| z.id == pasture)?.owner
            }
            Self::Visitor(id) => world.visitor_info(id)?.owner,
            Self::StandaloneLadder(id) => world.standalone_ladders.iter().find(|l| l.id == id)?.owner,
            Self::HarvestNode(id) => world.harvest_node(id)?.harvest_owner?,
            Self::StockpileZone(id) => world.stockpile_zones.iter().find(|z| z.id == id)?.owner,
            Self::FarmZone(id) => world.farm_zones.iter().find(|z| z.id == id)?.owner,
            Self::PastureZone(id) => world.pasture_zones.iter().find(|z| z.id == id)?.owner,
            Self::TrappingZone(id) => world.trapping_zones.iter().find(|z| z.id == id)?.owner,
            Self::MiningZone(id) => world.mining_zones.iter().find(|z| z.id == id)?.owner,
            Self::Building(id) => world.building(id)?.owner,
            Self::CampProp(id) => world.props.iter().find(|p| p.id == id)?.owner,
            Self::Furniture(id) => world.furniture.iter().find(|b| b.id == id)?.owner,
            Self::DroppedItem(id) => {
                let item = world.dropped_items.iter().find(|d| d.id == id)?;
                item.loot_requested_by.unwrap_or_else(|| world.drop_owner(item))
            }
            Self::Hostile(_) | Self::EnemyCampPiece(..) | Self::Traveler(_) | Self::Ore(_) => return None,
        };
        world.players.iter().find(|p| p.player_id == owner)
    }
}

//绘制、拾取和地图标记共用同一组可见战旗，小队编号只在所属城镇内唯一。
pub(crate) fn flags(world: &GameWorld) -> impl Iterator<Item = (SelectedTarget, &ConnectedPlayer, &CombatParty, Vec3)> {
    world.players.iter().flat_map(move |player| {
        world.town(player.player_id).parties.iter().filter_map(move |party| {
            let pos = party.banner_position()?;
            let target = if player.player_id == world.viewer {
                SelectedTarget::Party(party.index)
            } else {
                if !world.terrain_explored(pos) { return None; }
                SelectedTarget::AlliedParty(player.player_id, party.index)
            };
            Some((target, player, party, pos))
        })
    })
}
