use egui::Ui;
use sh_sim::{Citizen, CitizenTask, GameWorld};

use crate::ui::SelectedTarget;

//提示当前动作和吃完这份餐食后的饱腹度，按体质换算到居民面板使用的百分比。
pub(super) fn describe(ui: &mut Ui, world: &GameWorld, c: &Citizen, text: &str, progress: Option<f32>) {
    ui.strong(text);
    if let Some(p) = progress { ui.label(format!("当前动作 {:.0}%", p * 100.0)); }
    let rules = world.resources.meal_rules();
    if let CitizenTask::Eat { food, item_quality, chair_id, .. } = c.task
        && let Some(gain) = c.meal_gain(rules)
    {
        let seat = if chair_id.is_some() { "座椅用餐" } else { "席地用餐" };
        let expected = (100.0 * (c.food_energy + gain) / c.max_food_energy(rules)).clamp(0.0, 100.0);
        if let Some(kind) = food { ui.label(world.resources.get(kind).serving_name()); }
        ui.label(format!("{seat} · {}品质", item_quality.label()));
        ui.label(format!("饱腹度 {:.0}% → 预计 {:.0}%", c.food_percent(rules), expected));
    } else if c.carrying.is_some() {
        ui.label(format!("手中还有 {} 份 · {}品质", c.carrying_food.portions, c.carrying_quality.label()));
    }
}

//按实体编号复核取餐点或座位，实体消失后不再导航到旧位置。
pub(super) fn destination(
    world: &GameWorld,
    c: &Citizen,
) -> Option<(glam::Vec3, Option<SelectedTarget>, &'static str)> {
    let cell_center = |cell: glam::IVec3| cell.as_vec3() + glam::Vec3::new(0.5, 0.0, 0.5);
    match c.task {
        CitizenTask::SeekFood {
            food_cell,
            food_item_id,
            container,
            resource,
        } => {
            if c.carrying.is_some() {
                return (!c.path.is_empty()).then(|| {
                    (cell_center(food_cell), None, "点击定位分餐点")
                });
            }
            if let Some(id) = food_item_id {
                world
                    .dropped_items
                    .iter()
                    .find(|d| {
                        d.id == id
                            && d.cell == food_cell
                            && Some(d.kind) == resource
                            && d.reserved_by == Some(c.id) && d.food.portions > 0 && !d.food.expired(world.tick_count)
                    })
                    .map(|d| (d.pos, Some(SelectedTarget::DroppedItem(d.id)), "点击定位并选中食物"))
            } else if let Some((id, _)) = container {
                world
                    .furniture
                    .iter()
                    .find(|f| f.id == id && f.cell == food_cell && f.built && !f.should_restock && f.owner == c.owner)
                    .map(|f| (f.pos, Some(SelectedTarget::Furniture(f.id)), "点击定位并选中仓柜"))
            } else if resource.is_none() {
                Some((cell_center(food_cell), None, "点击定位营地"))
            } else {
                None
            }
        }
        CitizenTask::Eat { chair_id, .. } => match chair_id {
            Some(id) => world
                .furniture
                .iter()
                .find(|f| f.id == id && f.built && f.owner == c.owner)
                .map(|f| (f.pos, Some(SelectedTarget::Furniture(f.id)), "点击定位并选中座椅")),
            None => c
                .path
                .back()
                .copied()
                .map(|cell| (cell_center(cell), None, "点击定位就餐空地")),
        },
        _ => None,
    }
}
