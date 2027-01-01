# Language Packs and Translation Overrides

Original Chinese document: [README.md](README.md)

Players can add UTF-8 files to the current folder, for example `ja.json`. Language packs are read at startup, and you can switch between loaded languages in Settings. If `_meta.code` is missing, the language code in the file name is used.

```json
{
  "_meta": { "code": "ja", "name": "日本語" },
  "ui": { "title": { "singleplayer": "シングルプレイ" } }
}
```

- The built-in Chinese and English dictionaries are stored in `assets/base/locales/`. User dictionaries are loaded last; the example above overrides `ui.title.singleplayer`.
- Dictionaries for folder mods and `.smod` archives go in `locales/` inside the package. Entries use the mod's namespace. For example, `my_pack` from `greeting` can be referenced as `i18n(my_pack:greeting)`.
- A normal translation key is looked up in the current language, then English, then Simplified Chinese; if none has it, the key name is shown. Lookups that provide default text show that text if English doesn't have it either.

## Translating the base game and mods

Include the namespace when overriding mod translations in this directory. For example, `{"gunner":{"info":{"name":"Copperwing Patrol"}}}` in `en.json` overrides the name of the Gunner mod. Preserve parameters such as `{0}`, `{1}`, and `{name}` when updating. Dropdown options are separated by line breaks, and the number and order of options must match the original. See the [Mod SDK localization guide](../ModSDK/Localization-en.md) for details.

## Contributing a language

Use `assets/base/locales/en.json` as a reference. Add a UTF-8 file such as `fr.json` here, set `_meta.code` to `fr` and `_meta.name` to `Français`, and translate the entries you want to override. Preserve placeholders and the order of menu choices. Select your language in **Settings → System → Language**. Reload content or restart after adding a new dictionary.

User files in this folder are loaded last. Include the namespace when overriding a mod, for example `{"gunner":{"info":{"name":"Copperwing Patrol"}}}`. Mod authors can ship translations in their own packages. See the [Mod SDK localization guide](../ModSDK/Localization-en.md).
