use super::{Draft, Feedback, Kind, Tab, Worker, board, completed};
use std::{thread, time::{Duration, Instant}};

//一轮补充绑定审核时的版本，原有新反馈草稿在退出补充时恢复。
pub(super) struct Supplement {
    pub id: u64,
    pub revision: u64,
    pub kind: Kind,
    pub note: String,
    pub contact: String,
    pub original: Draft,
}

//只在本机提交过反馈时查收补充请求，网络工作不占用渲染线程。
#[derive(Default)]
pub(super) struct Reminders {
    waiting: bool,
    next: Option<Instant>,
    request: Worker<bool>,
}

impl Feedback {
    //启动和游戏过程中定时检查，连接失败时不打断当前游戏。
    pub fn poll_requests(&mut self) {
        if self.preset.ids.is_empty() { return; }
        let alerts = &mut self.reminders;
        if let Some(result) = completed(&mut alerts.request) {
            match result {
                Ok(waiting) => alerts.waiting = waiting,
                Err(e) => log::warn!("无法查询反馈补充请求：{e}"),
            }
        }
        let now = Instant::now();
        if alerts.request.is_some() || alerts.next.is_some_and(|t| now < t) { return; }
        let ids = self.preset.ids.clone();
        alerts.next = Some(now + Duration::from_secs(300));
        alerts.request = Some(thread::spawn(move || board::needs_info(ids)));
    }

    //提示一直保留到该玩家没有待补充的反馈。
    pub fn needs_info(&self) -> bool {
        self.reminders.waiting
    }

    //点击带提醒的入口直达本机待补充列表，快捷截图仍走原表单。
    pub fn open_center(&mut self) {
        self.open = true;
        if self.needs_info() && self.supplement.is_none() && self.issue.is_none() && self.upload.is_none() {
            self.tab = Tab::Mine;
            self.board.show_requests(&self.preset.ids);
        }
    }

    //补充不能改变原分类。
    pub(super) fn kind(&self) -> Kind {
        self.supplement.as_ref().map_or(self.preset.kind, |s| s.kind)
    }

    //旧版只留有编号，首次补充仍需提供原联系方式。
    pub(super) fn needs_contact(&self) -> bool {
        self.supplement.as_ref().is_none_or(|s| !self.preset.receipts.contains_key(&s.id))
    }

    //有回执时不再发送或展示联系方式。
    pub(super) fn contact(&self) -> &str {
        match &self.supplement {
            None => &self.preset.contact,
            Some(s) => &s.contact,
        }
    }

    //独立草稿防止把已有反馈表单中的图片或存档带到另一条反馈。
    pub(super) fn begin_supplement(&mut self, mut s: Supplement) {
        if !self.preset.receipts.contains_key(&s.id) {
            s.contact.clone_from(&self.preset.contact);
        }
        s.original = std::mem::take(&mut self.draft);
        self.supplement = Some(s);
        self.tab = Tab::Form;
        self.preview = false;
        self.notice.clear();
        self.load_log();
    }

    //放弃本轮补充只影响本机草稿。
    pub(super) fn cancel_supplement(&mut self) {
        self.draft = self.supplement.take().unwrap().original;
        self.preview = false;
        self.tab = Tab::Mine;
        self.notice.clear();
        self.load_log();
        self.board.refresh(Some(&self.preset.ids), 0);
    }
}
