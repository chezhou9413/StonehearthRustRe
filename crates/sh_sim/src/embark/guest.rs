use sh_assets::i18n as lang;
use super::{CitizenGender, CitizenRace, EmbarkConfig, HumanAppearanceSpec, KingdomKind, OutfitStyle, RosterMember, VanillaData};
use serde::{Deserialize, Serialize};

//每个槽位只记录最后一次摇人的随机状态和当时排除的首特质。
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(super) struct GuestRoll {
    seed: u32,
    gender: Option<CitizenGender>,
    excluded: Vec<u32>,
}

//客机只提交骰子和可编辑的外观，职业、属性和特质均由房主生成。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestMember {
    roll: GuestRoll,
    name: String,
    race: CitizenRace,
    outfit: OutfitStyle,
    appearance: u32,
}

impl EmbarkConfig {
    //队员使用与单人一致的五张开局卡，整个选人过程不改变共享地图。
    pub(crate) fn guest(seed: u32, kingdom: KingdomKind, profile: Option<u8>, data: Option<&VanillaData>) -> Self {
        let mut party = Self::new(seed, 5);
        party.guest_rolls = vec![GuestRoll::default(); party.colony_scale];
        party.choose_party(kingdom, profile, data);
        party
    }

    //全队重掷与单人重掷都在抽取前记下状态，外观骰子不会覆盖它。
    pub(super) fn roll_slot(&mut self, index: usize, role: &str, gender: Option<CitizenGender>,
        data: Option<&VanillaData>) -> RosterMember {
        if let Some(slot) = self.guest_rolls.get_mut(index) {
            slot.seed = self.rng;
            slot.gender = gender;
            slot.excluded.clear();
            if let Some(v) = data {
                slot.excluded.extend(v.traits_thoughts.traits.iter().enumerate()
                    .filter(|(_, t)| self.prime_traits.contains(&t.uri)).map(|(i, _)| i as u32));
            }
        }
        self.roll_member_for_gender_vanilla(role, gender, data)
    }

    //只在确认营地时组装名册，编辑中的姓名和未锁定选项不会提前发给房主。
    pub fn guest_members(&self) -> Vec<GuestMember> {
        self.roster.iter().zip(&self.guest_rolls).map(|(m, roll)| GuestMember {
            roll: roll.clone(), name: m.name.trim().to_owned(), race: m.race,
            outfit: m.outfit_style, appearance: m.appearance_id() as u32,
        }).collect()
    }

    //逐张按本房间的派系和特质表重放，整队通过才允许落营。
    pub(crate) fn replay_guest(&mut self, members: Vec<GuestMember>, data: &VanillaData) -> Result<(), &'static str> {
        if members.len() != self.roster.len() { return Err(lang::tr("sim.embark.s_match_number_starters")); }
        let traits = &data.traits_thoughts.traits;
        for (i, member) in members.into_iter().enumerate() {
            if member.name.trim().is_empty() || member.name.chars().count() > 40 || member.name.chars().any(char::is_control) {
                return Err(lang::tr("sim.embark.name_burner_shall_between_displayable"));
            }
            let a = HumanAppearanceSpec::decode(member.appearance as usize);
            if a.encode() != member.appearance as usize || !data.races.playable(member.race)
                || member.race.female_only(data) && !a.is_female {
                return Err(lang::tr("sim.embark.s_option"));
            }
            self.rng = member.roll.seed;
            self.prime_traits.clear();
            if member.roll.excluded.len() > traits.len() { return Err(lang::tr("sim.embark.s_match_opening_quality")); }
            for id in member.roll.excluded {
                let t = traits.get(id as usize).ok_or(lang::tr("sim.embark.opening_quality_number_invalid"))?;
                self.prime_traits.insert(t.uri.clone());
            }
            let role = self.roster[i].role.clone();
            let mut m = self.roll_member_for_gender_vanilla(&role, member.roll.gender, Some(data));
            m.name = member.name;
            m.race = member.race;
            m.outfit_style = member.outfit;
            m.gender = if a.is_female { CitizenGender::Female } else { CitizenGender::Male };
            m.hair_style = a.hair_style;
            m.face_hair = a.face_hair;
            m.hair_color = a.hair_color;
            m.skin_color = a.skin_color;
            m.eye_color = a.eye_color;
            self.roster[i] = m;
        }
        Ok(())
    }
}
