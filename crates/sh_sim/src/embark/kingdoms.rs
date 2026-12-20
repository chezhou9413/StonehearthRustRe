use sh_assets::i18n as lang;
use sh_assets::i18n::ExpectText as _;
use super::{BiomeKind, CitizenRace, EmbarkConfig, KingdomKind, VanillaData};
use sh_assets::vanilla::kingdoms::{Kingdom, Race};

impl From<Race> for CitizenRace {
    //将可选种族转换成开局、移民和居民渲染共用的类型。
    fn from(value: Race) -> Self {
        match value {
            Race::Human => Self::Human,
            Race::Rabbit => Self::Rabbit,
            Race::Goblin => Self::Goblin,
            Race::Orc => Self::Orc,
        }
    }
}

impl KingdomKind {
    //网络只传递选项编号，基础王国和扩展编号由房主拆分。
    pub fn resolve(slot: u8, data: Option<&VanillaData>) -> Option<(Self, Option<u8>)> {
        if let Some(&k) = Self::ALL.get(slot as usize) { return Some((k, None)); }
        let index = slot - Self::ALL.len() as u8;
        let d = data?.kingdoms.get(index as usize)?;
        Some((Self::ALL[d.base as usize], Some(index)))
    }

    //故事书、快速开局与客机按相同顺序列出王国。
    pub fn choices<'a>(data: &'a VanillaData) -> impl Iterator<Item = &'a str> {
        Self::ALL.into_iter().map(|k| -> &'a str { k.short_label() }).chain(data.kingdoms.iter().map(|p| lang::label(&p.name)))
    }
}

impl EmbarkConfig {
    //名册重掷不借用原配置，允许推进开局随机序列。
    pub fn profile<'a>(&self, data: &'a VanillaData) -> Option<&'a Kingdom> {
        self.kingdom_profile.map(|slot| &data.kingdoms[slot as usize])
    }

    //同一基础王国可以派生多个独立的开局选项。
    pub fn kingdom_slot(&self) -> usize {
        self.kingdom_profile.map_or(self.kingdom as usize, |i| i as usize + KingdomKind::ALL.len())
    }

    //选址和物资页面使用实际派系名。
    pub fn kingdom_name<'a>(&self, data: &'a VanillaData) -> &'a str {
        self.profile(data).map_or(self.kingdom.short_label(), |p| lang::label(&p.name))
    }

    //卡片推荐群系和首次选择时跳转的群系始终相同。
    pub fn home_biome(&self, data: &VanillaData) -> BiomeKind {
        self.profile(data).map_or_else(|| self.kingdom.preferred_biome(), |p| p.biome)
    }

    //重选王国可保留已选地图，首次选择则转到本派系的家园。
    pub fn select_kingdom(&mut self, slot: usize, data: &VanillaData, keep_map: bool) {
        let (kingdom, profile) = KingdomKind::resolve(slot as u8, Some(data)).expect_text("sim.embark.options_verified_kingdom_directory");
        if !keep_map {
            let biome = profile.map_or_else(|| kingdom.preferred_biome(), |n| data.kingdoms[n as usize].biome);
            self.select_biome(biome);
            self.starting_season = data.ecology.biome(biome).default_starting_season;
        }
        self.choose_party(kingdom, profile, Some(data));
    }
}

impl crate::GameWorld {
    //有独立开局的派系只使用自己的标识匹配事件。
    pub fn kingdom_id(&self, owner: u8) -> Option<&str> {
        if let Some(k) = self.kingdom_profile(owner) { return Some(&k.id); }
        let index = self.player_kingdom(owner) as usize;
        Some(&self.resources.vanilla.as_ref()?.ecology.kingdoms[index].kingdom_uri)
    }

    //联机城镇各自保留所选派系，来访居民仍按所属城镇结算。
    pub fn kingdom_profile(&self, owner: u8) -> Option<&Kingdom> {
        let slot = self.players.iter().find(|p| p.player_id == owner)?.kingdom_profile?;
        self.resources.vanilla.as_ref()?.kingdoms.get(slot as usize)
    }
}
