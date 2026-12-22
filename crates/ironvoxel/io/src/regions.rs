use crate::archive::Archive;
use ironvoxel::{MapId, stream::RegionKey};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

const FORMAT: Archive = Archive { magic: *b"IVRG", version: 1 };
pub type Revision = (RegionKey, u64);
type Header = (MapId, u64, Revision);

//每个存档在自己的目录中管理分区。文件名只由整数生成，读取时同时核对地图、种子和坐标。
#[derive(Clone)]
pub struct RegionStore {
    directory: PathBuf,
    map: MapId,
    seed: u64,
}

impl RegionStore {
    //每张地图都有独立的文件名空间，查询未探索区域不会创建空文件。
    pub fn new(root: &Path, map: MapId, seed: u64) -> Self {
        Self { directory: root.join(format!("map-{}", map.0)), map, seed }
    }

    //同一区域可有多个版本，版本零用于独立保存的编辑器地图。
    fn name((RegionKey([x, y, z]), revision): Revision) -> String {
        format!("r.{x}.{y}.{z}.{revision:016x}.ivregion")
    }

    //错误保留文件名和具体的读取阶段，不用重新生成覆盖损坏的区域。
    pub fn read<T: DeserializeOwned>(&self, revision: Revision) -> Result<T, String> {
        let file = self.directory.join(Self::name(revision));
        let error = |e| format!("{}  {e:?}", file.display());
        let (header, crc, body) = FORMAT.read_header::<Header>(&file).map_err(error)?;
        if header != (self.map, self.seed, revision) {
            return Err(format!("{}  区域标识与地图索引不一致", file.display()));
        }
        FORMAT.read_payload(body, crc).map_err(error)
    }

    //未产生过修改的区域由生成器直接创建。
    pub fn edits<T: DeserializeOwned>(&self, key: RegionKey) -> Result<Option<T>, String> {
        let revision = (key, 0);
        let file = self.directory.join(Self::name(revision));
        if !file.try_exists().map_err(|e| format!("{}  {e}", file.display()))? {
            return Ok(None);
        }
        self.read(revision).map(Some)
    }

    //原子提交独立区域，写盘失败时保留旧文件。
    pub fn write_edits<T: Serialize>(&self, key: RegionKey, data: &T) -> Result<(), String> {
        self.write((key, 0), data)
    }

    //先提交不可变的区域版本，最后由宿主原子替换世界索引。
    pub fn snapshot<T: Hash + Eq + Serialize + DeserializeOwned>(
        &self,
        key: RegionKey,
        data: &T,
    ) -> Result<Revision, String> {
        let mut hash = DefaultHasher::new();
        self.seed.hash(&mut hash);
        data.hash(&mut hash);
        let revision = (key, hash.finish().max(1));
        let file = self.directory.join(Self::name(revision));
        if file.try_exists().map_err(|e| format!("{}  {e}", file.display()))? {
            //指纹只用来定位，逐项比较才能确认数据可复用。
            if &self.read::<T>(revision)? != data {
                return Err(format!("{}  区域版本内容冲突", file.display()));
            }
        } else {
            self.write(revision, data)?;
        }
        Ok(revision)
    }

    //区域头与主体分别保存，单个文件可独立校验。
    fn write<T: Serialize>(&self, revision: Revision, data: &T) -> Result<(), String> {
        fs::create_dir_all(&self.directory).map_err(|e| format!("{}  {e}", self.directory.display()))?;
        let file = self.directory.join(Self::name(revision));
        FORMAT
            .write_atomic(&file, &(self.map, self.seed, revision), data)
            .map_err(|e| format!("{}  {e:?}", file.display()))
    }

    //索引提交后清理旧版本。仅操作本地图下具有合法区域头且文件名完全一致的普通文件。
    pub fn retain_snapshots(&self, live: &[Revision]) -> Result<(), String> {
        let keep: BTreeSet<_> = live.iter().copied().map(Self::name).collect();
        if !self.directory.try_exists().map_err(|e| e.to_string())? {
            return Ok(());
        }
        if self.directory.symlink_metadata().map_err(|e| e.to_string())?.is_symlink() {
            return Err(format!("{}  不允许通过目录链接清理区域", self.directory.display()));
        }
        for entry in fs::read_dir(&self.directory).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if keep.contains(name)
                || !name.starts_with("r.")
                || !name.ends_with(".ivregion")
                || !entry.file_type().map_err(|e| e.to_string())?.is_file()
            {
                continue;
            }
            let path = entry.path();
            let ((map, seed, revision), _, _) =
                FORMAT.read_header::<Header>(&path).map_err(|e| format!("{}  {e:?}", path.display()))?;
            if map == self.map && seed == self.seed && revision.1 != 0 && Self::name(revision) == name {
                fs::remove_file(&path).map_err(|e| format!("{}  {e}", path.display()))?;
            }
        }
        Ok(())
    }
}
