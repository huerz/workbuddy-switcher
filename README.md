# wb-switcher

WorkBuddy / CodeBuddy 账号切换器的**原生重写**：Rust + egui + SQLite，单 exe，没有 WebView。

原项目 [changexbc/workbuddy-switch](https://github.com/changexbc/workbuddy-switch) 是 Tauri 2 + React 的桌面应用（Rust 内核 + 网页前端）。本项目把界面换成 egui、把账号存储从整文件 JSON 换成 SQLite，重新实现同一件事：**在本机多个 WorkBuddy 账号之间一键切换登录态**。

不是 fork，代码不来自原项目；只对齐磁盘上的数据格式（认证文件结构、备份文件命名、旧账号 JSON），因此两者可以共用同一份 `~/.wb-switch` 数据。与原项目作者无关联，非官方产品；WorkBuddy 是腾讯的商标，本项目与腾讯无关。

## 当前实现范围

| 能力 | 状态 | 说明 |
|---|:---:|---|
| 账号库 | ✅ | SQLite；导入本机登录态、粘贴导入、导出、备注、显示字段、删除 |
| 账号切换 | ✅ | 备份 → 关闭客户端 → 写认证 → 启动，带进度与逐步结果 |
| 国内版 / 国际版 | ✅ | 两个档位各自独立的登录态文件与账号分区 |
| 当前登录识别 | ✅ | 按 token 值比对，卡片上标「当前登录」 |
| 切换日志 | ✅ | 成功 / 失败、目标账号、备份路径，可清空 |
| 旧数据迁移 | ✅ | 首次启动导入原项目 `accounts.json`（幂等，不删原文件） |
| 版本检查 | ✅ | 读 GitHub Releases / Tags，只提示不自动替换 |
| 命令行 | ✅ | `--status` / `--list` / `--switch` |
| 会话复制 / 关联会话 | ❌ | 原项目核心卖点之一，依赖各客户端私有会话库，未移植 |
| 积分、Token 统计 | ❌ | 依赖官方计费接口与响应结构，未移植 |
| OAuth 扫码登录 | ❌ | 需要完整设备码流程与回调处理，未移植 |
| CodeBuddy CLI / IDE / VS Code / JetBrains 切换 | ❌ | 每端一套配置布局与注入逻辑，未移植 |
| 自动轮换、悬浮窗、托盘 | ❌ | 未实现 |

没做的部分不做「看起来支持」：界面上没有入口，比给一个点了报错的按钮更诚实。

## 目录结构

与原项目同构：cargo workspace + `crates/wb-switch-core` 业务内核 + 一个宿主 crate。差异只在宿主——原项目是 `src-tauri`（Tauri + React），本项目是 `crates/wb-switch-app`（egui）。

```
.
├── Cargo.toml                    # workspace + 公共依赖/版本
├── crates/
│   ├── wb-switch-core/           # 业务内核，不依赖任何 GUI
│   │   └── src/
│   │       ├── lib.rs
│   │       └── modules/
│   │           ├── account.rs     # 账号模型与展示字段
│   │           ├── auth_file.rs   # 认证文件读取、合并写入、导入导出
│   │           ├── config.rs      # 数据目录、时间与原子写
│   │           ├── process.rs     # 进程关闭与探测、打开目录/链接
│   │           ├── store.rs       # SQLite 账号库与日志（原项目为 accounts.json）
│   │           ├── switch.rs      # 切换编排
│   │           ├── update.rs      # 版本检查
│   │           └── variant.rs     # 国内版/国际版档位
│   └── wb-switch-app/            # 宿主层
│       └── src/
│           ├── main.rs            # 入口 + 命令行
│           ├── app.rs             # 状态机与后台任务
│           └── ui/                # accounts / logs / settings
└── .github/workflows/ci.yml
```

模块文件名与原项目 `crates/wb-switch-core/src/modules/` 一一对应，读原项目的人不需要换脑子。没有 `src-tauri`、`src/`（React）、`crates/wb-switch-server`、`vendor/`：WebView 前端与 WebUI 服务端在本项目里不存在，摆空壳目录只会误导。

## 设计要点

这些是原项目踩过的坑，重写时按同样的口径处理：

1. **合并而不是覆盖认证文件**。`workbuddy-desktop.info` 里有 `account / auth / accounts / allAccounts` 四段，`allAccounts` 是客户端本地的账号列表。整文件覆盖成「只有目标账号」会让官方客户端里的账号历史消失，所以写入时先读旧文件、按 uid 去重并入目标账号再回写。
2. **写之前必须让客户端退出**。它退出时会用内存里的旧登录态覆盖文件，导致「切了但没生效」。所以先 `taskkill` 并对同名进程做精确匹配（`WorkBuddy` 不会误伤 `WorkBuddyAI`），等进程真的消失再写。
3. **加密 token 原样回写**。WorkBuddy 5.6 起 `accessToken` 可能是 `{"$wbEncrypted": …}` 信封，任何「取成字符串」的转换都会把信封写成空串、直接毁掉登录态。本版把 token 存成 JSON 值，只做搬运。
4. **写后校验 + 清退出标记**。写完立刻回读按值比较 token；再删除 `*.info.logged-out`（存在该标记时客户端会忽略凭据，即使认证文件是好的）。
5. **SQLite 而不是整文件 JSON**。单条账号的增删改不再重写整个账号库，切换日志与界面设置也有了落地位置（WAL 模式，写操作不会因为界面同时在读而卡住）。
6. **egui 而不是 WebView**。没有 WebView2 运行时依赖，启动更快、安装包更小、不需要 IPC 序列化层。

## 构建

```bash
cargo build --release
```

产物：`target/release/wb-switcher.exe`（Windows）。`rusqlite` 用 bundled 特性，不依赖系统 SQLite。

依赖：Rust 1.85+（本项目在 1.100 上验证）。

## 使用

1. 先在 WorkBuddy 客户端登录一个账号
2. 打开 wb-switcher → 「导入本机登录」（国际版点「导入国际版登录」）
3. 换一个账号登录客户端后再次导入，账号库就有两条
4. 点任意账号的「切换」，勾选「关闭客户端」「备份」「重启客户端」后确认

「显示」下拉决定卡片标题显示邮箱、昵称、手机号还是备注——同一账号在不同场景下的辨识方式不同，这一项只影响界面，不影响写入的凭据。

## 命令行

```bash
wb-switcher --status          # 本机当前登录的账号
wb-switcher --list            # 账号库列表（id / 档位 / 名称 / uid / 到期）
wb-switcher --switch <uid|id> # 直接切换，输出每一步进度
```

Windows 下程序是 GUI 子系统，命令行模式会挂到父进程控制台再输出。

## 数据位置

| 内容 | 路径 |
|---|---|
| 账号库 | `~/.wb-switch/wb-switcher.db` |
| 切换前备份 | `~/.wb-switch/backups/` |
| 国内版登录态 | `%LOCALAPPDATA%\CodeBuddyExtension\Data\Public\auth\workbuddy-desktop.info` |
| 国际版登录态 | `%LOCALAPPDATA%\CodeBuddyExtension\Data\Public\auth\workbuddy-desktop-ai.info` |

macOS 为 `~/Library/Application Support/CodeBuddyExtension/Data/Public/auth/`，Linux 为 `~/.local/share/CodeBuddyExtension/Data/Public/auth/`。可用 `WB_SWITCHER_HOME` / `WB_SWITCHER_DB` 覆盖前两项。

## 安全边界

- 账号库里的 token 是**明文**（或客户端给的加密信封），数据库本身没有加密。「导出」得到的是完整凭据，别分享。
- 本程序只读写本机文件，除版本检查外不发起网络请求，不上传任何凭据。
- 切换前默认备份认证文件，出错可以手动把 `backups/` 里的文件复制回去。

## 许可证

MIT。原项目同样以 MIT 发布，保留其版权声明 `Copyright (c) 2026 wb-switch`。