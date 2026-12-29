const perPage = 60, sortText = new Intl.Collator("zh-CN",{numeric:true});
let selected, page = 0, results = [], output = new Map(), draft = false;

//包内所有文字只允许以文本进入页面。
function node(tag,text,style) {
  const part = document.createElement(tag);
  if (text !== undefined) part.textContent = text;
  if (style) part.className = style;
  return part;
}
function button(title,click,style) {
  const b = node("button",title,style);
  b.onclick = click;
  return b;
}
function options(input,values) {
  for (const [value,label] of values) input.append(new Option(label,value));
}
function source(entry) { return entry.path.split("/",1)[0]; }
function variants(entry) {
  const stem = entry.id.replace(/(?:_fine|_good|_excellent|_masterwork|_iconic|_ghost|:[a-f]|_[0-9]+)(?=\.json$|$)/i,"");
  return entry.kind + " " + stem;
}

//筛选先于合并，匹配到的款式可在详情页切换。
function filter() {
  const search = el("query").value.trim().toLowerCase().split(/\s+/);
  const groups = new Map();
  for (const entry of entries) {
    if (el("kind").value && entry.kind !== el("kind").value) continue;
    if (el("pack").value && source(entry) !== el("pack").value) continue;
    if (!search.every(word => entry.search.includes(word))) continue;
    const key = el("fold").checked ? variants(entry) : entry.path;
    if (!groups.has(key)) groups.set(key,[]);
    groups.get(key).push(entry);
  }
  results = [...groups.values()];
  page = 0;
  el("results").scrollTop = 0;
  openEntry(results[0]?.[0]);
}

function drawList() {
  const panel = el("results");
  panel.replaceChildren();
  const pageCount = Math.ceil(results.length/perPage);
  el("total").textContent = results.length + " 条";
  el("page").textContent = (pageCount ? page+1 : 0) + " / " + pageCount;
  el("prev").disabled = !page;
  el("next").disabled = page+1 >= pageCount;
  for (const group of results.slice(page*perPage,(page+1)*perPage)) {
    const entry = group.includes(selected) ? selected : group[0];
    const b = button("",() => openEntry(entry,true),"entry");
    b.title = entry.id;
    b.setAttribute("aria-current",String(selected===entry));
    b.dataset.edited = group.some(v => edits.has(v));
    const badge = entry.kind + (group.length>1 ? " ×"+group.length : "");
    b.append(node("span",badge),node("strong",entry.title),node("small",entry.id));
    panel.append(b);
  }
  if (!results.length) panel.append(node("p","没有匹配项。","filters"));
}

//输入合并成一次撤销记录，重置和切换对象各自独立。
function change(entry,spec,raw,coalesce) {
  const prev = edits.get(entry)?.get(spec.path);
  const error = validate(spec,raw);
  const value = spec.type==="number" && !error ? Number(raw) : raw;
  if (!coalesce) undoStack.push({entry,spec,prev});
  apply(entry,spec,value===spec.original ? undefined : {spec,value,error});
}

function apply(entry,spec,record) {
  const changes = edits.get(entry) || new Map();
  if (record) changes.set(spec.path,record);
  else changes.delete(spec.path);
  if (changes.size) edits.set(entry,changes);
  else edits.delete(entry);
  draft = true;
  refresh();
}

function renderField(entry,spec,i) {
  const row = node("div",undefined,"row"), input = node(spec.type==="choice"?"select":"input");
  const label = node("label",spec.label), why = node("div","","why");
  label.htmlFor = input.id = "field"+i;
  why.id = input.id+"-error";
  input.setAttribute("aria-describedby",why.id);
  label.title = input.title = "/"+spec.path;
  const original = spec.type==="bool" ? (spec.original?"开启":"关闭") : spec.choices?.[spec.original] ?? spec.original;
  label.append(node("small","原值 "+original+(spec.unit?" "+spec.unit:"")));
  const shown = edits.get(entry)?.get(spec.path)?.value ?? spec.original;
  if (spec.type==="bool") {
    input.type = "checkbox";
    input.checked = shown;
  } else {
    if (spec.type==="choice") options(input,Object.entries(spec.choices));
    if (spec.type==="number") {
      input.type = "number";
      input.min = spec.min;
      input.max = spec.max;
      input.step = spec.integer ? "1" : "any";
      input.title += " · "+spec.min+"–"+spec.max+" "+spec.unit;
    }
    if (spec.type==="ref") input.setAttribute("list","uris");
    input.value = shown;
  }
  const reset = button("↶",() => { change(entry,spec,spec.original,false); openEntry(entry); el(input.id).focus(); });
  reset.title = "还原"+spec.label;
  reset.setAttribute("aria-label",reset.title);
  function state() {
    const record = edits.get(entry)?.get(spec.path);
    row.classList.toggle("edited",!!record);
    reset.disabled = !record;
    why.textContent = record?.error || "";
    why.hidden = !why.textContent;
    input.setAttribute("aria-invalid",String(!why.hidden));
  }
  let typing = false;
  input.oninput = () => {
    change(entry,spec,spec.type==="bool" ? input.checked : input.value,typing);
    typing = spec.type!=="bool" && spec.type!=="choice";
    state();
  };
  input.onblur = () => { typing = false; };
  state();
  row.append(label,input,reset,why);
  el("fields").append(row);
}

function openEntry(entry,focus=false) {
  selected = entry;
  const heading = el("heading"), fields = el("fields");
  heading.replaceChildren();
  fields.replaceChildren();
  el("raw").open = false;
  el("raw").hidden = !entry;
  el("raw").querySelector("pre").textContent = "";
  drawList();
  if (!entry) { heading.append(node("p","换个名称搜索，或清空筛选条件。")); return; }
  if (focus) { el("detail").scrollTop = 0; el("detail").focus({preventScroll:true}); }
  heading.append(node("div",entry.kind+" · "+source(entry),"tag"),node("h2",entry.title),node("code",entry.id));
  const group = results.find(list => list.includes(entry));
  if (group?.length > 1) {
    const styles = node("select");
    styles.setAttribute("aria-label","款式");
    options(styles,group.map(e => [e.id,e.title+" · "+e.id]));
    styles.value = entry.id;
    styles.onchange = () => openEntry(lookup.get(styles.value));
    heading.append(styles);
  }
  const chain = node("details");
  chain.append(node("summary","定义来源 · 按合并顺序查看 "+entry.sources.length+" 个文件"));
  for (const file of entry.sources) chain.append(node("code",file));
  heading.append(chain);
  if (entry.kind==="机关") {
    const gear = valueAt(entry.doc,"components/stonehearth:equipment/items/0");
    const related = lookup.get(gear) || lookup.get(gear?.replace?.(/^\//,""));
    if (related) heading.append(button("查看装备武器 · "+related.title,() => openEntry(related,true)));
  }
  const specs = schema(entry);
  let groupTitle;
  specs.forEach((spec,i) => {
    if (groupTitle!==spec.group) fields.append(node("h3",groupTitle=spec.group));
    renderField(entry,spec,i);
  });
  if (!specs.length) fields.append(node("p","此定义仅供查阅，请展开原始定义查看字段。","note"));
}

//补丁和下载使用同一份快照，检查失败时保留预览并禁用导出。
function refresh() {
  const lastFile = el("file").value;
  const {files,issues} = buildFiles(el("ns").value);
  output = files;
  el("changes").replaceChildren();
  el("count").textContent = edits.size ? edits.size+" 个定义" : "";
  el("preview").hidden = !edits.size;
  el("hint").hidden = !!edits.size;
  el("error").textContent = issues.slice(0,4).join("　");
  el("download").disabled = !edits.size || !!issues.length;
  el("undo").disabled = !undoStack.length;
  for (const [entry,set] of edits) {
    const b = button("",() => openEntry(entry,true),"change");
    b.append(node("strong",entry.title+" · "+set.size+" 项"));
    for (const {spec,value} of set.values()) {
      const line = spec.label+"　"+spec.original+" → "+value;
      const detail = node("small",line);
      detail.title = line;
      b.append(detail);
    }
    el("changes").append(b);
  }
  el("file").replaceChildren();
  options(el("file"),[...files.keys()].map(k => [k,k]));
  if (files.has(lastFile)) el("file").value = lastFile;
  el("file").onchange();
  drawList();
}

entries.sort((a,b) => sortText.compare(a.title,b.title));
for (const e of entries) e.search = (e.title+" "+e.id+" "+e.path).toLowerCase();
const uris = node("datalist");
uris.id = "uris";
options(uris,[...aliases].map(uri => [uri,lookup.get(uri)?.title||uri]));
document.body.append(uris);
for (const [key,fn] of [["kind",e=>e.kind],["pack",source]]) {
  options(el(key),[...new Set(entries.map(fn))].sort(sortText.compare).map(v=>[v,v]));
}
for (const id of ["query","kind","pack","fold"]) el(id).oninput = filter;
for (const [id,step] of [["prev",-1],["next",1]]) el(id).onclick = () => {
  page += step;
  el("results").scrollTop = 0;
  openEntry(results[page*perPage][0],true);
};
el("diagnose").textContent = "加载诊断 · "+catalog.errors.length+" 条";
el("diagnose").disabled = !catalog.errors.length;
el("diagnose").onclick = () => {
  el("issueList").replaceChildren();
  for (const [uri,reason] of catalog.errors) el("issueList").append(node("p",uri),node("code",reason));
  el("issues").showModal();
};
el("raw").ontoggle = () => {
  if (el("raw").open) el("raw").querySelector("pre").textContent = JSON.stringify(selected.doc,null,2);
};
el("undo").onclick = () => {
  const {entry,spec,prev} = undoStack.pop();
  apply(entry,spec,prev);
  openEntry(entry,true);
};
el("file").onchange = () => { el("diff").textContent = JSON.stringify(output.get(el("file").value),null,2); };
el("ns").oninput = () => { draft = true; refresh(); };
el("download").onclick = () => {
  try { downloadMod(el("ns").value,output); draft = false; }
  catch (error) { el("error").textContent = "导出失败，"+error.message; }
};
window.addEventListener("beforeunload",e => {
  if (draft && edits.size) { e.preventDefault(); e.returnValue = true; }
});
filter();
refresh();
