use std::collections::HashMap;

use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::qb::QbModel;
use crate::vfs::ModVfs;

// 体素颜色重映射表（由原版 color_map + material_map 合成）
#[derive(Debug, Clone, Default)]
pub struct ColorRemap {
    // 原色 RGB -> 替换色 RGB
    table: HashMap<[u8; 3], [u8; 3]>,
}

impl ColorRemap {
    //解析 color_map 中的占位 RGB 到逻辑材质名，供调用方按 URI 复用。
    pub fn load_color_map_entries(
        vfs: &ModVfs,
        registry: &ModRegistry,
        color_map_uri: &str,
    ) -> Result<Vec<([u8; 3], String)>> {
        let color_map_doc = registry.load_merged_json(vfs, color_map_uri)?;
        let mut entries = Vec::new();
        if let Some(obj) = color_map_doc.as_object() {
            for (hex_key, mat_val) in obj {
                if !hex_key.starts_with('#') {
                    continue;
                }
                if let Some(mat_name) = mat_val.as_str() {
                    entries.push((parse_hex_rgb(hex_key)?, mat_name.to_owned()));
                }
            }
        }
        Ok(entries)
    }

    //解析单个 material_map 中的逻辑材质名到目标 RGB，供调用方按路径复用。
    pub fn load_material_map_entries(
        vfs: &ModVfs,
        registry: &ModRegistry,
        mat_path: &str,
    ) -> Result<Vec<(String, [u8; 3])>> {
        let doc = registry.load_merged_json(vfs, mat_path)?;
        let mut entries = Vec::new();
        if let Some(obj) = doc.as_object() {
            for (mat_name, entry) in obj {
                if let Some(hex) = entry.get("color").and_then(Value::as_str) {
                    entries.push((mat_name.clone(), parse_hex_rgb(hex)?));
                }
            }
        }
        Ok(entries)
    }

    //由已缓存的 color_map 与多组 material_map 纯内存合成重映射表。
    pub fn from_cached_parts(
        color_entries: &[([u8; 3], String)],
        material_groups: &[&[(String, [u8; 3])]],
    ) -> Self {
        let mut mat_to_rgb: HashMap<&str, [u8; 3]> = HashMap::new();
        for group in material_groups {
            for (mat_name, rgb) in *group {
                mat_to_rgb.insert(mat_name.as_str(), *rgb);
            }
        }
        let mut table = HashMap::with_capacity(color_entries.len());
        for (src_rgb, mat_name) in color_entries {
            if let Some(&dst_rgb) = mat_to_rgb.get(mat_name.as_str()) {
                table.insert(*src_rgb, dst_rgb);
            }
        }
        Self { table }
    }

    // 根据原版 color_map URI 与一组 material_map 路径构建颜色映射
    pub fn build(
        vfs: &ModVfs,
        registry: &ModRegistry,
        color_map_uri: &str,
        material_map_paths: &[&str],
    ) -> Result<Self> {
        let color_entries = Self::load_color_map_entries(vfs, registry, color_map_uri)?;
        let mut groups = Vec::with_capacity(material_map_paths.len());
        for mat_path in material_map_paths {
            groups.push(Self::load_material_map_entries(vfs, registry, mat_path)?);
        }
        let refs: Vec<&[(String, [u8; 3])]> = groups.iter().map(Vec::as_slice).collect();
        Ok(Self::from_cached_parts(&color_entries, &refs))
    }

    // 查询单个 RGB 的重映射结果。
    #[inline]
    pub fn remap_rgb(&self, rgb: [u8; 3]) -> [u8; 3] {
        self.table.get(&rgb).copied().unwrap_or(rgb)
    }

    // 对整个 QbModel 执行原地重着色
    pub fn apply_to_model(&self, model: &mut QbModel) {
        if self.table.is_empty() {
            return;
        }
        for matrix in &mut model.matrices {
            for voxel in &mut matrix.voxels {
                if voxel[3] == 0 {
                    continue;
                }
                let key = [voxel[0], voxel[1], voxel[2]];
                if let Some(&dst) = self.table.get(&key) {
                    voxel[0] = dst[0];
                    voxel[1] = dst[1];
                    voxel[2] = dst[2];
                }
            }
        }
    }
}

// 解析 #RRGGBB 十六进制颜色字符串
pub fn parse_hex_rgb(hex: &str) -> Result<[u8; 3]> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 {
        return Err(AssetError::InvalidColor(hex.to_string()));
    }
    let r = u8::from_str_radix(&s[0..2], 16)
        .map_err(|_| AssetError::InvalidColor(hex.to_string()))?;
    let g = u8::from_str_radix(&s[2..4], 16)
        .map_err(|_| AssetError::InvalidColor(hex.to_string()))?;
    let b = u8::from_str_radix(&s[4..6], 16)
        .map_err(|_| AssetError::InvalidColor(hex.to_string()))?;
    Ok([r, g, b])
}

// 将 sRGB 字节色转换为着色器用的线性 RGB 浮点
#[inline]
pub fn srgb_to_linear(rgb: [u8; 3]) -> [f32; 3] {
    let conv = |c: u8| -> f32 {
        let v = c as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    [conv(rgb[0]), conv(rgb[1]), conv(rgb[2])]
}
