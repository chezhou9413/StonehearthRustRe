mod expedition;
mod map;
mod scene;
mod ui;

use expedition::{Expedition, Member};
use serde::{Deserialize, Serialize};
use sh_mod_api::*;

//这几种整篮食物都能分作三份，按玩家选择扣除实物。
const RATIONS: [&str; 5] = ["berry", "turnip", "carrot", "pumpkin", "corn"];
const COPPER: &str = "stonehearth:resources:copper:ore";
const IRON: &str = "stonehearth:resources:iron:ore";

//玩家只提交身份和意图，装备、生命、矿藏、敌人和奖励由模拟端读取。
#[derive(Serialize, Deserialize)]
enum Order {
    Deploy([u32; 3], usize),
    Go(map::Cell, usize),
    Eat(usize),
    Home,
    Rescue,
}

//调用帧的生命周期由 DLL 入口限定，不能在回调结束后保存宿主借用。
struct Host<'a>(&'a Call<'a>);

impl Host<'_> {
    //借用字符串只在本次同步调用内有效。
    fn call(&self, op: u32, a: &str, b: &str, n: i64) -> i64 {
        unsafe { self.0.send(op, a, b, n) }
    }

    //同一城镇的地图、回合和提示分别保存。
    fn key(&self, name: &str) -> String { format!("{name}/{}", self.0.owner) }

    //读取本城的同步文本，宿主用空字符串表示字段尚不存在。
    fn text(&self, name: &str) -> String {
        unsafe { self.0.read_string(name) }.unwrap_or_default()
    }

    //读出已选居民的出发属性，复用职业配发的主手。
    fn selected(&self) -> Option<Member> {
        let stat = |key| unsafe { self.0.field(key) }.map(|v| v.clamp(0, u32::MAX.into()) as u32);
        if stat("can_leave")? == 0 { return None; }
        let hp = stat("hp")?;
        if hp == 0 { return None; }
        Some(Member {
            id: stat("id")?, name: self.text(":name"), weapon: self.text(":mainhand"),
            hp, max: stat("max_hp")?, power: stat("attack_power")?.max(4), armor: stat("defense")?,
            range: stat("attack_range")?.clamp(1, 6), at: 0,
        })
    }

    //用城镇内持续递增的操作序号拒绝重复点击和延迟到下一场的旧指令。
    fn sequence(&self) -> i64 { self.call(GET, &self.key("seq"), "", 0) }

    //只有合法的回合才会提交。反馈也通过城镇键同步给远端玩家。
    fn feedback(&self, text: &str) {
        self.call(PUT_TEXT, &self.key("notice"), text, 0);
    }

    //服务端再次选择本城居民并复核库存，扣粮和离城属于同一批指令。
    fn depart(&self, ids: [u32; 3], food: usize) -> Result<bool, String> {
        let Some(&item) = RATIONS.get(food) else { return Ok(false) };
        if ids[0] == ids[1] || ids[0] == ids[2] || ids[1] == ids[2]
            || self.call(QUERY, "town_citizens", "", 0) <= 3
            || self.call(QUERY, "stock", item, 0) < 1 { return Ok(false); }
        let [Some(a), Some(b), Some(c)] = ids.map(|id| {
            if unsafe { self.0.select_citizen(id) } { self.selected() } else { None }
        }) else { return Ok(false) };
        let seed = (self.0.tick as u32).wrapping_mul(2654435761) ^ self.0.owner;
        let expedition = Expedition::new(seed, [a, b, c]);
        let state = encode(&expedition)?;
        if self.call(MAP_DEPART, &encode(&ids)?, &state, 0) != 1 || self.call(TAKE, item, "", 1) != 1 {
            return Err("i18n(emberdeep:unavailable)".into());
        }
        self.feedback("");
        Ok(true)
    }

    //只有到达井口才带回战利品。全灭和紧急救援都保留原居民，丢失本次收获。
    fn finish(&self, run: &Expedition, rescued: bool) -> Result<(), String> {
        let hp = run.team.each_ref().map(|h| (h.id, h.hp.max(1)));
        let xp = if rescued { 0 } else { run.xp };
        if self.call(MAP_RETURN, &encode(&hp)?, "", xp.into()) != 1 {
            return Err("i18n(emberdeep:bad_save)".into());
        }
        let text = if rescued {
            "i18n(emberdeep:rescued)".to_owned()
        } else {
            for (item, amount) in [(COPPER, run.copper), (IRON, run.iron)] {
                if amount > 0 && self.call(DROP, item, "", amount.into()) != 1 {
                    return Err(format!("i18n(emberdeep:reward_error) {item}"));
                }
            }
            if run.gold > 0 && self.call(CHANGE_GOLD, "", "", run.gold.into()) != 1 {
                return Err("i18n(emberdeep:reward_error)".into());
            }
            message("emberdeep:reward", &[format_args!("{}", run.copper), format_args!("{}", run.iron),
                format_args!("{}", run.gold), format_args!("{xp}")])
        };
        self.feedback(&text);
        self.call(TOWN_BULLETIN, "i18n(emberdeep:title)", &text, 0);
        Ok(())
    }

    //客户端只能操作已有队伍，地图快照始终从宿主持久文本读取。
    fn order(&self, cmd: Order) -> Result<bool, String> {
        let key = self.key("run");
        let state = self.text(&key);
        if state.is_empty() {
            return match cmd {
                Order::Deploy(ids, food) => self.depart(ids, food),
                _ => Ok(false),
            };
        }
        let mut run = decode(&state)?;
        match cmd {
            Order::Home if run.at_exit() => self.finish(&run, false)?,
            Order::Rescue => self.finish(&run, true)?,
            Order::Deploy(..) | Order::Home => return Ok(false),
            cmd => {
                if !run.play(cmd) { return Ok(false); }
                if run.defeated() {
                    self.finish(&run, true)?;
                } else {
                    self.call(PUT_TEXT, &key, &encode(&run)?, 0);
                    self.feedback("");
                }
            }
        }
        Ok(true)
    }
}

//存档与操作共用 UTF-8 编码，失败时不提交礼包或队伍变更。
fn encode(value: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

//地图由 DLL 写入，拒绝无法解释的持久数据。
fn decode(state: &str) -> Result<Expedition, String> {
    let run: Expedition = serde_json::from_str(state).map_err(|e| format!("i18n(emberdeep:bad_save) {e}"))?;
    if run.team.iter().any(|h| h.max == 0 || h.hp > h.max || h.at as usize >= map::AREA)
        || run.mine.exit as usize >= map::AREA
        || run.mine.guards.iter().any(|g| g.at as usize >= map::AREA) {
        return Err("i18n(emberdeep:bad_save)".into());
    }
    Ok(run)
}

//操作绑定只在房主或独立服务端执行。
unsafe extern "C" fn run(ptr: *mut Call<'_>) -> i32 {
    let f = Host(unsafe { &*ptr });
    let seq = f.sequence();
    if f.0.input as i64 != seq { return CONTINUE; }
    let Some(text) = (unsafe { f.0.subject.read() }) else { return ERROR };
    let Ok(order) = serde_json::from_str(text) else { return CONTINUE };
    match f.order(order) {
        Ok(true) => { f.call(SET, &f.key("seq"), "", seq + 1); }
        Ok(false) => f.feedback("i18n(emberdeep:unavailable)"),
        Err(e) => { f.call(LOG, &e, "", LOG_ERROR); return ERROR; }
    }
    CONTINUE
}

//地图窗口只绘制已经同步的进度，按钮经过同一条模拟指令通道。
unsafe extern "C" fn board(ptr: *mut Call<'_>) -> i32 {
    let f = Host(unsafe { &*ptr });
    f.board();
    CONTINUE
}

handlers!("board" => board, "run" => run);
