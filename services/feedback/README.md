# 旧版反馈 Worker

此目录记录旧版本使用的 GitHub 转发服务。新版游戏使用独立维护的自建反馈平台，玩家操作见[问题反馈](../../docs/Install-zh-CN.md#问题反馈)。下文仅适用于旧客户端。

玩家从主菜单或 Esc 菜单提交时，客户端向 Worker 的 `POST /feedback` 发送 JSON。GitHub App 只在 `chezhou9413/StonehearthRustRe` 创建公开 Issue。玩家不需要登录。描述、游戏版本、分类和勾选的当前环境会公开。没有上传存档或截图的接口。

## 查找日志

1. 从 Issue 末尾复制日志编号。没有编号表示没有附带日志。
2. 在 Cloudflare 控制台打开 Worker `stonehearth-rust-feedback`，进入绑定的 `REPORTS` 命名空间，切到 **KV Pairs**。
3. 在 **Search keys by prefix** 中输入 `log:` 和完整编号，打开对应的值即可查看。日志保存 30 天，仍可能含有未识别的个人信息，请勿直接转发。

`receipt:` 开头的键缓存提交内容对应的 Issue 编号，10 分钟后过期。KV 同步有延迟，并发请求仍可能重复。请求限制在每个 Cloudflare 节点分别生效，每个来源每分钟 2 次，整个接收端每分钟 6 次。

## 更新服务

从项目根目录使用已登录的 Wrangler 4 部署。部署前核对账号和 Worker 名称，避免创建另一套存储。

```powershell
wrangler deploy --config services/feedback/wrangler.jsonc
```

首次部署由 Wrangler 创建并绑定 KV。现有服务更新时沿用 Worker Secret `GITHUB_APP`。该值是 JSON，包含 GitHub App 的 `clientId` 和 `pkcs8`。后者为私钥的 PKCS#8 DER 数据经 Base64 编码后的字符串。仅在 Cloudflare 的加密 Secret 中配置，切勿写入源码、客户端、安装包或普通变量。应用只需目标仓库的 Issues 读写和元数据读取权限。

如果更换接收域名，需同步更新 `crates/sh_client/src/feedback/report.rs` 的 `ENDPOINT` 并重新打包。
