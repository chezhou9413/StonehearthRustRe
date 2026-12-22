# Mod 多语言词典 / Mod localization

把 UTF-8 JSON 放入模组目录或 `.smod` 内与清单同级的 `locales/`。下例的清单命名空间为 `my_pack`，每个词典只写本包相对键。词典名使用语言代码。游戏设置会列出已挂载的语言。

Put UTF-8 JSON files in the mod's `locales/` folder next to its manifest, inside the directory or the `.smod` archive. Use the language code as the filename. Keys are relative to the manifest namespace, here `my_pack`.

## locales/en.json

```json
{
  "info": { "name": "Valley Traders", "description": "Trade with the valley caravan." },
  "market": { "title": "Caravan", "stock": "{0} in stock · {1} reserved" }
}
```

## locales/zh-CN.json

```json
{
  "info": { "name": "山谷商人", "description": "和山谷商队交易。" },
  "market": { "title": "商队", "stock": "库存 {0} 件，已预留 {1} 件" }
}
```

## 清单与内容 / Manifest and content

在 `manifest.json` 的 `info` 中保留固定的 `namespace` 和 `version`。模组未启用时，管理器会按清单引用预览本包的名称、作者和说明。词典可使用 `i18n(my_pack:title)` 这样的顶层键，也可使用 `i18n(my_pack:info.name)` 这样的嵌套键。

Keep the namespace and version stable. The manager previews the name, author and description referenced by the manifest even when the mod is disabled. It supports both top-level keys such as `i18n(my_pack:title)` and nested keys such as `i18n(my_pack:info.name)` in the mod’s own namespace.

```json
{
  "info": {
    "namespace": "my_pack",
    "version": "0.1.0",
    "name": "i18n(my_pack:info.name)",
    "description": "i18n(my_pack:info.description)"
  }
}
```

物品的显示名称、配方说明、任务文本和面板标签都可以使用 `i18n(my_pack:market.title)`。标识、资源路径、动作和查询参数保持原值。下拉列表每行一个选项，翻译时保留行数和顺序。

Use `i18n(my_pack:market.title)` in display names, recipe descriptions, quest text and UI labels. Leave IDs, paths, actions and query arguments unchanged. Keep the number and order of lines in combo boxes.

## Rust DLL

动态文本使用从零开始的参数。译文可以调整参数顺序，数值精度仍由 Rust 控制。把返回的消息交给显示控件或公告，客户端按自己的语言读取。

For dynamic text, use zero-based placeholders. Translations can reorder arguments. Format numbers on the Rust side. Send the result to a display control or notification for the viewing client to translate.

```rust
use sh_mod_api::{Call, UI_LABEL, message};

//在面板回调中显示库存和预留数量。
unsafe fn show_stock(call: &Call<'_>, stock: i64, reserved: i64) {
    let text = message("my_pack:market.stock", &[
        format_args!("{stock}"), format_args!("{reserved}"),
    ]);
    unsafe { call.send(UI_LABEL, "", &text, 0); }
}
```

发布时带上整个 `locales/` 目录。缺失词条按当前语言、英文、简体中文的顺序查找。新增语言文件后重新加载内容。可参照 [Gunner](gunner/src/lib.rs) 和 [Foundry](examples/foundry/manifest.json)。

Ship the entire `locales/` directory. Missing keys are looked up in the selected language, then English, then Simplified Chinese. Reload content after adding a new file. See the [Gunner panel](gunner/src/lib.rs) and [Foundry manifest](examples/foundry/manifest.json).
