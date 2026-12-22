use sh_assets::i18n as lang;
use std::sync::Arc;

use egui::{Color32, RichText, Ui};
use sh_assets::{AssetDatabase, i18n::{current_language, t}};

use crate::ui::AboutTab;

//编译时嵌入同安装包一起分发的两份文本，确保游戏内外许可一致。
const LICENSE: &str = include_str!("../../../../../LICENSE");
const LICENSE_ZH: &str = include_str!("../../../../../LICENSE.zh-CN.txt");

//正文按面板宽度换行，缩小窗口时保留可读字号。
fn paragraph(ui: &mut Ui, text: &str, scale: f32) {
    ui.add(egui::Label::new(RichText::new(text).size((20.0 * scale).max(14.0)).color(Color32::WHITE)).wrap());
    ui.add_space(15.0 * scale);
}

//各组声明沿用制作名单的金色标题。
fn heading(ui: &mut Ui, text: &str, scale: f32) {
    ui.label(RichText::new(text).size((25.0 * scale).max(17.0)).color(Color32::from_rgb(255, 229, 87)));
    ui.add_space(8.0 * scale);
}

//版本信息取自编译常量和已挂载的核心模组清单。
fn versions(ui: &mut Ui, assets: &AssetDatabase, s: f32) {
    heading(ui, &format!("{}  v{}", t("ui.about.title"), env!("CARGO_PKG_VERSION")), s);
    paragraph(ui, &t("ui.about.summary"), s);
    heading(ui, &t("ui.about.performance_title"), s);
    paragraph(ui, &t("ui.about.performance_note"), s);
    paragraph(ui, &t("ui.about.performance_thanks"), s);
    heading(ui, &t("ui.about.compatibility"), s);
    paragraph(ui, &format!("IronVoxel   {}", ironvoxel::VERSION), s);
    for (key, value) in [
        ("ui.about.save", sh_sim::SAVE_FORMAT_VERSION),
        ("ui.about.protocol", sh_net::NET_PROTOCOL_VERSION),
        ("ui.about.api", sh_assets::native::abi::API_LEVEL),
    ] {
        paragraph(ui, &format!("{}   {value}", t(key)), s);
    }
    if let Some(core) = assets.registry.summaries().iter().find(|m| m.namespace == "sh_core") {
        paragraph(ui, &format!("{}   {}   (sh_core)", t("ui.about.core"), core.version), s);
    }
    if sh_assets::native::source::BUILD.is_some() {
        paragraph(ui, &t("ui.about.custom"), s);
    }
    paragraph(ui, &t("ui.about.compatibility_note"), s);
    heading(ui, &t("ui.about.ownership"), s);
    paragraph(ui, &t("ui.about.ownership_note"), s);
}

//项目许可只适用于本项目拥有权利的内容，第三方组件单独列示。
fn license(ui: &mut Ui, s: f32) {
    heading(ui, &t("ui.about.project"), s);
    paragraph(ui, &t("ui.about.scope"), s);
    if current_language() == "zh-CN" {
        paragraph(ui, LICENSE_ZH.trim(), s);
    }
    heading(ui, &t("ui.about.dependencies"), s);
    paragraph(ui, &t("ui.about.dependency_note"), s);
    for line in [
        "MIT / Apache-2.0    egui, egui-wgpu, egui-winit, glam, image, log, object, pollster, proc-macro2, quote, rayon, rustc-demangle, serde, serde_json, syn, thiserror, wgpu, windows-sys",
        "Apache-2.0    winit",
        "MIT    zip",
        "Zlib / Apache-2.0 / MIT    bytemuck",
        "MPL-2.0    symphonia",
        "ISC    libloading",
    ] {
        paragraph(ui, line, s);
    }
    heading(ui, &t("ui.about.license_en"), s);
    paragraph(ui, LICENSE.trim(), s);
}

//原版第三方声明只从本机资源包读取，中文摘要与英文原文分别展示。
fn original(ui: &mut Ui, assets: &AssetDatabase, s: f32) {
    heading(ui, &t("ui.about.original_intro"), s);
    paragraph(ui, &t("ui.about.original_note"), s);
    if current_language() == "zh-CN" {
        for key in ["ui.about.bsd", "ui.about.unicode", "ui.about.mit", "ui.about.media", "ui.about.ssl"] {
            paragraph(ui, &t(key), s);
        }
        heading(ui, &t("ui.about.original_text"), s);
    }
    let text = ui.ctx().data_mut(|data| {
        data.get_temp_mut_or_insert_with(egui::Id::new("stonehearth_attributions"), || {
            Arc::new(super::load_attributions(assets))
        }).clone()
    });
    match text.as_ref() {
        Ok(body) => paragraph(ui, body.trim(), s),
        Err(err) => paragraph(ui, &format!("{} · {err}", t("ui.about.original_error")), s),
    }
}

//只绘制当前页，避免在查看版本时读取原版的长篇许可正文。
pub(super) fn draw(ui: &mut Ui, assets: &AssetDatabase, tab: AboutTab, s: f32) {
    match tab {
        AboutTab::Version => versions(ui, assets, s),
        AboutTab::Permissions => {
            for (title, body) in [
                ("ui.about.local", "ui.about.local_note"),
                ("ui.about.network", "ui.about.network_note"),
                ("ui.about.diagnostics", "ui.about.diagnostics_note"),
                ("ui.about.mods", "ui.about.mods_note"),
            ] {
                heading(ui, &t(title), s);
                paragraph(ui, &t(body), s);
            }
        }
        AboutTab::License => license(ui, s),
        AboutTab::Original => original(ui, assets, s),
        AboutTab::Credits | AboutTab::Feedback => unreachable!("{}", lang::tr("ui.shell.credits_feedback_drawn_separately")),
    }
}
