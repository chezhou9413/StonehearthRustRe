use sh_assets::i18n as lang;
use glam::IVec3;
use sh_assets::building_template::GridTransform;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

//房间由同层相邻四个楼板格之间的方格组成。相邻房间占不同方格，边界只落一行体素。
#[derive(Clone, Debug, Default)]
pub(super) struct Layout {
    pub tiles: HashMap<IVec3, u32>,
    pub walls: Vec<Wall>,
    pub stairs: HashMap<u32, super::stairs::Flight>,
    pub portal_fill: HashMap<IVec3, super::draft::DraftVoxel>,
}

pub(super) use sh_assets::building_template::design::Wall;

//同一根柱由相交墙段中最高的一段决定，转角的两条法线一起用于剖视。
#[derive(Clone, Copy)]
pub(super) struct Post {
    pub index: usize,
    pub pillar: bool,
    pub normal: IVec3,
}

impl Layout {
    //墙线重建后用归属、方向和重合长度找回选区。原墙在新交点处分段时保留两侧。
    pub fn matching_segments(&self, owner: u32, edge: &Wall, selected: &mut Vec<usize>) {
        for (index, w) in self.walls.iter().enumerate() {
            if w.belongs(owner) && w.step() == edge.step() && w.a.y == edge.a.y
                && (w.a - edge.a).dot(edge.normal) == 0
                && (w.b.min(edge.b) - w.a.max(edge.a)).dot(w.step()) > 0
                && !selected.contains(&index)
            {
                selected.push(index);
            }
        }
    }

    //将方格还原为楼板顶点。公用边缘由较早绘制的房间供料。
    pub fn floors(&self, y: i32) -> HashMap<IVec3, u32> {
        let mut out = HashMap::new();
        for (&p, &id) in &self.tiles {
            if p.y != y { continue; }
            for v in [p, p + IVec3::X, p + IVec3::Z, p + IVec3::X + IVec3::Z] {
                let old = out.entry(v - IVec3::Y).or_insert(id);
                *old = id.min(*old);
            }
        }
        out
    }

    //每个平面位置只保留一根实际墙柱，按高度和房号确定归属，避免重复计费与顺序抖动。
    pub fn posts(&self, y: i32) -> HashMap<IVec3, Post> {
        let rank = |w: &Wall, p: IVec3| (
            w.height,
            std::cmp::Reverse(w.owner),
            w.peer.is_some(),
            p == w.a,
            w.a.x, w.a.z, w.b.x, w.b.z, w.normal.x, w.normal.z,
        );
        let mut posts = HashMap::<IVec3, Post>::new();
        for (i, w) in self.walls.iter().enumerate().filter(|(_, w)| w.a.y == y) {
            for p in w.feet() {
                let entry = posts.entry(p).or_insert(Post { index: i, pillar: false, normal: IVec3::ZERO });
                entry.pillar |= p == w.a || p == w.b;
                entry.normal += w.view_normal.unwrap_or(w.normal);
                if rank(w, p) > rank(&self.walls[entry.index], p) { entry.index = i; }
            }
        }
        for post in posts.values_mut() {
            post.normal = post.normal.clamp(-IVec3::ONE, IVec3::ONE);
        }
        posts
    }

    //从改动层的房间边缘提取朝向和邻室。先按轴线排序，再合并相邻的单位边。
    pub fn outline(&mut self, y: i32, hint: &Wall) {
        self.outline_with_origins(y, hint, &HashMap::new());
    }

    //按原结构号映射恢复拆出房间的墙体材质与高度，并保持等高共墙的可见侧不翻转。
    pub fn outline_with_origins(&mut self, y: i32, hint: &Wall, origins: &HashMap<u32, u32>) {
        let mut edges = BTreeMap::new();
        for (&p, &owner) in self.tiles.iter().filter(|(p, _)| p.y == y) {
            for n in [IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z] {
                let peer = self.tiles.get(&(p + n)).copied();
                if peer.is_some_and(|id| id <= owner) { continue; }
                let q = p + n.max(IVec3::ZERO);
                let key = if n.x != 0 { (0, q.x, q.z) } else { (1, q.z, q.x) };
                edges.insert(key, (q, n, owner, peer));
            }
        }
        let mut old = Vec::new();
        self.walls.retain_mut(|w| {
            if w.free || w.a.y != y { return true; }
            if let Some(other) = w.take_peer() { old.push((other, false)); }
            old.push((w.clone(), true));
            false
        });
        //两段共用的端点保留分段柱。原先仅一段的末端可随相邻房间伸长。
        let starts: HashSet<_> = old.iter().map(|(w, _)| (w.a, w.step())).collect();
        let joints: HashSet<_> = old.iter().map(|(w, _)| (w.b, w.step())).filter(|k| starts.contains(k)).collect();
        let mut runs = Vec::<Wall>::new();
        for (p, normal, owner, peer) in edges.into_values() {
            let step = IVec3::new(normal.z.abs(), 0, normal.x.abs());
            if let Some(last) = runs.last_mut()
                && last.b == p && last.owner == owner && last.peer == peer && last.normal == normal
                && !joints.contains(&(p, step))
            {
                last.b += step;
                continue;
            }
            runs.push(Wall {
                a: p, b: p + step, normal, view_normal: None, owner, peer, peer_side: None,
                height: hint.height, brush: hint.brush.clone(), column: hint.column.clone(), free: false,
            });
        }
        let origin = |id| origins.get(&id).copied().unwrap_or(id);
        //两间房分别查找自己的原墙，延伸部分沿用本房间相邻墙的材质和高度。
        let restore = |run: &mut Wall| -> bool {
            let step = run.step();
            let owner = origin(run.owner);
            let previous = old.iter().filter(|(w, _)| w.owner == owner
                && w.step() == step && (run.a - w.a).dot(w.normal) == 0).filter_map(|(w, front)| {
                let overlap = (run.b.min(w.b) - run.a.max(w.a)).dot(step);
                (overlap > 0).then_some(((w.normal == run.normal, overlap, w.height, *front), (w, *front)))
            }).max_by_key(|&(key, _)| key).map(|(_, pair)| pair);
            let (source, front) = previous
                .or_else(|| old.iter().find(|(w, _)| w.owner == owner
                    && (w.contains(run.a) || w.contains(run.b))).map(|(w, _)| (w, false)))
                .or_else(|| old.iter().find(|(w, _)| w.owner == owner).map(|(w, _)| (w, false)))
                .unwrap_or((hint, false));
            run.height = source.height;
            run.view_normal = previous.and_then(|(w, _)| w.view_normal);
            run.brush.clone_from(&source.brush);
            run.column.clone_from(&source.column);
            front
        };
        for mut run in runs {
            let run_front = restore(&mut run);
            if let Some(mut other) = run.take_peer() {
                let other_front = restore(&mut other);
                if run.height == other.height && other_front && !run_front {
                    std::mem::swap(&mut run, &mut other);
                }
                run.join(other);
            }
            self.walls.push(run);
        }
    }

    //只合并同一条直线上的等高墙面，保留转角、邻室分界和共墙另一侧的高差。
    pub fn can_join(left: &Wall, right: &Wall) -> bool {
        left.b == right.a && left.a != left.b && right.a != right.b
            && left.normal == right.normal && left.height == right.height
            && left.view_normal == right.view_normal
            && left.free == right.free && (left.free || left.owner == right.owner)
            && left.peer == right.peer
            && left.peer_side.as_ref().map(|s| s.height) == right.peer_side.as_ref().map(|s| s.height)
    }

    //房间尺寸变化时撤掉同一房间多余的分段柱，不影响同层其他房间。
    pub fn merge_room_splits(&mut self, y: i32, affected: impl Fn(u32) -> bool) {
        let starts: HashMap<_, _> = self.walls.iter().enumerate()
            .filter(|(_, w)| !w.free && w.a.y == y && (affected(w.owner) || w.peer.is_some_and(&affected)))
            .map(|(i, w)| ((w.a, w.normal), i)).collect();
        let mut removed = HashSet::new();
        for i in 0..self.walls.len() {
            let w = &self.walls[i];
            if w.free || w.a.y != y || removed.contains(&(w.a, w.normal)) { continue; }
            while let Some(&j) = starts.get(&(self.walls[i].b, self.walls[i].normal))
                && Self::can_join(&self.walls[i], &self.walls[j])
            {
                let right = &self.walls[j];
                removed.insert((right.a, right.normal));
                self.walls[i].b = right.b;
            }
        }
        self.walls.retain(|w| w.free || !removed.contains(&(w.a, w.normal)));
    }

    //先取出变动的房间。平移允许调整邻室，旋转不能挤掉邻室的楼板。
    pub fn transform(
        &mut self,
        transforms: &HashMap<u32, GridTransform>,
        next_id: &mut u32,
    ) -> Result<(BTreeSet<i32>, HashMap<u32, u32>), &'static str> {
        let mut moved = Vec::new();
        let mut levels = BTreeSet::new();
        self.tiles.retain(|&p, id| {
            let Some(t) = transforms.get(id) else { return true };
            let dest = t.tile(p);
            levels.extend([p.y, dest.y]);
            moved.push((dest, *id));
            false
        });
        let mut clipped = HashSet::new();
        for (p, id) in moved {
            if let Some(other) = self.tiles.insert(p, id) {
                if transforms[&id].rotates() { return Err(lang::tr("client.build_editor.other_floor_will_covered_rotation")); }
                if transforms.contains_key(&other) { return Err(lang::tr("client.build_editor.two_adjacent_floors_will_move")); }
                clipped.insert(other);
            }
        }
        if !clipped.is_empty() {
            for id in self.tiles.values() { clipped.remove(id); }
            if !clipped.is_empty() { return Err(lang::tr("client.build_editor.other_room_will_fully_covered")); }
        }
        for (id, flight) in &mut self.stairs {
            if let Some(t) = transforms.get(id) { t.stairs(&mut flight.shape); }
        }
        let mut detached = Vec::new();
        let mut moved_fill = HashMap::with_capacity(self.portal_fill.len());
        for (p, mut v) in self.portal_fill.drain() {
            let t = transforms.get(&v.structure).copied().unwrap_or_default();
            let dest = t.point(p);
            v.wall = t.view(v.wall);
            if moved_fill.insert(dest, v).is_some() {
                return Err(lang::tr("client.build_editor.move_back_door_window_overlap"));
            }
        }
        self.portal_fill = moved_fill;
        for wall in &mut self.walls {
            let t = transforms.get(&wall.owner).copied().unwrap_or_default();
            if let Some(peer) = wall.peer {
                let other_t = transforms.get(&peer).copied().unwrap_or_default();
                if other_t != t && let Some(mut other) = wall.take_peer() {
                    other_t.wall(&mut other);
                    detached.push(other);
                }
            }
            t.wall(wall);
        }
        self.walls.extend(detached);
        let mut origins = HashMap::new();
        for &y in &levels {
            self.split_disconnected(y, next_id, &mut origins);
            if let Some(hint) = self.walls.iter().find(|w| !w.free && w.a.y == y).cloned() {
                self.outline_with_origins(y, &hint, &origins);
            }
        }
        Ok((levels, origins))
    }
}
