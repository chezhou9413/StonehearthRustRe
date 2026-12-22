use ironvoxel::{
    MapId, SimulationRate, WorldManager,
    ai::{Decisions, Memories, Memory, form_team},
    economy::{Account, Market, Offer, Recipe},
    ecs::{EntityId, Phase, Schedule},
    maps::Calendar,
};
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};

const PEOPLE: u64 = 1024;
const SHOP: EntityId = PEOPLE + 1;
const TOOL: Offer = Offer { item: 2, price: 10, seller: SHOP };

//现场地图只存小队和进度，城镇通过日程接收已回城的角色。
#[derive(Default)]
struct Floor {
    teams: Vec<Vec<EntityId>>,
    progress: u64,
    returned: Vec<EntityId>,
}

enum Event {
    Depart(Vec<EntityId>),
    Return,
    Arrive(Vec<EntityId>),
}

//把并行决策、组队、后台探索、原料寄售、生产和回购放在同一批负载中。
pub(super) fn report() {
    let recipe = Recipe::new(&[(1, 2)], &[(TOOL.item, 1)]).unwrap();
    let mut systems = Schedule::<Floor>::default();
    systems.add(Phase::Simulate, |floor, _| floor.progress += floor.teams.len() as u64);
    let mut memory = Memories::new(NonZeroUsize::new(16).unwrap());
    memory.remember(Memory { kind: 1, other: Some(SHOP), tick: 0, mood: 4, trust: 8, duration: 32 });
    let mut market = Market::default();
    market.register(SHOP, Account::new(PEOPLE * 8)).unwrap();
    let mut decisions = Decisions::default();
    for id in 1..=PEOPLE {
        market.register(id, Account::new(2)).unwrap();
        decisions.schedule(id, id % 4);
    }
    let mut slots = vec![(); PEOPLE as usize];
    let result = super::measure("expedition-1024x16", || {
        let mut market = market.clone();
        let mut maps = WorldManager::default();
        let mut calendar = Calendar::default();
        let one = NonZeroU64::MIN;
        for n in 0..=16 { assert!(maps.mount(MapId(n), Floor::default()).is_ok()); }
        let candidates = decisions.clone().plan(4, &mut slots, |id, _| {
            memory.mood(4) + memory.trust(SHOP, 4) + (id % 7) as i64
        });
        for (i, group) in candidates.chunks_exact(4).enumerate() {
            let roles = vec![group.to_vec(), group[..2].to_vec(), group[2..].to_vec(), group.to_vec()];
            let team = form_team(roles).unwrap();
            let map = MapId(1 + i as u64 % 16);
            calendar.after(one, map, Event::Depart(team));
        }
        for n in 1..=16 { calendar.after(NonZeroU64::new(14).unwrap(), MapId(n), Event::Return); }
        for tick in 1..=15 {
            systems.run_fixed(&mut maps, 0.05, |_, floor| {
                if floor.teams.is_empty() { SimulationRate::Sleeping }
                else { SimulationRate::Reduced(NonZeroU32::new(4).unwrap()) }
            });
            calendar.dispatch_until(tick, &mut maps, &systems, |queue, _, floor, event| match event {
                Event::Depart(team) => floor.teams.push(team),
                Event::Return => {
                    for team in floor.teams.drain(..) {
                        queue.after(one, MapId::HOME, Event::Arrive(team));
                    }
                }
                Event::Arrive(team) => floor.returned.extend(team),
            }).unwrap();
        }
        let town = maps.get(MapId::HOME).unwrap();
        for &seller in &town.returned {
            market.account_mut(seller).unwrap().receive(1, 2).unwrap();
            let loot = Offer { item: 1, price: 4, seller };
            market.list(loot, 2).unwrap();
            market.buy(SHOP, loot, 2).unwrap();
        }
        recipe.produce(market.account_mut(SHOP).unwrap(), PEOPLE).unwrap();
        market.list(TOOL, PEOPLE).unwrap();
        for &id in &town.returned {
            let budget = market.account(id).unwrap().cash();
            let (offer, _) = market.cheapest(id, TOOL.item, budget).unwrap();
            market.buy(id, offer, 1).unwrap();
        }
        let progress = maps.iter().map(|(_, floor)| floor.progress).sum::<u64>();
        let tools = town.returned.iter().map(|&id| market.account(id).unwrap().stock(TOOL.item)).sum::<u64>();
        progress + tools + market.account(SHOP).unwrap().cash()
    });
    assert_eq!(result, PEOPLE / 4 * 13 + PEOPLE * 11);
}
