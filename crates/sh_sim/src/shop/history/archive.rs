use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{GameWorld, TradeTown};
use std::{fs, io, path::Path, time::{SystemTime, UNIX_EPOCH}};

//只接受同目录中以对局编号命名的普通文件，忽略本局和写入中的临时文件。
fn read_towns(dir: &Path, game_id: u64) -> io::Result<Vec<TradeTown>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "json")
            && let Some(id) = path.file_stem().and_then(|s| s.to_str()?.parse::<u64>().ok())
            && id != game_id && entry.file_type()?.is_file() {
            paths.push(path);
        }
    }
    paths.sort();
    let mut towns = Vec::new();
    for path in paths {
        match fs::read(&path).and_then(|bytes| Ok(serde_json::from_slice::<Vec<TradeTown>>(&bytes)?)) {
            Ok(records) => towns.extend(records),
            Err(e) => log::warn!("{}", lang::trf("sim.shop.unable_read_trade_files", &[format_args!("{}", path.display()), format_args!("{e}")])),
        }
    }
    Ok(towns)
}

//同一局每天覆盖一份简介。写入中断时仍能保留上一次完整记录。
fn write_towns(dir: &Path, game_id: u64, towns: &[TradeTown]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{game_id}.tmp"));
    fs::write(&tmp, serde_json::to_vec(towns)?)?;
    fs::rename(tmp, dir.join(format!("{game_id}.json")))
}

impl GameWorld {
    //由本地房主和独立服显式调用，离线模拟和客机都不会读写档案目录。
    pub fn service_market_history(&mut self, root: &Path) {
        let Some(rules) = self.resources.encounters.market.as_ref().and_then(|m| m.history.as_ref()) else { return };
        if !self.market_preferences(0).history { return; }
        let minute = rules.record_minute;
        let day = self.calendar.total_day();
        let history = &self.town(0).caravans.history;
        let due = history.day != day && (self.calendar.hour_f32() * 60.0) as u16 == minute;
        if !due && history.previous.is_some() { return; }
        let dir = root.join("saves").join("trade_history");
        let mut id = history.game_id;
        if history.previous.is_none() {
            if id == 0 {
                id = SystemTime::now().duration_since(UNIX_EPOCH).expect_text("sim.shop.system_time_earlier_than").as_micros() as u64;
                self.town_mut(0).caravans.history.game_id = id;
            }
            let records = read_towns(&dir, id).unwrap_or_else(|e| {
                log::warn!("{}", lang::trf("sim.shop.unable_read_past_town_directory", &[format_args!("{}", dir.display()), format_args!("{e}")]));
                Vec::new()
            });
            self.load_trade_towns(records);
        }
        if !due { return; }
        self.town_mut(0).caravans.history.day = day;
        let towns: Vec<_> = self.players.iter().filter_map(|p| self.trade_town(p.player_id)).collect();
        if !towns.is_empty() && let Err(e) = write_towns(&dir, id, &towns) {
            log::warn!("{}", lang::trf("sim.shop.could_save_trade_files", &[format_args!("{}", dir.display()), format_args!("{e}")]));
        }
    }
}
