# 建材与建筑画刷

建材用同一个材料表达式连接资源表和画刷表。下面的片段假设 `marsh:resources:reed_bundle` 已经是能从收获或生产中取得的物品，其实体的 `stonehearth:catalog.material_tags` 包含 `reed`、`resource`。物品和图标路径由模组提供。

在模组的 `manifest.json` 里合并两张表。

```json
{
  "mixintos": {
    "stonehearth:data:resource_constants": "file(data/materials.json)",
    "stonehearth:build:brushes": "file(data/brushes.json)"
  }
}
```

## 定义一件材料能铺多少格

在 `data/materials.json` 中为每种建材提供一组完整的资源字段。具备建造图标的资源参与建材编译。普通堆叠资源无需提供这两个图标。

```json
{
  "resources": {
    "reed resource": {
      "name": "芦苇束",
      "icon": "/marsh/images/reed.png",
      "builder_icon": "/marsh/images/brush_reed.png",
      "builder_icon_hover": "/marsh/images/brush_reed_hover.png",
      "default_resource": "marsh:resources:reed_bundle",
      "stacks": 120
    }
  }
}
```

- `default_resource` 指向已经注册的物品。工地也接受同时具备表达式中全部标签的替代物。拆除按回收比例返还默认物品，最后不足一件的部分保留为余料。
- `stacks` 是每件可铺设的格数，取 1 至 65536 的整数。不同材料分开计价。上例中 121 格需要 2 件，有 1 格可用余料时只需再领 1 件。已预约和已领走的实物各抵扣一次。
- 可选的 `auto_queue_crafter_job` 填现有职业别名，开工自动下单时按该职业制作默认物品的配方计算批数。`builder_sound_uri` 可指定设计器使用该建材时播放的音效。

## 把画刷分配到建材

在 `data/brushes.json` 中按构件和完整材料表达式分组。同一色号或图案可以用于多个构件，须保持同一建材归属。

```json
{
  "always_available": {
    "reed resource": {
      "colors": {
        "#C7AA63": { "display_name": "晒干的芦苇" }
      }
    }
  }
}
```

`always_available` 给墙、柱和方块提供通用色板。`wall`、`column` 和 `voxel` 分别添加专用画刷。楼梯使用方块色板，楼板和道路还会采用 `pattern` 中的 `patterns`。屋顶单独读取 `roof`，屋面图案的 URI 须指向符合屋面矩阵布局的 QB 文件。

要把一支已有画刷改由另一种建材结算，在旧组的 `colors` 或 `patterns` 内用 `"mixintypes": { "#C7AA63": "remove" }` 移除原键，再将画刷声明到新组。需要两种材料共用同一颜色时，可以给新组的键显式加上完整标签，如 `#C7AA63@reed resource`。预设蓝图也应使用对应的完整画刷键。

## 蓝图、存档和多人

木材、石料、黏土、陶砖保留编号 0 至 3。扩展项按合并后的材料表达式排序，模组数据始终用标签和 URI 引用。自建模板保存扩展标签，读取时按本次启用的模组重新匹配。缺少实际用到的材料时跳过该模板并记录原因。

城镇存档和联机双方需要一致的建材顺序、默认物品、适用物品和每件格数。画刷归属和自动下单职业也参与联机定义校验。
