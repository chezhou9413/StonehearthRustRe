use crate::GameWorld;

impl GameWorld {
    //读档或整批替换家具后，按实际占用恢复居民和旅客的床椅预约。
    pub(crate) fn rebuild_fixture_occupants(&mut self) {
        let users = &mut self.spatial.occupied_fixtures;
        users.clear();
        for (i, f) in self.furniture.iter().enumerate() {
            if let Some(id) = f.occupant_citizen { users.insert(id, i); }
        }
    }

    //家具按原顺序移除，只调整受影响的使用者。
    pub(crate) fn remove_fixture_occupant(&mut self, removed: usize) {
        self.spatial.occupied_fixtures.retain(|_, i| {
            if *i == removed { return false; }
            if *i > removed { *i -= 1; }
            true
        });
    }

    //救援者放下伤员时将床位直接交给对方。
    pub(crate) fn occupy_fixture(&mut self, i: usize, id: u32) {
        let users = &mut self.spatial.occupied_fixtures;
        if let Some(prev) = self.furniture[i].occupant_citizen.replace(id) {
            users.remove(&prev);
        }
        users.insert(id, i);
    }

    //换床或改道只能释放原预约，避免误清已交接的床。
    pub(crate) fn release_fixture(&mut self, id: u32, expected: Option<u32>) {
        let users = &mut self.spatial.occupied_fixtures;
        let Some(&i) = users.get(&id) else { return };
        let f = &mut self.furniture[i];
        if expected.is_some_and(|fid| fid != f.id) { return; }
        f.occupant_citizen = None;
        users.remove(&id);
    }
}
