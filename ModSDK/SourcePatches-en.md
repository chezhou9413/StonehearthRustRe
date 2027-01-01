# Patching Rust source code

Original Chinese document: [SourcePatches.md](SourcePatches.md)

`tools/sh_patch.exe` compiles Rust code blocks provided by mods into a separate set of programs. It can locate free functions with a function body, private methods, generic functions, impl methods and trait default methods inside the workspace's `crates`. It doesn't write to the original files, the current game, config or saves. In the installed version, the project source code is in `ModSDK/source`; a local development folder uses the source in the root folder directly.

**Source patches require access to the private IronVoxel engine.** The installer only includes the game source code. Clone `chezhou9413/IronVoxel` next to the game directory; for example, if the game is in `E:\Games\StonehearthRustRe`, place the engine in `E:\Games\IronVoxel`. The tool references this path in the working copy and skips engine files in older SDKs. Normal data mods and standalone ModSDK DLL examples do not need the engine source code.

First install a Windows x64 Rust toolchain that supports Rust 2024, plus a linker, and make sure the current terminal can find `cargo`. The first build needs to fetch the dependencies specified in `Cargo.lock`. Only compile code you have reviewed or trust.

## Building source patches

1. Put your patch mod under the game's `mods`.
2. Rescan in the manager, enable the mod, check the code and tick trust. Save the order and exit the game. The normal version shows a "not compiled" notice.
3. Open PowerShell in the game root folder. The output path must be outside the game folder, its parent folder must already exist, and the last-level folder must not exist yet.

```powershell
& .\ModSDK\tools\sh_patch.exe (Get-Location).Path 'E:\StonehearthCustom'
```

The tool shows the final package order, target functions and processing order. Under the output folder, `source` is the working copy, `cache` is the build cache, and `game` contains the client, dedicated server, core package and enabled extensions. It reuses the local original game's resource path. To use it on another computer, set each machine's own `asset_paths.json` again; every player should check where packages came from and their trust settings.

When several mods change the same function, specify constraints with `before` or `after`. Explicit constraints take priority over numeric priority within the same phase.

## Writing your own

The manifest uses the same load-order fields. Folder packages declare source patches through `data/rust_patches.json`; pure source packages don't need a DLL. Each `body` is a UTF-8 `.rs` file inside the package, and it may contain only one code block with braces. Multiple records for the same method need their own unique `id`.

| Field | Meaning |
| --- | --- |
| `id` | Unique patch name, which must start with this package's namespace |
| `file` | From the project root, points to a Rust source file under `crates/` |
| `function` | Path within the file; nested modules, types and functions are joined with `::`. Trait implementations use `<类型 as Trait>::方法`, keeping the generic parameters from the source file |
| `phase` | `prefix`, `replace`, `postfix`, `statement`, `fields`, `variants`, or `methods` |
| `anchor` | Used only by `statement`; enter one complete top-level Rust statement from the target function body |
| `before`, `after`, `priority` | Same topological sorting and priority rules as DLLs; sorting across phases is an error |
| `body` | Code file relative to the mod root folder |

A prefix runs before the original calculation and can access the parameters and `self`. Using `break 'sh_original 返回值;` skips the remaining prefixes and the original calculation and continues with the postfixes. A plain `return` exits the whole function. A postfix reads or modifies the return value through `sh_result`. A full replacement keeps the original signature and scope and must return the correct type. A function can have only one full replacement; prefixes and postfixes can exist alongside it.

Use `statement` for partial replacements. For example, use `"anchor": "let cost = count * 2;"` with a file containing `{ let cost = count * 3; }`. The tool first applies full replacements, then matches syntax tokens one by one in order. Whitespace and ordinary comments do not participate in matching; if no match or multiple matches are found, the build stops.

The following three operations write `function` as the path to a type within the module. The file still wraps its content in a pair of braces.

- `fields` adds a field to a struct with named fields, for example `{ pub charges: u16, }`.
- `variants` adds a variant to an enum, for example `{ Charged(u16), }`.
- `methods` adds a method to the uniquely matching inherent `impl`; it does not apply to trait implementations.

Adding fields requires updating construction sites, and adding enum variants requires updating exhaustive match branches. When changing save or network structures, clients and servers must use the same custom build.

The tool locates the original text using the syntax tree. It stops on ambiguous function names, duplicate replacements, sorting cycles, or changing an outer function and a nested function at the same time. Functions generated by macros without their own source body, external dependencies, compiler built-ins and already compiled machine code are out of scope. Const functions or functions that never return only support full replacement. Borrowing, move semantics, conditional compilation and type rules are still decided by the Rust compiler. If compilation fails, check the tool output and the working copy, fix it, and choose a new output folder.

After changing source patch contents, enabling/disabling them or their execution order, regenerate from the normal version. The patch summary is checked when the customized version starts and in multiplayer. Multiplayer groups should use programs and DLLs from the same build. The customized version has no feature to automatically update a running executable.
