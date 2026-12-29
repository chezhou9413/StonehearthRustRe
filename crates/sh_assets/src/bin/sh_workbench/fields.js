"use strict";
const el = id => document.getElementById(id);
const catalog = JSON.parse(el("catalog").textContent);
el("catalog").remove();
const entries = catalog.entries;
const aliases = new Set(catalog.aliases);
const lookup = new Map(entries.flatMap(entry => [[entry.id, entry], [entry.path, entry]]));
const edits = new Map(), undoStack = [];
const weapon = "entity_data/stonehearth:combat:weapon_data/";
const storage = "components/stonehearth:storage/";
const siege = "components/stonehearth:siege_weapon/";
const trajectory = weapon + "trajectory/";
const qualityLabels = {
  food_shelf_life:"保鲜期",food_satiety:"饱腹值",food_buff_duration:"食物状态时长",
  gizmo_ammo:"弹药",gizmo_damage:"机关伤害",gizmo_range:"机关射程",fixture_durability:"门窗耐久"
};

//路径仅来自下列字段清单，数组索引来自定义自身。
function valueAt(doc, path) {
  return path.split("/").reduce((v, k) => v && Object.hasOwn(v,k) ? v[k] : undefined, doc);
}

//只提供游戏读取的字段，空缺的可选项显示默认值，未编辑时不写入补丁。
function schema(entry) {
  const doc = entry.doc, out = [];
  const get = path => valueAt(doc,path);
  let group = "基本信息";
  function add(path, label, type, options = {}) {
    const raw = get(path);
    const original = raw ?? options.initial;
    if (typeof original !== (type === "number" ? "number" : type === "bool" ? "boolean" : "string")) return;
    out.push({path,label,type,group,original,...options});
  }
  function num(path,label,unit="",min=0,max=1000000,integer=false,initial) {
    add(path,label,"number",{unit,min,max,integer,initial});
  }
  function count(path,label,unit="个",min=1,max=65535,initial) {
    num(path,label,unit,min,max,true,initial);
  }
  const title = ["entity_data/stonehearth:catalog/display_name","recipe_name","display_name","unit_info/display_name"]
    .find(p => typeof get(p)==="string");
  if (title) add(title,"中文名称","title",{original:entry.title});
  num("entity_data/stonehearth:net_worth/value_in_gold","售价","金币");
  if (entry.kind === "配方") {
    const kingdoms = {"":"全部可用王国",...catalog.kingdoms};
    if (typeof doc.required_kingdom === "string" && !Object.hasOwn(kingdoms,doc.required_kingdom))
      kingdoms[doc.required_kingdom] = "未注册 · " + doc.required_kingdom;
    add("required_kingdom","限定王国","choice",{initial:"",choices:kingdoms});
    count("level_requirement","职业要求","级",0,255,0);
    num("work_units","制作工作量","工时",0.001,1000000,false,1);
    num("effort","制作消耗","点");
    add("manual_unlock","需手动解锁","bool",{initial:false});
    add("workshop","指定工位","ref");
    for (const [key,name,field] of [["ingredients","原料","uri"],["produces","产物","item"]]) {
      if (!Array.isArray(doc[key])) continue;
      doc[key].forEach((item,i) => {
        const p = key + "/" + i + "/";
        group = name + " " + (i+1) + (item?.material ? " · " + item.material : "");
        add(p+field,name+"标识","ref");
        count(p+"count","数量","件",1,65535,1);
        count(p+"max_count","最大数量","件");
        count(p+"stacks","堆叠数");
      });
    }
  }
  if (entry.kind === "职业") count("max_level","最高等级","级",1,255);
  if (entry.kind === "状态") {
    for (const name of Object.keys(doc.modifiers || {})) {
      if (name.includes("/")) continue;
      group = "状态 · " + name;
      for (const [k,label] of [["add","增量"],["multiply","倍率"],["max","上限"],["min","下限"]]) {
        num("modifiers/"+name+"/"+k,label,"",-1000000);
      }
    }
  }
  group = "设施";
  if (get("components/stonehearth:storage")) {
    count(storage+"capacity","储物容量","格",1,65535,16);
    num(storage+"decay_rate","腐坏速度","倍",0,10000,false,1);
    add(storage+"public","公开存放","bool",{initial:true});
  }
  if (get("components/stonehearth:workshop")) {
    num("components/stonehearth:workshop/crafting_time_modifier","制作耗时","倍",0.001,10000,false,1);
  }
  if (get("components/stonehearth:siege_weapon")) {
    count(siege+"max_uses","使用次数","次",1,1000000,10);
    count("entity_data/stonehearth:siege_object/repair_work_units","维护工作量","工时",1,1000000,1);
    num("components/sensor_list/sensors/sight/radius","视野半径","格");
  }
  num("components/stonehearth:attributes/max_health/value","生命上限","点",0.01);
  group = "战斗";
  num("entity_data/stonehearth:combat:armor_data/base_damage_reduction","护甲","点");
  num(weapon+"base_damage","基础伤害","点");
  num(weapon+"base_ranged_damage","远程伤害","点");
  num(weapon+"range","射程","格",0.01);
  num(weapon+"reach","近战距离","格",0.01);
  num(weapon+"projectile_speed","弹速","格/秒",0.01);
  count(weapon+"ammo_per_round","每轮弹药","发",1,1000000);
  if (get(weapon+"projectile_speed") !== undefined) {
    group = "弹道";
    add(trajectory+"mode","飞行方式","choice",{initial:"tracking",choices:{tracking:"追踪",direct:"直线",low:"低弧",high:"高抛"}});
    add(trajectory+"lead","预判移动","bool",{initial:false});
    num(trajectory+"angle_deg","抛射角度","度",5,85,false,60);
    num(trajectory+"gravity","重力加速度","格/秒²",0,1000,false,0);
    count(get(weapon+"pierce_targets") === undefined ? trajectory+"pierce_targets" : weapon+"pierce_targets","穿透上限","个",1,32,1);
    num(trajectory+"falloff","后续伤害","倍",0,1,false,1);
    num(trajectory+"stick_seconds","箭矢滞留","秒",0,120,false,0);
    num(trajectory+"embed","嵌入深度","格",0,3,false,0);
    num(trajectory+"reload_seconds","额外装填","秒",0,300,false,0);
    num(trajectory+"tempo","出手速度","倍",0.05,100,false,1);
    num(trajectory+"armor_bonus","破甲增量","点",0,100);
  }
  group = "齐射";
  count(weapon+"volley/count","每轮弹数","支",1,64);
  num(weapon+"volley/spread","散布半径","格");
  num(weapon+"volley/angle_deg","发射角","度",5,85);
  num(weapon+"volley/gravity","重力加速度","格/秒²",0.001);
  if (entry.kind === "敌人") {
    group = "敌人属性";
    for (const [key,name] of Object.entries({max_health:"生命上限",muscle:"力量",speed:"速度",menace:"威胁",
        exp_reward:"经验奖励",courage:"勇气",additive_armor_modifier:"护甲加成",multiplicative_armor_modifier:"护甲倍率"})) {
      const p = "attributes/" + key;
      num(p,name); num(p+"/base",name+" · 基础"); num(p+"/max",name+" · 上限");
    }
  }
  if (entry.id === "sh_core:modifiers") {
    group = "生活与制作";
    count("title_notice_seconds","称号通知","秒",1,3600);
    num("body_work_rate","体魄工效","",0,10000,false,0);
    num("affinity/hours","偏好持续","游戏小时",0.01,8760);
    num("affinity/radius","偏好半径","格",0.1,64);
    count("storage/factor","储物扩容","倍");
    for (const [key,label] of Object.entries(qualityLabels)) {
      group = "品质 · " + label;
      for (let i=0;i<4;i++) num("quality/"+key+"/"+i,"品质 "+(i+1),"倍",key==="fixture_durability"?0.001:0,1000000,false,catalog.quality[key][i]);
    }
    for (const [k,name] of [["normal","普通"],["hard","困难"],["peaceful","和平"]]) {
      group = "袭击 · "+name;
      const p = "raids/"+k+"/";
      count(p+"count","数量倍率","倍",1,16,1);
      num(p+"pace","节奏","倍",0.05,100,false,1);
      count(p+"radius","落位半径","格",1,8,1);
      count(p+"padding","间距","格",0,32,0);
      num(p+"health","生命倍率","倍",0.01,100);
      num(p+"armor","护甲倍率","倍",0,100);
    }
  }
  return out;
}

//每次输入就检查类型和引用，保留错误文本让作者能回到现场修正。
function validate(spec,raw) {
  if (spec.type === "number") {
    const n = Number(raw);
    if (raw === "" || !Number.isFinite(n) || n < spec.min || n > spec.max ||
      (spec.integer && !Number.isInteger(n))) return "需要 " + spec.min + "–" + spec.max + (spec.integer ? " 的整数" : " 的数值");
  } else if (spec.type === "ref" && !aliases.has(raw) && !lookup.has(raw)) return "当前目录没有这个标识";
  else if (spec.type === "title" && (!raw.trim() || raw.length > 120)) return "名称须为 1–120 个字符";
  return "";
}
