use sh_assets::i18n as lang;
use std::{collections::BTreeMap, ops::Range};
use quote::ToTokens;
use syn::{visit::{self, Visit}, Block, Signature};
use sh_assets::native::{PatchOrder, patch_order};
use super::{Patch, Phase, Result};

//语法树只用于定位函数体，保留未修改区域的注释、宏、签名和条件编译标记。
#[derive(Default)]
struct Functions {
    path: Vec<String>,
    spans: BTreeMap<String, Vec<Body>>,
}

struct Body {
    bytes: Range<usize>,
    asynchronous: bool,
    constant: bool,
    output: String,
}

impl Functions {
    //按文件内的模块、类型和函数名记录精确的 UTF-8 字节范围。
    fn add(&mut self, sig: &Signature, block: &Block) {
        self.path.push(sig.ident.to_string());
        let braces = block.brace_token.span;
        let output = match &sig.output {
            syn::ReturnType::Default => "()".into(),
            syn::ReturnType::Type(_, ty) if matches!(ty.as_ref(), syn::Type::ImplTrait(_)) => String::new(),
            syn::ReturnType::Type(_, ty) => ty.to_token_stream().to_string(),
        };
        self.spans.entry(self.path.join("::")).or_default().push(Body {
            bytes: braces.open().byte_range().start..braces.close().byte_range().end,
            asynchronous: sig.asyncness.is_some(), constant: sig.constness.is_some(), output,
        });
        self.visit_block(block);
        self.path.pop();
    }
}

impl<'ast> Visit<'ast> for Functions {
    fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
        self.path.push(m.ident.to_string());
        visit::visit_item_mod(self, m);
        self.path.pop();
    }
    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        let ty = item.self_ty.to_token_stream().to_string().replace(' ', "");
        let name = if let Some((_, path, _)) = &item.trait_ {
            format!("<{ty}as{}>", path.to_token_stream().to_string().replace(' ', ""))
        } else { ty };
        self.path.push(name);
        visit::visit_item_impl(self, item);
        self.path.pop();
    }
    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        self.path.push(item.ident.to_string());
        visit::visit_item_trait(self, item);
        self.path.pop();
    }
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) { self.add(&item.sig, &item.block); }
    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) { self.add(&item.sig, &item.block); }
    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        if let Some(body) = &item.default { self.add(&item.sig, body); }
    }
}

//同一函数最多一个完整替换。原函数中的提前返回和问号由内部闭包收束，后置仍可处理返回值。
fn compose(body: &Body, current: &str, patches: &[Patch]) -> Result<String> {
    let mut original = current;
    let mut replacement: Option<&str> = None;
    for p in patches.iter().filter(|p| p.phase == Phase::Replace) {
        if let Some(prev) = replacement {
            return Err(lang::trf("patch.rewrite.other_organiser", &[format_args!("{}", p.function), format_args!("{prev}"), format_args!("{}", p.id)]).into());
        }
        println!("  Replace  {}", p.id);
        replacement = Some(&p.id);
        original = &p.body;
    }
    let insert = |phase| -> Result<String> {
        let mut result = String::new();
        let same: Vec<_> = patches.iter().filter(|p| p.phase == phase).collect();
        let rows: Vec<_> = same.iter().map(|p| PatchOrder {
            id: &p.id, before: &p.before, after: &p.after, priority: p.priority, post: phase == Phase::Postfix,
        }).collect();
        for i in patch_order(&rows)? {
            let p = same[i];
            println!("  {:?}  {}", p.phase, p.id);
            result.push_str(&p.body);
            result.push_str(";\n");
        }
        Ok(result)
    };
    if patches.iter().all(|p| p.phase == Phase::Replace) { return Ok(original.to_owned()); }
    if body.constant || body.output == "!" {
        return Err(lang::tr("patch.rewrite.use_replace_replace_fully_function").into());
    }
    let prefix = insert(Phase::Prefix)?;
    let suffix = insert(Phase::Postfix)?;
    let run = if body.asynchronous { format!("(async {original}).await") } else { format!("(|| {original})()") };
    let ty = if body.output.is_empty() { String::new() } else { format!(": {}", body.output) };
    Ok(format!("{{\n#[allow(unused_mut,unused_labels)]\nlet mut sh_result{ty} = 'sh_original: {{\n{prefix}{run}\n}};\n{suffix}sh_result\n}}"))
}

//一次解析一个目标文件。拒绝同名歧义、嵌套写入和无目标的补丁。
pub(super) fn apply(text: &str, patches: BTreeMap<String, Vec<Patch>>) -> Result<String> {
    let mut functions = Functions::default();
    let text = text.trim_start_matches('\u{feff}');
    functions.visit_file(&syn::parse_file(text)?);
    let mut changes = Vec::new();
    for (name, patches) in patches {
        let Some([body]) = functions.spans.get(&name).map(Vec::as_slice) else {
            return Err(lang::trf("patch.rewrite.functions_multiple_definitions_found", &[format_args!("{name}")]).into());
        };
        println!("{name}");
        let next = compose(body, &text[body.bytes.clone()], &patches)?;
        changes.push((body.bytes.clone(), next));
    }
    changes.sort_by_key(|(r,_)| r.start);
    let mut out = text.to_owned();
    let mut prev = text.len();
    for (range, body) in changes.into_iter().rev() {
        if range.end > prev { return Err(lang::tr("patch.rewrite.embedded_function_outer_layer_modified").into()); }
        prev = range.start;
        out.replace_range(range, &body);
    }
    syn::parse_file(&out)?;
    Ok(out)
}
