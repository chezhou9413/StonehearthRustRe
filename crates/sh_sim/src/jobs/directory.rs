use super::JobId;
use sh_assets::{defs::ResourceCatalog, vanilla::jobs::JobCatalog};

impl JobId {
    //保留目录下标和高频使用的职业属性，派工时无需查字符串表。
    fn extension(i: usize, crafter: bool, combat: bool) -> Self {
        Self::Extension { slot: Self::ALL.len() + i, crafter, combat }
    }

    //进度、工坊与界面按本次加载得到的实际职业数分配。
    pub fn count(resources: &ResourceCatalog) -> usize {
        Self::ALL.len() + resources.vanilla.as_ref().map_or(0, |v| v.jobs.extensions.len())
    }

    //对外只接受已登记的职业编号。
    pub fn from_index(resources: &ResourceCatalog, i: usize) -> Option<Self> {
        if let Some(job) = Self::ALL.get(i) { return Some(*job); }
        let n = i - Self::ALL.len();
        let (_, craft, combat) = resources.vanilla.as_ref()?.jobs.extensions.get(n)?;
        Some(Self::extension(n, *craft, *combat))
    }

    //枚举城镇的已登记职业，空闲槽位不进入界面或生产调度。
    pub fn all(resources: &ResourceCatalog) -> impl Iterator<Item = Self> + '_ {
        Self::ALL.into_iter().chain(resources.vanilla.iter().flat_map(|v| v.jobs.extensions.iter().enumerate())
            .map(|(n, (_, craft, combat))| Self::extension(n, *craft, *combat)))
    }

    //按合并后的职业表登记兼任工匠的原有职业，热路径不再查询字符串。
    fn added_workshops(resources: &ResourceCatalog) -> u32 {
        let Some(data) = resources.vanilla.as_ref() else { return 0 };
        let jobs = &data.jobs;
        *jobs.added_workshops.get_or_init(|| {
            let mut mask = 0;
            for job in Self::ALL {
                if !Self::CRAFTERS.contains(&job) && jobs.by_kingdom.iter().any(|book|
                    book.get(job.vanilla_alias()).is_some_and(|def| def.recipe_list_path.is_some())) {
                    mask |= 1 << job.index();
                }
            }
            mask
        })
    }

    //纯扩展职业和兼任生产的原有职业均需出现在工坊目录中。
    pub fn has_extra_workshops(resources: &ResourceCatalog) -> bool {
        Self::added_workshops(resources) != 0 ||
            resources.vanilla.as_ref().is_some_and(|v| !v.jobs.extra_crafters.is_empty())
    }

    //派工与工坊界面遵循同一个职业目录。
    pub fn is_crafter(self, resources: &ResourceCatalog) -> bool {
        if let Self::Extension { crafter, .. } = self { return crafter; }
        Self::CRAFTERS.contains(&self) || Self::added_workshops(resources) & (1 << self.index()) != 0
    }

    //保留默认职业排序，按编号追加新工坊。
    pub fn crafters(resources: &ResourceCatalog) -> impl Iterator<Item = Self> + Clone + use<> {
        let extra = resources.vanilla.as_ref().map(|v| &v.jobs.extra_crafters)
            .filter(|rows| !rows.is_empty()).cloned();
        let n = extra.as_ref().map_or(0, |rows| rows.len());
        let mut mask = Self::added_workshops(resources);
        let added = std::iter::from_fn(move || {
            if mask == 0 { return None; }
            let index = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            Some(Self::ALL[index])
        });
        Self::CRAFTERS.into_iter().chain(added).chain((0..n).map(move |i| {
            let (slot, combat) = extra.as_ref().unwrap()[i];
            Self::extension(slot, true, combat)
        }))
    }

    //职业树、配方与外部回调始终使用完整别名。
    pub fn catalog_alias(self, jobs: &JobCatalog) -> &str {
        if let Self::Extension { .. } = self {
            return self.index().checked_sub(Self::ALL.len()).and_then(|i| jobs.extensions.get(i))
                .map_or("", |row| row.0.as_str());
        }
        self.vanilla_alias()
    }

    //内置职业可直接返回别名，扩展职业从加载的目录查找。
    pub fn alias(self, resources: &ResourceCatalog) -> &str {
        if !matches!(self, Self::Extension { .. }) { return self.vanilla_alias(); }
        resources.vanilla.as_ref().map_or("", |v| self.catalog_alias(&v.jobs))
    }

    //完整标识不会把不同命名空间的同名职业合并。
    pub fn by_alias(resources: &ResourceCatalog, alias: &str) -> Option<Self> {
        if let Some(job) = Self::ALL.into_iter().find(|job| job.vanilla_alias() == alias) { return Some(job); }
        let jobs = &resources.vanilla.as_ref()?.jobs;
        let i = jobs.extensions.binary_search_by(|row| row.0.as_str().cmp(alias)).ok()?;
        Self::from_index(resources, Self::ALL.len() + i)
    }
}
