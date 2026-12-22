use sh_assets::i18n as lang;
use egui::{Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};

//标题和按钮共用适合小字号的界面字体。
pub fn control_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("stonehearth_controls".into()))
}

//蓝图工具的手写标题。
pub fn blueprint_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("stonehearth_blueprint".into()))
}

//晋升诏书中的城镇署名使用手写体。
pub fn script_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("stonehearth_script".into()))
}

//图纸搜索和尺寸标注。
pub fn drawing_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("stonehearth_drawing".into()))
}

//从用户游戏包读取界面字体。
pub fn configure_egui_style(ctx: &Context, read: impl Fn(&str) -> sh_assets::error::Result<Vec<u8>>) -> Result<(), String> {
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
    let mut fonts = FontDefinitions::default();
    for (name, path) in [
        (
            "autour_one",
            "stonehearth/ui/root/css/fonts/autourone/AutourOne-Regular-webfont.ttf",
        ),
        ("alegreya", "stonehearth/ui/root/css/fonts/alegreya/Alegreya-Bold.ttf"),
        ("badscript", "stonehearth/ui/root/css/fonts/badscript/BadScript-Regular.ttf"),
        ("roboto", "stonehearth/ui/root/css/fonts/roboto/Roboto-Regular.ttf"),
        ("grobold", "stonehearth/ui/root/css/fonts/grobold/grobold-webfont.ttf"),
    ] {
        let bytes = read(path)
            .map_err(|err| lang::trf("ui.game_skin.read_fonts_failed", &[format_args!("{path}"), format_args!("{err}")]))?;
        fonts.font_data.insert(name.into(), FontData::from_owned(bytes).into());
    }
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    //优先使用 Grobold 和 Autour One，中文字形从系统黑体取用。
    let mut proportional = vec!["autour_one".to_owned()];
    let mut controls = vec!["grobold".to_owned()];
    if let Some(path) = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\Deng.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Medium.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    ]
    .into_iter()
    .map(std::path::Path::new)
    .find(|p| p.is_file())
    {
        let bytes = std::fs::read(path).map_err(|err| lang::trf("ui.game_skin.read_chinese_fonts_failed", &[format_args!("{}", path.display()), format_args!("{err}")]))?;
        fonts
            .font_data
            .insert("cn_sys".into(), FontData::from_owned(bytes).into());
        proportional.push("cn_sys".into());
        controls.push("cn_sys".into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("cn_sys".into());
    }
    proportional.extend(fallback.iter().cloned());
    controls.extend(fallback);
    for (family, face) in [
        (blueprint_font(14.0).family, "alegreya"), (drawing_font(14.0).family, "roboto"),
        (script_font(14.0).family, "badscript"),
    ] {
        let mut faces = proportional.clone();
        faces[0] = face.to_owned();
        fonts.families.insert(family, faces);
    }
    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(control_font(20.0).family, controls);
    ctx.set_fonts(fonts);
    ctx.style_mut(|style| {
        style.text_styles.insert(TextStyle::Heading, control_font(20.0));
        style.text_styles.insert(TextStyle::Button, control_font(20.0));
        style.text_styles.insert(TextStyle::Body, FontId::proportional(18.0));
        style.visuals.override_text_color = Some(Color32::WHITE);
        style.visuals.window_fill = Color32::from_rgb(61, 55, 43);
        style.visuals.panel_fill = Color32::from_rgb(61, 55, 43);
        style.visuals.window_stroke = Stroke::new(1.0_f32, Color32::BLACK);
        style.visuals.window_corner_radius = CornerRadius::ZERO;
        style.visuals.menu_corner_radius = CornerRadius::ZERO;
        style.visuals.extreme_bg_color = Color32::from_rgb(28, 27, 27);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(50, 47, 40);
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(64, 59, 48);
        style.visuals.selection.bg_fill = Color32::from_rgb(143, 120, 70);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.scroll.bar_width = 16.0;
        //只有一个可滚动方向的列表也接受普通滚轮，横向栏无需按住 Shift。
        style.always_scroll_the_only_direction = true;
    });
    Ok(())
}
