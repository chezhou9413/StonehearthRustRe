use sh_assets::i18n as lang;
use std::{collections::BTreeMap, ops::Range};
use quote::ToTokens;
use syn::{spanned::Spanned, visit::{self, Visit}, Block, Signature};
use sh_assets::native::{PatchOrder, patch_order};
use super::{Patch, Phase, Result};

//语法树只用于定位函数体，保留未修改区域的注释、宏、签名和条件编译标记。
#[derive(Default)]
struct Functions {
    path: Vec<String>,
    spans: BTreeMap<String, Vec<Body>>,
    members: BTreeMap<String, Vec<(Phase, usize)>>,
}

struct Body {
    bytes: Range<usize>,
    asynchronous: bool,
    constant: bool,
    output: String,
}

impl Functions {
    //限定目标文件和模块，允许类型声明和固有实现使用相同路径。
    fn member(&mut self, name: String, phase: Phase, brace: syn::token::Brace) {
        self.path.push(name);
        self.members.entry(self.path.join("::")).or_default().push((phase, brace.span.open().byte_range().end));
        self.path.pop();
    }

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
    //在原有成员前插入，空表与最后一项没有逗号的写法都可用。
    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        if let syn::Fields::Named(fields) = &item.fields {
            self.member(item.ident.to_string(), Phase::Fields, fields.brace_token);
        }
    }
    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        self.member(item.ident.to_string(), Phase::Variants, item.brace_token);
    }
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
        if item.trait_.is_none() { self.member(name.clone(), Phase::Methods, item.brace_token); }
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

//结构补丁按目标语法解析。成员只允许在一个花括号内声明。
pub(super) fn validate_body(p: &Patch) -> Result<()> {
    let code = p.body.trim();
    let structural = matches!(p.phase, Phase::Fields | Phase::Variants | Phase::Methods);
    if structural {
        let group = syn::parse_str::<proc_macro2::Group>(code)?;
        if group.delimiter() != proc_macro2::Delimiter::Brace {
            return Err(lang::trf("patch.invalid_target", &[format_args!("{}", p.id)]).into());
        }
        match p.phase {
            Phase::Fields => { syn::parse_str::<syn::ItemStruct>(&format!("struct T {code}"))?; }
            Phase::Variants => { syn::parse_str::<syn::ItemEnum>(&format!("enum T {code}"))?; }
            _ => { syn::parse_str::<syn::ItemImpl>(&format!("impl T {code}"))?; }
        }
    } else {
        syn::parse_str::<Block>(code).map_err(|e| lang::trf("patch.main.must_rust_code_block",
            &[format_args!("{}", p.id), format_args!("{e}")]))?;
    }
    Ok(())
}

//按已有依赖图排序，结构成员和语句补丁同样遵守执行先后。
fn ordered(patches: &[Patch], phase: Phase) -> Result<Vec<&Patch>> {
    let same: Vec<_> = patches.iter().filter(|p| p.phase == phase).collect();
    let rows: Vec<_> = same.iter().map(|p| PatchOrder {
        id: &p.id, before: &p.before, after: &p.after, priority: p.priority, post: phase == Phase::Postfix,
    }).collect();
    Ok(patch_order(&rows)?.into_iter().map(|i| same[i]).collect())
}

//锚点按语法标记匹配一条完整语句，忽略缩进和普通注释，不修改字符串中的相同文字。
fn rewrite_statement(text: &str, patch: &Patch) -> Result<String> {
    let block = syn::parse_str::<Block>(text)?;
    let statement = syn::parse_str::<syn::Stmt>(patch.anchor.as_deref().unwrap())?;
    let tokens = statement.to_token_stream().to_string();
    let mut hits = block.stmts.iter().filter(|s| s.to_token_stream().to_string() == tokens);
    let (Some(hit), None) = (hits.next(), hits.next()) else {
        return Err(lang::trf("patch.invalid_anchor", &[format_args!("{}", patch.id)]).into());
    };
    let mut out = text.to_owned();
    let code = patch.body.trim();
    out.replace_range(hit.span().byte_range(), &code[1..code.len()-1]);
    Ok(out)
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
    let mut original = original.to_owned();
    for p in ordered(patches, Phase::Statement)? {
        original = rewrite_statement(&original, p)?;
    }
    let insert = |phase| -> Result<String> {
        let mut result = String::new();
        for p in ordered(patches, phase)? {
            println!("  {:?}  {}", p.phase, p.id);
            result.push_str(&p.body);
            result.push_str(";\n");
        }
        Ok(result)
    };
    if !patches.iter().any(|p| matches!(p.phase, Phase::Prefix | Phase::Postfix)) { return Ok(original); }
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
    for (name, mut patches) in patches {
        for phase in [Phase::Fields, Phase::Variants, Phase::Methods] {
            let batch = ordered(&patches, phase)?;
            if batch.is_empty() { continue; }
            let mut matches = functions.members.get(&name).into_iter().flatten().filter(|(kind, _)| *kind == phase);
            let (Some(&(_, at)), None) = (matches.next(), matches.next()) else {
                return Err(lang::trf("patch.invalid_target", &[format_args!("{name}")]).into());
            };
            let mut insert = String::new();
            for p in batch {
                println!("  {:?}  {}", phase, p.id);
                let code = p.body.trim();
                let inner = code[1..code.len()-1].trim();
                insert.push_str(inner);
                insert.push('\n');
                if phase != Phase::Methods && !inner.ends_with(',') { insert.push_str(",\n"); }
            }
            changes.push((at..at, insert));
            patches.retain(|p| p.phase != phase);
        }
        if patches.is_empty() { continue; }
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
