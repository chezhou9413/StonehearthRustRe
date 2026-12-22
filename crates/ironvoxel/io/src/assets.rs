use serde_json::Value;

//在定义合并前将相对文件引用转换为跨包可用的绝对虚拟路径。
pub fn expand_relative_file_refs(val: &mut Value, ns: &str, base_vfs_path: &str, known: &impl Fn(&str) -> bool) {
    match val {
        Value::String(s) => {
            if s.starts_with("file(") && s.ends_with(')') {
                let abs = resolve_file(ns, base_vfs_path, s, known);
                *s = format!("/{abs}");
            }
        }
        Value::Array(arr) => {
            for item in arr {
                expand_relative_file_refs(item, ns, base_vfs_path, known);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                expand_relative_file_refs(v, ns, base_vfs_path, known);
            }
        }
        _ => {}
    }
}

//相对路径从来源定义所在目录开始，绝对路径优先匹配已挂载的命名空间。
pub fn resolve_file(namespace: &str, base_vfs_path: &str, expr: &str, known: &impl Fn(&str) -> bool) -> String {
    let inner = expr.strip_prefix("file(").and_then(|s| s.strip_suffix(')')).unwrap_or(expr).trim();

    if let Some(abs) = inner.strip_prefix('/') {
        if abs.starts_with(&format!("{namespace}/")) {
            return normalize_vfs_path(abs);
        }
        if abs.contains('/') {
            let first = abs.split('/').next().unwrap_or("");
            if known(first) {
                return normalize_vfs_path(abs);
            }
        }
        return normalize_vfs_path(&format!("{namespace}/{abs}"));
    }

    let base_dir =
        if let Some((dir, _)) = base_vfs_path.rsplit_once('/') { dir.to_string() } else { namespace.to_string() };
    normalize_vfs_path(&format!("{base_dir}/{inner}"))
}

//解析虚拟路径中的 `.` 和 `..`。
pub fn normalize_vfs_path(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in replaced.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

//递归合并对象并追加数组，按 mixintypes 处理删除和覆盖。
pub fn merge_json(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(mut overlay_map)) => {
            let mixintypes =
                overlay_map.remove("mixintypes").and_then(|v| if let Value::Object(m) = v { Some(m) } else { None });

            if let Some(ref mt) = mixintypes {
                for (k, mode_val) in mt {
                    if mode_val.as_str() == Some("remove") {
                        base_map.remove(k);
                        overlay_map.remove(k);
                    }
                }
            }

            for (k, v) in overlay_map {
                let mode = mixintypes.as_ref().and_then(|mt| mt.get(&k)).and_then(|m| m.as_str());
                if mode == Some("override") {
                    base_map.insert(k, v);
                    continue;
                }
                match base_map.get_mut(&k) {
                    Some(existing) => merge_json(existing, v),
                    None => {
                        base_map.insert(k, v);
                    }
                }
            }
        }
        (Value::Array(base_arr), Value::Array(overlay_arr)) => {
            base_arr.extend(overlay_arr);
        }
        (base_slot, overlay_val) => {
            *base_slot = overlay_val;
        }
    }
}
