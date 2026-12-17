use serde::{Deserialize, Serialize};

use super::{ResourceId, ThoughtEntry};

//同一种想法按进食先后保存各份菜，独立到期。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MealServing {
    pub food: ResourceId,
    pub remaining_hours: f32,
}

//只有本餐的最新口味可以替换，制作品质不受用餐时间窗影响。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MealMemory {
    pub(crate) taste: Option<(u8, f32)>,
    pub servings: Vec<MealServing>,
}

impl ThoughtEntry {
    //叠满后淘汰最早一份，保留其他菜的原有到期时间。
    pub(crate) fn record_serving(&mut self, food: ResourceId, taste: Option<(u8, f32)>) {
        let memory = self.meal.get_or_insert_with(Box::default);
        if memory.servings.len() == usize::from(self.stacks) {
            memory.servings.remove(0);
        }
        memory.servings.push(MealServing { food, remaining_hours: self.remaining_hours });
        memory.taste = taste;
    }

    //续餐时只撤销这一餐的口味一层，较差的续盘只延长比较时间。
    pub(crate) fn continue_meal(&mut self, replace: bool, hours: f32) -> bool {
        let Some(memory) = &mut self.meal else { return true };
        let Some((_, left)) = &mut memory.taste else { return true };
        if !replace {
            *left = hours;
            return true;
        }
        memory.taste = None;
        memory.servings.pop();
        self.sync_servings();
        self.stacks > 0
    }

    //用餐窗口和各份菜带来的心情效果分别计时。
    pub(super) fn age_meal(&mut self, hours: f32) {
        let memory = self.meal.as_mut().unwrap();
        if let Some((_, remaining)) = &mut memory.taste {
            *remaining -= hours;
            if *remaining <= 0.0 { memory.taste = None; }
        }
        memory.servings.retain_mut(|s| {
            s.remaining_hours -= hours;
            s.remaining_hours > 0.0
        });
        self.sync_servings();
    }

    //列表行显示总分及最后一份到期的时间。
    fn sync_servings(&mut self) {
        let servings = &self.meal.as_ref().unwrap().servings;
        self.remaining_hours = servings.last().map_or(0.0, |s| s.remaining_hours);
        if servings.len() != usize::from(self.stacks) {
            let single = self.mood_delta / i32::from(self.stacks);
            self.stacks = servings.len() as u8;
            self.mood_delta = single * i32::from(self.stacks);
        }
    }
}
