use super::JobId;

//低位保存在结构体里，只在实际写入更高编号时按需分配额外的字。
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct JobSet {
    first: u64,
    more: Vec<u64>,
}

impl JobSet {
    //返回本次是否首次记录该职业。
    pub fn insert(&mut self, job: JobId) -> bool {
        let word = job.index() / 64;
        let bit = 1u64 << (job.index() % 64);
        let entry = if word == 0 { &mut self.first } else {
            if self.more.len() < word { self.more.resize(word, 0); }
            &mut self.more[word - 1]
        };
        let changed = *entry & bit == 0;
        *entry |= bit;
        changed
    }

    //编号不存在时无需分配。
    pub fn contains(&self, job: JobId) -> bool {
        let word = job.index() / 64;
        let bits = if word == 0 { self.first } else { self.more.get(word - 1).copied().unwrap_or_default() };
        bits & (1u64 << (job.index() % 64)) != 0
    }

    //派工可以在没有通知时跳过召回流程。
    pub fn is_empty(&self) -> bool { self.first == 0 && self.more.is_empty() }

    //复用扩展职业的通知缓冲区。
    pub fn clear(&mut self) {
        self.first = 0;
        self.more.clear();
    }
}
