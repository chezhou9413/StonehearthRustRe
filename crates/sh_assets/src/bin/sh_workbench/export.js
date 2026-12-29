//数组默认追加，字段编辑需要替换整段原数组，不能改变配方顺序。
function setPatch(doc,patch,path,value) {
  const parts = path.split("/");
  let source = doc, target = patch;
  for (const key of parts.slice(0,-1)) {
    source = source?.[key];
    if (source === undefined && parts[0] === "quality" && Object.hasOwn(catalog.quality,key)) source = catalog.quality[key];
    if (!Object.hasOwn(target,key)) {
      if (Array.isArray(source)) {
        (target.mixintypes ??= Object.create(null))[key] = "override";
        target[key] = structuredClone(source);
      } else target[key] = Object.create(null);
    }
    target = target[key];
  }
  target[parts.at(-1)] = value;
}

//依赖只包含编辑对象、来源链和新引用用到的包。
function buildFiles(ns) {
  const files = new Map(), issues = [];
  const mixintos = Object.create(null), names = Object.create(null);
  const core = ["sh_core","stonehearth","radiant","northern_alliance","rayyas_children"];
  const deps = new Set(["sh_core"]);
  function depend(uri) {
    const root = uri.replace(/^\/+/,"").split(/[:/]/,1)[0];
    if (root && !core.includes(root) && catalog.packages.includes(root)) deps.add(root);
  }
  if (!/^[a-z][a-z0-9_]{0,47}$/.test(ns) || /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/.test(ns))
    issues.push("命名空间请用小写字母开头，限字母、数字和下划线，避开设备名。");
  else if (catalog.packages.includes(ns) || core.includes(ns)) issues.push("命名空间与现有包重名。");
  const rows = [...edits.keys()].sort((a,b) => a.path.localeCompare(b.path,"en"));
  rows.forEach((entry,index) => {
    const changes = edits.get(entry), patch = Object.create(null);
    const key = "diff_" + String(index + 1).padStart(4,"0");
    const file = "data/" + key + ".json";
    depend(entry.id);
    entry.sources.forEach(depend);
    const current = path => changes.get(path)?.value ?? valueAt(entry.doc,path);
    for (const {spec,value,error} of changes.values()) {
      if (error) { issues.push(entry.title + " · " + spec.label + "，" + error); continue; }
      if (spec.path === "required_kingdom") {
        if (!value) { (patch.mixintypes ??= Object.create(null)).required_kingdom = "remove"; continue; }
        if (!Object.hasOwn(catalog.kingdoms,value)) issues.push(entry.title + " · 请选择已注册的王国。");
        depend(value);
      }
      if (spec.type === "ref") depend(value);
      if (spec.type === "title") names[key] = value;
      setPatch(entry.doc,patch,spec.path,spec.type === "title" ? "i18n("+ns+":names."+key+")" : value);
    }
    if (current(trajectory+"mode") === "high" && !(current(trajectory+"gravity") > 0))
      issues.push(entry.title + " · 高抛需要设置正重力。");
    for (const [i,item] of (patch.produces || []).entries()) {
      if (item?.max_count < (item?.count ?? 1) * (item?.stacks ?? 1))
        issues.push(entry.title + " · 产物 " + (i+1) + " 的最大数量小于产量。");
    }
    mixintos[entry.id] = "file(" + file + ")";
    files.set(file,patch);
  });
  const info = {namespace:ns,name:ns,version:"1.0.0",dependencies:[...deps].sort(),default_enabled:false};
  const result = new Map([["manifest.json",{info,mixintos}], ...files]);
  if (Object.keys(names).length) result.set("locales/zh-CN.json",{names});
  return {files:result,issues};
}

//离线导出标准 ZIP 的无压缩条目，文件名和正文均为 UTF-8。
function downloadMod(ns, files) {
  const encoder = new TextEncoder(), encode = s => encoder.encode(s);
  const table = Uint32Array.from({length:256},(_,k) => {
    for (let i=0;i<8;i++) k = k & 1 ? 0xedb88320 ^ (k >>> 1) : k >>> 1;
    return k;
  });
  function record(size, signature) {
    const view = new DataView(new ArrayBuffer(size));
    view.setUint32(0,signature,true);
    return view;
  }
  const data = [], index = [];
  let offset = 0, dirSize = 0;
  if (files.size >= 65535) throw new Error("文件过多，请拆分为多个补丁。");
  for (const [path,doc] of files) {
    const name = encode("mods/" + ns + "/" + path);
    const body = encode(JSON.stringify(doc,null,2) + "\n");
    let crc = 0xffffffff;
    for (const b of body) crc = table[(crc ^ b) & 0xff] ^ (crc >>> 8);
    const local = record(30,0x04034b50), central = record(46,0x02014b50);
    local.setUint16(4,20,true);
    local.setUint16(6,0x800,true);
    local.setUint16(12,33,true);
    local.setUint32(14,crc ^ 0xffffffff,true);
    local.setUint32(18,body.length,true);
    local.setUint32(22,body.length,true);
    local.setUint16(26,name.length,true);
    central.setUint16(4,20,true);
    new Uint8Array(central.buffer).set(new Uint8Array(local.buffer,4),6);
    central.setUint32(42,offset,true);
    data.push(local,name,body);
    index.push(central,name);
    offset += 30 + name.length + body.length;
    dirSize += 46 + name.length;
    if (offset + dirSize >= 0xffffffff) throw new Error("补丁超过 ZIP 大小限制，请分开导出。");
  }
  const tail = record(22,0x06054b50);
  tail.setUint16(8,files.size,true);
  tail.setUint16(10,files.size,true);
  tail.setUint32(12,dirSize,true);
  tail.setUint32(16,offset,true);
  const url = URL.createObjectURL(new Blob([...data,...index,tail],{type:"application/zip"}));
  const a = document.createElement("a");
  a.href = url;
  a.download = ns + ".zip";
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url),30000);
}
