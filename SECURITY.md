# 安全说明

## 报告漏洞

请通过 [GitHub 私密漏洞报告](https://github.com/chezhou9413/StonehearthRustRe/security/advisories/new) 提交受影响的提交号、运行环境、触发条件、影响范围和最小复现步骤。请先移除令牌、本机路径、其他玩家身份和连接地址等敏感信息。修复公开前请避免在公开 Issue 或 PR 中披露利用细节。

Please use [private vulnerability reporting](https://github.com/chezhou9413/StonehearthRustRe/security/advisories/new). Include the affected commit, impact and minimal reproduction steps. Remove personal data and credentials.

## 使用玩家模组

- 原生 DLL 在游戏或服务端进程内执行，具有相应进程的权限。启用前要核对发布者、源码和二进制来源。
- 源码补丁会在本机编译进定制程序。开始构建前应审查补丁内容和依赖，使用独立输出目录。
- 联机时的内容校验用于发现两端差异。哈希一致并不能证明模组安全。不要因为加入某个服务器就信任陌生的 DLL。
- 游戏安装目录只用于读取外部资源。分享项目、日志片段或复现材料前请移除本机配置和玩家数据。
