# Mod localization

Original Chinese document: [Localization.md](Localization.md)

Place UTF-8 JSON files in `locales/`, at the same level as the manifest inside the mod directory or `.smod`. The manifest namespace in the example below is `my_pack`, and each dictionary only contains relative keys for its own package. Dictionary names use language codes. Game settings list the mounted languages.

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

## Manifest and content

Keep the fixed `namespace` and `version` in `manifest.json`'s `info`. When a mod is disabled, the manager previews the package's name, author, and description using the manifest references. Dictionaries can use top-level keys like `i18n(my_pack:title)` or nested keys like `i18n(my_pack:info.name)`.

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

Item display names, recipe descriptions, quest text, and panel labels can all use `i18n(my_pack:market.title)`. Keep identifiers, resource paths, actions, and query parameters unchanged. Dropdown lists have one option per line; preserve the number and order of lines when translating.

Use `i18n(my_pack:market.title)` in display names, recipe descriptions, quest text and UI labels. Leave IDs, paths, actions and query arguments unchanged. Keep the number and order of lines in combo boxes.

## Rust DLL

Dynamic text uses zero-based arguments. Translations can reorder the arguments, while numeric precision is still controlled by Rust. Pass the returned message to a display control or an announcement, and the client reads it in its own language.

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

Include the entire `locales/` directory when publishing. Missing entries are looked up in the current language, then English, then Simplified Chinese. Reload content after adding language files. See [Gunner](gunner/src/lib.rs) and [Foundry](examples/foundry/manifest.json) for examples.

Ship the entire `locales/` directory. Missing keys are looked up in the selected language, then English, then Simplified Chinese. Reload content after adding a new file. See the [Gunner panel](gunner/src/lib.rs) and [Foundry manifest](examples/foundry/manifest.json).
