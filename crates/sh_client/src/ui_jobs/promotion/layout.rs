use egui::{Vec2, vec2};
use sh_sim::{Citizen, GameWorld, JobId};

use super::LABEL_H;

const MIN_STEP_X: f32 = 58.0;
const MAX_STEP_X: f32 = 152.0;
const MIN_STEP_Y: f32 = 108.0;
const MAX_STEP_Y: f32 = 152.0;
const PAD_X: f32 = 48.0;
const PAD_TOP: f32 = 46.0;
const PAD_BOTTOM: f32 = 64.0;

//节点以同级间距为横坐标单位，从底部工人向上展开。
pub(super) struct Node {
    pub(super) job: JobId,
    pub(super) parent: Option<JobId>,
    x: f32,
    depth: usize,
}

//保存树画布尺寸、节点相对坐标与横向步距，分支多或窄屏时自动启用滚动。
pub(super) struct TreeLayout {
    pub(super) nodes: Vec<(Node, Vec2)>,
    pub(super) canvas_size: Vec2,
    pub(super) step_x: f32,
    pub(super) scroll_axes: [bool; 2],
}

//先按展开顺序给叶子排位，再从叶子向根节点居中。层数增加时不会消耗调用栈。
fn branches(children: &[Vec<JobId>]) -> Vec<Node> {
    let mut stack = vec![(JobId::Worker, None, 0)];
    let mut nodes = Vec::with_capacity(children.len());
    let mut positions = vec![0.0; children.len()];
    let mut last = None;
    let mut x = 0.0;
    while let Some((job, parent, depth)) = stack.pop() {
        if children[job.index()].is_empty() {
            if !nodes.is_empty() && last.is_some() { x += if last == parent { 1.0 } else { 1.1 }; }
            positions[job.index()] = x;
            last = parent;
        }
        nodes.push(Node { job, parent, x: 0.0, depth });
        for &child in children[job.index()].iter().rev() { stack.push((child, Some(job), depth + 1)); }
    }
    for node in nodes.iter_mut().rev() {
        let list = &children[node.job.index()];
        if let (Some(first), Some(last)) = (list.first(), list.last()) {
            positions[node.job.index()] = (positions[first.index()] + positions[last.index()]) * 0.5;
        }
        node.x = positions[node.job.index()];
    }
    nodes
}

//职业顺序和父级取自居民所属王国，保证最小节点间距并在超出视口时交由滚动区承载。
pub(super) fn layout(world: &GameWorld, citizen: &Citizen, view_size: Vec2, bar: f32) -> TreeLayout {
    let mut children = vec![Vec::new(); world.workshops.len()];
    let profile = world.kingdom_profile(citizen.owner);
    let mut ordered: Vec<_> = JobId::all(&world.resources).filter_map(|job| {
        let def = world.job_definition(citizen.owner, job)?;
        //派系分支排在通用职业之前，职业列表和横向滚动树的首屏都能看到。
        let exclusive = profile.is_some_and(|p| p.exclusive_jobs.contains(&def.job_alias));
        (citizen.allows_job(job, &world.resources) && def.display_order > 0)
            .then_some((job, (!exclusive, def.display_order)))
    }).collect();
    ordered.sort_by_key(|&(_, order)| order);
    for (job, _) in ordered {
        if let Some((parent, _)) = world.promotion_parent(citizen, job) {
            children[parent.index()].push(job);
        }
    }
    let nodes = branches(&children);
    let min_x = nodes.iter().map(|n| n.x).fold(f32::INFINITY, f32::min);
    let max_x = nodes.iter().map(|n| n.x).fold(f32::NEG_INFINITY, f32::max);
    let span_x = (max_x - min_x).max(0.0);
    let max_depth = nodes.iter().map(|n| n.depth).max().unwrap_or(0);

    //按节点最小间距决定滚动方向，再在剩余空间内排版，避免横向滚动条挤出一条空的纵向滚动区。
    let minimum = vec2(span_x * MIN_STEP_X + PAD_X * 2.0, max_depth as f32 * MIN_STEP_Y + PAD_TOP + PAD_BOTTOM);
    let scroll_axes = crate::ui_game_skin::scroll_axes(minimum, view_size, bar);
    let view_size = view_size - vec2(f32::from(scroll_axes[1]), f32::from(scroll_axes[0])) * bar;
    let step_x = if span_x > 0.0 {
        ((view_size.x - PAD_X * 2.0) / span_x).clamp(MIN_STEP_X, MAX_STEP_X)
    } else {
        MIN_STEP_X
    };
    let step_y = if max_depth > 0 {
        ((view_size.y - PAD_TOP - PAD_BOTTOM) / max_depth as f32).clamp(MIN_STEP_Y, MAX_STEP_Y)
    } else {
        MIN_STEP_Y
    };

    let content_w = span_x * step_x;
    let content_h = max_depth as f32 * step_y;
    let canvas_w = view_size.x.max(content_w + PAD_X * 2.0);
    let canvas_h = view_size.y.max(content_h + PAD_TOP + PAD_BOTTOM);
    let origin_x = (canvas_w - content_w) * 0.5;
    let origin_y = ((canvas_h - content_h) * 0.5 - LABEL_H * 0.35).max(PAD_TOP);

    let placed = nodes.into_iter().map(|n| {
        let pos = vec2(
            origin_x + (n.x - min_x) * step_x,
            origin_y + (max_depth - n.depth) as f32 * step_y,
        );
        (n, pos)
    }).collect();
    TreeLayout {
        nodes: placed,
        canvas_size: vec2(canvas_w, canvas_h),
        step_x,
        scroll_axes,
    }
}
