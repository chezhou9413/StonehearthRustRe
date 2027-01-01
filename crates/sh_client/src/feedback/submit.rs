use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};

impl Feedback {
    //预览和提交使用相同的公开描述。
    fn public_text(&self) -> String {
        let p = &self.preset;
        let mut description = self.draft.description.trim().to_owned();
        if self.supplement.is_none() && p.kind == Kind::Mod && !p.related.is_empty() { description = format!("[{}] {description}",p.related); }
        description
    }

    //只生成公示文本，预览时不重复编码模组或复制日志。
    pub(super) fn summary(&self) -> String {
        format!("[{}] v{}\n\n{}",self.kind().label(),env!("CARGO_PKG_VERSION"),self.public_text())
    }

    //版本和模组清单仅取自已加载内容，排除信任配置和本机路径。
    pub(super) fn report(&self, assets:&AssetDatabase) -> Report {
        let supplement = self.supplement.as_ref().map(|s| report::Target {
            id: s.id, revision: s.revision, receipt: self.preset.receipts.get(&s.id).cloned(),
        });
        Report {
            remember_receipt: true, supplement,
            nonce:String::new(), kind:self.kind(), version:env!("CARGO_PKG_VERSION"), description:self.public_text(),
            contact:self.contact().trim().to_owned(), environment:self.environment.clone().unwrap_or_default(),
            previous:self.draft.previous, log:self.log.clone(),
            mods:serde_json::to_vec_pretty(&assets.resources.active_mods).unwrap(),
        }
    }

    //同一草稿超时后沿用提交标识，编辑过的内容作为新请求。
    pub(super) fn submit(&mut self, assets:&AssetDatabase, source:&Source) -> Result<(),String> {
        let mut report = self.report(assets);
        if self.draft.description.trim().is_empty() {
            if self.supplement.is_none() { return Err(tr("ui.feedback.required").into()); }
            if self.draft.attachments.is_empty() && self.draft.frame.is_none() && !self.draft.live
                && self.draft.slot.is_empty() && !self.draft.checked.contains(&true) {
                return Err(tr("ui.feedback.supplement_required").into());
            }
        }
        let c = &report.contact;
        let qq = (5..=12).contains(&c.len()) && c.bytes().all(|b|b.is_ascii_digit()) && !c.starts_with('0');
        let mail = c.split_once('@').is_some_and(|(a,b)| !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.') && !b.contains('@'));
        if self.needs_contact() && (!(qq || mail) || c.len()>254 || c.chars().any(char::is_whitespace)
            || report.description.to_lowercase().contains(&c.to_lowercase())) {
            return Err(tr("ui.feedback.invalid_contact").into());
        }
        if !self.draft.slot.is_empty() && source.saving { return Err(tr("ui.feedback.busy_save").into()); }
        let mut h = DefaultHasher::new();
        (&report.supplement,&report.description,c,report.kind,self.draft.previous,&self.draft.attachments,&self.draft.slot,self.draft.live,self.draft.checked).hash(&mut h);
        let signature = h.finish();
        if self.draft.nonce.as_ref().is_none_or(|n|n.0!=signature) {
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
            let n = u128::from_le_bytes(bytes);
            self.draft.nonce = Some((signature,format!("{n:032x}")));
        }
        report.nonce.clone_from(&self.draft.nonce.as_ref().unwrap().1);
        let save = if self.draft.live {
            let world = source.world.ok_or(tr("ui.feedback.no_live"))?;
            Some(Save::Live(Box::new(sh_sim::save::prepare_save_payload(world, "feedback", false))))
        } else if self.draft.slot.is_empty() { None } else { Some(Save::Slot(source.root.to_owned(),self.draft.slot.clone())) };
        let diagnostics = self.available.iter().zip(self.draft.checked).filter(|(_,on)|*on)
            .flat_map(|(m,_)|m.as_ref().unwrap().paths.clone()).collect();
        self.progress = Arc::default();
        let work = Upload { report, attachments:self.draft.attachments.clone(), frame:self.draft.frame.as_ref().map(|f|f.data.clone()),
            save, diagnostics, progress:self.progress.clone() };
        let mut preset = self.preset.clone();
        self.notice.clear();
        self.upload = Some(thread::spawn(move || {
            let receipt = work.report.nonce.clone();
            let number = work.send().map_err(|e|e.to_string())?;
            preset.contact = preset.contact.trim().to_owned();
            preset.receipts.entry(number).or_insert(receipt);
            preset.ids.retain(|&id| id != number);
            preset.ids.insert(0,number);
            preset.ids.truncate(100);
            preset.receipts.retain(|id,_| preset.ids.contains(id));
            let warning = preset.write().err().map(|e|e.to_string());
            Ok((number,preset,warning))
        }));
        Ok(())
    }
}
