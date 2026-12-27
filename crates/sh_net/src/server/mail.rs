use sh_sim::{BulletinItem, GameWorld, MultiplayerSettings, PlayerId, PlayerTradeOffer, TownProgression, town::journal::JournalDay};
use crate::protocol::{JournalUpdate, TownChanges, WorldSnapshotPacket};

//每条连接只保留自己能查看的公告、交易和日记，慢连接从上次实际发出的内容追赶。
pub(super) struct Mailbox {
    bulletins: Vec<BulletinItem>,
    trades: Vec<PlayerTradeOffer>,
    journal: Option<(u32, usize)>,
    pages: Vec<(u32, Option<JournalDay>)>,
    settings: MultiplayerSettings,
    progression: TownProgression,
}

//交易报价只显示给参与双方。
fn involved(t: &PlayerTradeOffer, pid: PlayerId) -> bool {
    t.from_player == pid || t.to_player == pid
}

//城镇日志只向末页追加，换日后页码和条数一起更新。
fn cursor(pages: &[JournalDay]) -> Option<(u32, usize)> {
    pages.last().map(|p| (p.day, p.entries.len()))
}

impl Mailbox {
    //首包与后续增量均按收件人过滤，重连不会再收到自己已经关闭的共享警报。
    pub(super) fn prepare(pid: PlayerId, snap: &mut WorldSnapshotPacket) -> Self {
        snap.bulletins.retain(|b| b.visible_for(pid));
        snap.pending_trades.retain(|t| involved(t, pid));
        for t in &mut snap.towns {
            if t.owner != pid { t.journal.clear(); }
        }
        let mut pages = Vec::new();
        for c in &mut snap.citizens {
            if c.owner == pid { pages.push((c.id, c.journal_page.clone())); }
            else { c.journal_page = None; }
        }
        Self {
            bulletins: snap.bulletins.clone(), trades: snap.pending_trades.clone(),
            journal: cursor(&snap.towns[pid as usize].journal), pages,
            settings: snap.mp_settings.clone(), progression: snap.town_progression.clone(),
        }
    }

    //个人日记最多保留三条，内容可能等长替换，需要逐页核对。
    pub(super) fn changes(&mut self, world: &GameWorld, pid: PlayerId) -> Option<Box<TownChanges>> {
        let mut changes = TownChanges::default();
        let notices = world.bulletins.iter().filter(|b| b.visible_for(pid));
        if self.bulletins.iter().ne(notices.clone()) {
            self.bulletins = notices.cloned().collect();
            changes.bulletins = Some(self.bulletins.clone());
        }
        let trades = world.pending_trades.iter().filter(|t| involved(t, pid));
        if self.trades.iter().ne(trades.clone()) {
            self.trades = trades.cloned().collect();
            changes.trades = Some(self.trades.clone());
        }
        let journal = &world.town(pid).journal;
        let now = cursor(journal);
        if self.journal != now {
            changes.journal = Some(match (self.journal, journal.last()) {
                (Some((day, from)), Some(page)) if day == page.day && from < page.entries.len() => {
                    JournalUpdate::Append { day, from, entries: page.entries[from..].to_vec() }
                }
                _ => JournalUpdate::Replace(journal.clone()),
            });
            self.journal = now;
        }
        let mut count = 0;
        for c in world.citizens.iter().filter(|c| c.owner == pid) {
            let i = count;
            count += 1;
            if self.pages.get(i).is_some_and(|(id, page)| *id == c.id && *page == c.journal.latest) { continue; }
            let page = (c.id, c.journal.latest.clone());
            if i == self.pages.len() { self.pages.push(page.clone()); } else { self.pages[i].clone_from(&page); }
            changes.pages.push(page);
        }
        self.pages.truncate(count);
        if self.settings != world.mp_settings {
            self.settings.clone_from(&world.mp_settings);
            changes.settings = Some(self.settings.clone());
        }
        if self.progression != world.town_progression {
            self.progression.clone_from(&world.town_progression);
            changes.progression = Some(self.progression.clone());
        }
        (changes != TownChanges::default()).then(|| Box::new(changes))
    }
}

//从房主世界分别生成两人的首包和增量，验证已处理的共享警报不会在重连后复现。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn campaign_mail() {
    use sh_assets::{AssetDatabase, AssetPaths, loading::Progress, mod_manager::{CORE_ORDER, ModConfig}};
    use sh_sim::{BulletinKind, EmbarkConfig, GameModeKind, PlayerCommand};

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let paths = AssetPaths::resolve(root, None).unwrap();
    let config = ModConfig { active_order: CORE_ORDER.map(str::to_owned).into(), ..Default::default() };
    let (db, locales) = AssetDatabase::load(&paths, "zh-CN", Some(&config), None, &mut Progress::new(&mut |_, _| {})).unwrap();
    locales.commit();
    let mut cfg = EmbarkConfig::new(1702, 2, &db.vanilla);
    cfg.game_mode = GameModeKind::Normal;
    let mut world = GameWorld::new_from_embark(&cfg, db.resources, db.crops, |_, _| {}).unwrap();
    world.finalize_camp_placement(world.initial_camp_cell().unwrap(), 0, 0);
    let guest = world.add_remote_player("访客".into(), "北镇".into(), world.kingdom, None).unwrap();
    let party = world.guest_roster(guest, 37);
    let cell = world.initial_camp_cell().unwrap();
    world.place_guest_camp(guest, cell, &party.loadout_key, party.guest_members(), None, 0).unwrap();
    let rules = &db.vanilla.tribute;
    world.town_mut(guest).scores.buildings = rules.threshold[1] + 1;
    world.step_campaigns(0.0);
    world.sim_time += rules.check_hours * sh_sim::calendar::SIM_SECONDS_PER_HOUR;
    world.step_campaigns(0.0);
    world.step_campaigns(0.0);
    let offer = world.tribute_bulletin(guest).unwrap_or_else(|| panic!("{}", world.tribute_status(guest))).id;
    let shared = world.push_bulletin(BulletinKind::Alert, "敌袭".into(), String::new(), None, Vec::new());
    let snapshot = |world: &GameWorld, owner| {
        let mut snap = super::build_full_snapshot(world);
        let mail = Mailbox::prepare(owner, &mut snap);
        (mail, snap.bulletins)
    };
    let (_, host) = snapshot(&world, 0);
    let (mut mail, initial) = snapshot(&world, guest);
    assert!(host.iter().all(|b| b.id != offer));
    assert!(initial.iter().any(|b| b.id == offer));
    world.apply_player_command(guest, PlayerCommand::HandleBulletin { bulletin_id: shared });
    world.apply_player_command(guest, PlayerCommand::ResolveBulletin { bulletin_id: offer, choice_idx: 0 });
    let next = mail.changes(&world, guest).unwrap().bulletins.unwrap();
    assert!(next.iter().all(|b| b.id != shared && b.id != offer));
    assert!(next.iter().any(|b| b.continued_from == Some(offer)));
    assert_eq!(next, snapshot(&world, guest).1);
    assert!(snapshot(&world, 0).1.iter().any(|b| b.id == shared));
    assert!(mail.changes(&world, guest).is_none());
}
