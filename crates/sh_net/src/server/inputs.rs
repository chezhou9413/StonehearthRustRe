use std::collections::BTreeSet;

use sh_sim::{GameWorld, PlayerCommand, PlayerId};

use super::HostNetworkServer;
use crate::protocol::{InputReceipt, ResidentSettings, ServerPacket};

//一次收包期间只记录最后的指令序号和被编辑的居民，不接受客机提供的结算值。
#[derive(Default)]
pub(super) struct Inputs {
    through: u64,
    residents: BTreeSet<u32>,
    //回执按序累计，不能越过较早的放置请求。
    pub(super) after_map: bool,
    pub(super) placements: Vec<(u64, sh_sim::installation::PlacementResult)>,
    all: bool,
}

impl Inputs {
    //同一居民连续切换几项工作时，只回传最后状态。
    pub(super) fn record(&mut self, seq: u64, cmd: &PlayerCommand) {
        use PlayerCommand::*;
        self.through = seq;
        match cmd {
            SetWorkingFor { citizen_id: None, .. } => self.all = true,
            SetWorkingFor { citizen_id: Some(citizen_id), .. }
            | SetCitizenWorkOrders { citizen_id, .. } | AssignPartyMember { citizen_id, .. }
            | RenameCitizen { citizen_id, .. } | AllowTraining { citizen_id, .. }
            | AllowTaming { citizen_id, .. } | SetCitizenRace { citizen_id, .. }
            | SetCitizenOutfit { citizen_id, .. } => { self.residents.insert(*citizen_id); }
            _ => {}
        }
    }

    //即使操作被拒绝，也用当前状态校正客机的预览。
    fn take(&mut self, world: &GameWorld, pid: PlayerId) -> Option<InputReceipt> {
        if self.through == 0 { return None; }
        self.after_map = false;
        let mut residents = Vec::new();
        if self.all || !self.residents.is_empty() {
            for c in &world.citizens {
                if c.owner != pid || !(self.all || self.residents.contains(&c.id)) { continue; }
                residents.push(ResidentSettings {
                    id: c.id, name: c.name.clone(), work: c.work_orders, employer: c.working_for,
                    party: c.party, avoid_training: c.avoid_training, avoid_taming: c.avoid_taming,
                    race: c.race, outfit: c.outfit_style,
                });
            }
            self.residents.clear();
            self.all = false;
        }
        let town = world.town(pid);
        Some(InputReceipt {
            through: std::mem::take(&mut self.through), residents, placements: std::mem::take(&mut self.placements),
            town_work: town.work_enabled, town_alert: town.town_alert, auto_rescue: town.auto_rescue,
            paused: world.paused, time_scale: world.time_scale,
        })
    }
}

impl HostNetworkServer {
    //在地图增量之后发送对应回执，避免临时选区与正式区域之间出现一帧空白。
    pub(super) fn confirm_inputs(&mut self, world: &mut GameWorld, map_sent: sh_sim::PlayerSet) {
        let mut disconnected = Vec::new();
        for (&pid, peer) in &mut self.peers {
            if peer.inputs.after_map && !map_sent.contains(pid) { continue; }
            if let Some(receipt) = peer.inputs.take(world, pid)
                && peer.tx_out.send(ServerPacket::InputReceipt(receipt)).is_err() {
                disconnected.push(pid);
            }
        }
        for pid in disconnected { self.disconnect_peer(world, pid); }
    }
}
