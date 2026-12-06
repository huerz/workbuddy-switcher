# wb-switcher

轻量账号切换工具，面向 WorkBuddy 与 CodeBuddy。Rust + egui + SQLite，单 exe，无 WebView。

## 定位

独立重写，与原项目作者无关联。非官方产品，纯公益非商业用途。

原项目：<https://github.com/changexbc/workbuddy-switch>

WorkBuddy 是腾讯的商标。本项目与腾讯无关。

## 技术栈

| 层 | 选型 |
|---|---|
| 语言 | Rust 1.100+ |
| 界面 | egui / eframe 0.31 |
| 存储 | SQLite（rusqlite bundled） |
| HTTP | reqwest + native-tls（走 Windows 系统证书） |

HTTP 层用 native-tls 而不是 rustls 内置根证书。这样在 TLS 拦截环境下能正常访问 GitHub，避免原项目 `code=-1` 的问题。

## 当前状态

MVP 阶段。已实现：

- [x] egui 窗口骨架
- [ ] 账号列表与切换
- [ ] SQLite 持久化
- [ ] GitHub 版本检查
- [ ] 系统托盘

## 构建

```bash
cargo build --release
```

产物在 `target/release/wb-switcher.exe`。

## 许可证

MIT。保留原项目版权声明 `Copyright (c) 2026 wb-switch`。
