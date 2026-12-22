use crate::{Order, map::{AREA, Cell, Mine, distance}};
use ironvoxel::navigation::AStar;
use serde::{Deserialize, Serialize};
use sh_mod_api::message;

//装备仍由城镇保管在原居民身上，战术结算使用出发时的实际属性。
#[derive(Serialize, Deserialize)]
pub struct Member {
    pub id: u32,
    pub name: String,
    pub weapon: String,
    pub hp: u32,
    pub max: u32,
    pub power: u32,
    pub armor: u32,
    pub range: u32,
    pub at: Cell,
}

//完整进度只由权威端推进，离开窗口时主城照常工作。
#[derive(Serialize, Deserialize)]
pub struct Expedition {
    pub team: [Member; 3],
    pub mine: Mine,
    pub food: u8,
    pub turn: u32,
    pub copper: u32,
    pub iron: u32,
    pub gold: u32,
    pub xp: u32,
    pub news: String,
}

#[derive(Clone, Copy)]
enum Target {
    Walk,
    Exit,
    Fight(usize),
    Copper,
    Iron,
    Chest,
}

impl Expedition {
    //交付一篮粮食，全队分配三份口粮。
    pub fn new(seed: u32, mut team: [Member; 3]) -> Self {
        let (mine, start) = Mine::open(seed);
        for (unit, at) in team.iter_mut().zip(start) { unit.at = at; }
        Self {
            team, mine, turn: 0, food: 3, copper: 0, iron: 0, gold: 0, xp: 0,
            news: "i18n(emberdeep:arrive)".into(),
        }
    }

    //倒下的同伴由仍能行动的队员带出。
    pub fn at_exit(&self) -> bool {
        self.team.iter().filter(|h| h.hp > 0).all(|h| distance(h.at, self.mine.exit) <= 2)
    }

    //只在所有人倒下时自动救援。
    pub fn defeated(&self) -> bool { self.team.iter().all(|h| h.hp == 0) }

    //权威端根据当前地图重新解释格子，玩家不能指定矿物、伤害或掉落。
    fn target(&self, at: Cell) -> Option<Target> {
        let m = &self.mine;
        if at as usize >= AREA || m.wall(at) { return None; }
        Some(if let Some(i) = m.guards.iter().position(|g| g.at == at && g.hp > 0) {
            Target::Fight(i)
        } else if m.vault == Some(at) { Target::Chest }
        else if m.iron.contains(&at) { Target::Iron }
        else if m.copper.contains(&at) { Target::Copper }
        else if m.exit == at { Target::Exit }
        else { Target::Walk })
    }

    //第一人抵达指定地格后同伴按远近落位。一次指令最多推进三格。
    fn approach(&mut self, i: usize, at: Cell, stop: u32, search: &mut AStar) -> bool {
        let from = self.team[i].at;
        let taken: Vec<_> = self.team.iter().enumerate()
            .filter(|(j, _)| i != *j).map(|(_, h)| h.at).collect();
        let Some(path) = self.mine.route(from, at, stop, &taken, search) else { return false };
        let Some(dest) = path.iter().take(3).copied().filter(|p| !taken.contains(p)).last() else { return false };
        self.team[i].at = dest;
        true
    }

    //同队集火时每名队员只攻击一次。采掘和开箱每回合最多结算一次。
    fn interact(&mut self, at: Cell, actor: usize, search: &mut AStar) -> Option<String> {
        let target = self.target(at)?;
        if matches!(target, Target::Chest) && self.mine.guards.iter().any(|g| g.boss && g.hp > 0) {
            return None;
        }
        let mut moved = false;
        let mut damage = 0;
        for i in 0..3 {
            if (actor != 0 && actor != i+1) || self.team[i].hp == 0 { continue; }
            let stop = match target {
                Target::Walk if self.team.iter().any(|h| h.at == at) => 1,
                Target::Walk => 0,
                Target::Exit => 2,
                Target::Fight(_) => self.team[i].range,
                _ => 1,
            };
            if !self.mine.in_range(self.team[i].at, at, stop) {
                moved |= self.approach(i, at, stop, search);
                if !self.mine.in_range(self.team[i].at, at, stop) { continue; }
            }
            match target {
                Target::Walk | Target::Exit => {}
                Target::Fight(g) => {
                    let guard = &mut self.mine.guards[g];
                    guard.alert = true;
                    let hit = self.team[i].power.min(guard.hp);
                    damage += hit;
                    guard.hp -= hit;
                    if guard.hp == 0 {
                        let loot = if guard.boss { 30 } else { 6 };
                        self.gold += loot;
                        self.xp += if guard.boss { 65 } else { 20 };
                        return Some(message("emberdeep:kill", &[format_args!("{damage}"), format_args!("{loot}")]));
                    }
                }
                Target::Iron | Target::Copper => {
                    let iron = matches!(target, Target::Iron);
                    let count = 2 + (u32::from(at) ^ self.mine.seed) % 3;
                    if iron {
                        self.mine.iron.retain(|&p| p != at);
                        self.iron += count;
                    } else {
                        self.mine.copper.retain(|&p| p != at);
                        self.copper += count;
                    }
                    self.xp += 8;
                    return Some(message(if iron { "emberdeep:iron" } else { "emberdeep:copper" },
                        &[format_args!("{count}")]));
                }
                Target::Chest => {
                    self.mine.vault = None;
                    self.gold += 80;
                    self.iron += 6;
                    self.xp += 50;
                    return Some("i18n(emberdeep:opened)".into());
                }
            }
        }
        if damage > 0 { return Some(message("emberdeep:hit", &[format_args!("{damage}")])); }
        moved.then(|| "i18n(emberdeep:move)".to_owned())
    }

    //巡卫沿通道追击最近的存活成员，不会隔墙索敌或穿过其他守卫。
    fn counter(&mut self, search: &mut AStar) -> u32 {
        let mut damage = 0;
        let occupied = self.team.each_ref().map(|h| h.at);
        for g in 0..self.mine.guards.len() {
            let guard = self.mine.guards[g];
            if guard.hp == 0 { continue; }
            let mut choice = None;
            for (i, h) in self.team.iter().enumerate() {
                if h.hp == 0 || (!guard.alert && !self.mine.in_range(guard.at, h.at, 4)) { continue; }
                if let Some(path) = self.mine.route(guard.at, h.at, 1, &occupied, search)
                    && choice.as_ref().is_none_or(|(_, best): &(usize, Vec<Cell>)| path.len() < best.len()) {
                    choice = Some((i, path));
                }
            }
            let Some((i, path)) = choice else { continue };
            let enemy = &mut self.mine.guards[g];
            enemy.alert = true;
            if let Some(&next) = path.first() {
                enemy.at = next;
            } else {
                let h = &mut self.team[i];
                let power: u32 = if guard.boss { 28 } else { 16 };
                let hit = power.saturating_sub(h.armor).max(3).min(h.hp);
                damage += hit;
                h.hp -= hit;
            }
        }
        damage
    }

    //休整作用于指定队员或生命比例最低者。无效指令不消耗口粮与回合。
    pub fn play(&mut self, order: Order) -> bool {
        let mut search = AStar::default();
        let text = match order {
            Order::Go(at, actor) if actor <= 3 => self.interact(at, actor, &mut search),
            Order::Eat(actor) if self.food > 0 => {
                let Some((_, h)) = self.team.iter_mut().enumerate()
                    .filter(|(i, h)| (actor == 0 || actor == i+1) && h.hp < h.max)
                    .min_by_key(|(_, h)| u64::from(h.hp) * 1000 / u64::from(h.max)) else { return false };
                let heal = (h.max / 2).max(1).min(h.max - h.hp);
                h.hp += heal;
                self.food -= 1;
                Some(message("emberdeep:heal", &[format_args!("{}", h.name), format_args!("{heal}")]))
            }
            _ => None,
        };
        let Some(text) = text else { return false };
        self.turn += 1;
        let loss = self.counter(&mut search);
        self.news = if loss == 0 { text } else {
            message("emberdeep:hurt", &[format_args!("{text}"), format_args!("{loss}")])
        };
        true
    }
}
