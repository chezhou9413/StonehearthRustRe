# 语言包与翻译覆盖

玩家可在当前目录添加 UTF-8 文件，例如 `ja.json`。启动时会读取语言包，在设置中可切换已加载的语言。`_meta.code` 缺省时采用文件名中的语言代码。

```json
{
  "_meta": { "code": "ja", "name": "日本語" },
  "ui": { "title": { "singleplayer": "シングルプレイ" } }
}
```

- 内置中英文词典保存在 `assets/base/locales/`。用户词典最后加载，上例覆盖 `ui.title.singleplayer`。
- 目录模组和 `.smod` 归档的词典放在包内 `locales/`。词条使用模组命名空间。例如 `my_pack` 的 `greeting` 可通过 `i18n(my_pack:greeting)` 引用。
- 普通翻译键依次查询当前语言、英文和简体中文，均缺失时显示键名。提供默认文本的查询在英文也缺失时显示该文本。

## 翻译本体和模组

在本目录覆盖模组译文时，要加上命名空间。例如 `en.json` 中的 `{"gunner":{"info":{"name":"Copperwing Patrol"}}}` 会覆盖枪手模组的名字。更新时保留 `{0}`、`{1}`、`{name}` 等参数。下拉选项用换行分隔，选项数量和顺序需与原文一致。详见 [Mod SDK 多语言说明](../ModSDK/Localization.md)。

## Contributing a language

Use `assets/base/locales/en.json` as a reference. Add a UTF-8 file such as `fr.json` here, set `_meta.code` to `fr` and `_meta.name` to `Français`, and translate the entries you want to override. Preserve placeholders and the order of menu choices. Select your language in **Settings → System → Language**. Reload content or restart after adding a new dictionary.

User files in this folder are loaded last. Include the namespace when overriding a mod, for example `{"gunner":{"info":{"name":"Copperwing Patrol"}}}`. Mod authors can ship translations in their own packages. See the [Mod SDK localization guide](../ModSDK/Localization.md).
