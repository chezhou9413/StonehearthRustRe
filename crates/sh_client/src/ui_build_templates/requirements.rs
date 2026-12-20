use sh_assets::i18n as lang;
use std::collections::BTreeMap;

use sh_assets::AssetDatabase;
use sh_assets::building_template::CompiledBlueprint;
use sh_sim::storage::ItemQuality;
use sh_sim::{FixtureSupply, ResourceId};

//模板预计算的配件需求汇总。
#[derive(Clone, Debug, Default)]
pub(super) struct Requirements {
    pub(super) lines: Vec<Line>,
}

//单项配件的分品质需求与检索缓存。
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub(super) item: Option<ResourceId>,
    pub(super) name: String,
    pub(super) needs: [u32; 5],
    search: String,
}

impl Requirements {
    //按规范路径归并蓝图配件，预计算各品质档需求与检索文本。
    pub(super) fn compile(assets: &AssetDatabase, bp: &CompiledBlueprint) -> Self {
        let mut grouped: BTreeMap<&str, Line> = BTreeMap::new();
        for fixture in &bp.fixtures {
            let slot = FixtureSupply::quality_slot(fixture.quality);
            let item = assets.resources.find(&fixture.uri);
            let (uri, name) = if let Some(id) = item {
                let def = assets.resources.get(id);
                (def.uri.as_str(), def.display_name.as_str())
            } else {
                (fixture.uri.as_str(), fixture.uri.as_str())
            };
            let line = grouped.entry(uri).or_insert_with(|| Line {
                item, name: name.to_owned(), needs: [0; 5], search: String::new(),
            });
            line.needs[slot] += 1;
        }
        let lines = grouped.into_iter().map(|(uri, mut line)| {
            line.search = build_search(&line.name, uri, &line.needs);
            line
        }).collect();
        Self { lines }
    }

    //判断任意配件行的检索文本是否包含已转小写的关键词。
    pub(super) fn matches(&self, term: &str) -> bool {
        self.lines.iter().any(|line| line.search.contains(term))
    }

    //按行统计当前库存下各品质档合计缺少的配件数量。
    pub(super) fn missing(&self, stock: &FixtureSupply) -> u32 {
        self.lines.iter().map(|line| match line.item {
            Some(id) => stock.design_shortage(id, &line.needs),
            None => line.needs.iter().sum(),
        }).sum()
    }
}

impl Line {
    //未识别的配件仍保留在清单中，库存按零计算。
    pub(super) fn available(&self, stock: &FixtureSupply) -> [u32; 5] {
        self.item.map_or([0; 5], |id| stock.for_design(id, &self.needs))
    }
}

//拼接显示名、资源路径与实际需求的品质标签并统一转小写。
fn build_search(name: &str, uri: &str, needs: &[u32; 5]) -> String {
    let mut text = String::new();
    text.push_str(name);
    if uri != name {
        text.push(' ');
        text.push_str(uri);
    }
    if needs[0] > 0 {
        text.push_str(lang::tr("ui.build_templates.any_quality_2"));
    }
    for (i, &count) in needs.iter().enumerate().skip(2) {
        if count > 0 {
            text.push(' ');
            text.push_str(ItemQuality::from_u8(i as u8).label());
        }
    }
    text.to_lowercase()
}
