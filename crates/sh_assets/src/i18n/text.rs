use std::collections::HashSet;
use std::fmt::{Arguments, Debug, Display, Write};
use std::sync::{Mutex, OnceLock};

use super::store;

//固定标签被菜单、职业和工具提示长期借用。相同译文在语言切换和热重载间共用一份。
pub fn tr(key: &'static str) -> &'static str {
    lookup(key).unwrap_or(key)
}

//清单预览和实际显示共用同一套词条路径。
pub(super) fn label_key(raw: &str) -> Option<std::borrow::Cow<'_, str>> {
    if let Some(key) = raw.strip_prefix('@') { return Some(key.into()); }
    let key = raw.strip_prefix("i18n(")?.strip_suffix(')')?;
    Some(key.replace(':', ".").into())
}

//从定义借用普通名称，词条则随当前语言选择，避免每帧复制标签。
pub fn label(raw: &str) -> &str {
    label_key(raw).and_then(|key| lookup(&key)).unwrap_or(raw)
}

//仅驻留已加载词典中的固定值，参数和玩家输入不入池。
fn lookup(key: &str) -> Option<&'static str> {
    static LABELS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let db = store().read().unwrap();
    let entry = db.entry(key)?;
    Some(*entry.label.get_or_init(|| {
        let mut labels = LABELS.get_or_init(Mutex::default).lock().unwrap();
        if let Some(label) = labels.get(entry.value.as_str()) { return *label; }
        let label = entry.value.clone().leak();
        labels.insert(label);
        label
    }))
}

//参数仍由 Rust 处理精度、符号和进制，词典只决定位置。
pub fn trf(key: &'static str, args: &[Arguments<'_>]) -> String {
    let text = interpolate(tr(key), args);
    if text.contains("i18n(") { expand(&text, 0) } else { text }
}

//一次写入结果，不把参数里的花括号当成下一次替换的占位符。
fn interpolate(mut template: &str, args: &[impl Display]) -> String {
    let mut out = String::with_capacity(template.len() + args.len() * 8);
    while let Some((head, tail)) = template.split_once('{') {
        out.push_str(head);
        if let Some((index, rest)) = tail.split_once('}')
            && let Ok(index) = index.parse::<usize>()
            && let Some(value) = args.get(index)
        {
            write!(out, "{value}").unwrap();
            template = rest;
        } else {
            out.push('{');
            template = tail;
        }
    }
    out.push_str(template);
    out
}

//接受完整的 @key、模组词条和带参数的公告。无效引用按原文展示。
pub fn resolve_text(raw: &str) -> String {
    if let Some(key) = raw.strip_prefix('@') { return lookup(key).unwrap_or(raw).to_owned(); }
    expand(raw, 0)
}

//只递归解析消息参数，词典自身的原版标记交由相应界面处理。
fn expand(mut raw: &str, depth: usize) -> String {
    if depth >= 12 || !raw.contains("i18n(") { return raw.to_owned(); }
    let mut out = String::with_capacity(raw.len());
    while let Some((head, tail)) = raw.split_once("i18n(") {
        out.push_str(head);
        if let Some((text, rest)) = read_message(tail, depth) {
            out.push_str(&text);
            raw = rest;
        } else {
            out.push_str("i18n(");
            raw = tail;
        }
    }
    out.push_str(raw);
    out
}

//原生模组和模拟端共用字节长度编码，所有切片都检查 UTF-8 边界。
fn read_message(raw: &str, depth: usize) -> Option<(String, &str)> {
    let (key, mut rest) = raw.split_at(raw.find(['|', ')'])?);
    let key = key.replace(':', ".");
    let template = store().read().unwrap().entry(&key)?.value.clone();
    if let Some(tail) = rest.strip_prefix(')') { return Some((template, tail)); }
    let mut args = Vec::new();
    while let Some(arg) = rest.strip_prefix('|') {
        let (len, value) = arg.split_once(':')?;
        let (value, tail) = value.split_at_checked(len.parse().ok()?)?;
        args.push(expand(value, depth + 1));
        rest = tail;
    }
    Some((interpolate(&template, &args), rest.strip_prefix(')')?))
}

//成功路径不读取词典，只有断言失败时才查找错误说明。
pub trait ExpectText<T> {
    #[track_caller]
    fn expect_text(self, key: &'static str) -> T;
}

impl<T> ExpectText<T> for Option<T> {
    fn expect_text(self, key: &'static str) -> T {
        match self { Some(value) => value, None => panic!("{}", tr(key)) }
    }
}

impl<T, E: Debug> ExpectText<T> for Result<T, E> {
    fn expect_text(self, key: &'static str) -> T {
        match self { Ok(value) => value, Err(error) => panic!("{}: {error:?}", tr(key)) }
    }
}
