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
    //首包与后续增量使用相同的归属规则，保留所有公共公告。
    pub(super) fn prepare(pid: PlayerId, snap: &mut WorldSnapshotPacket) -> Self {
        snap.bulletins.retain(|b| b.recipient.is_none_or(|owner| owner == pid));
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
        let notices = world.bulletins.iter().filter(|b| b.recipient.is_none_or(|owner| owner == pid));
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
