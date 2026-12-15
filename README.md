# Sirius

[中文](README.md) · [English](README.en.md) · [日本語](README.ja.md)

基于 Rust (`sod-core`) 与 Flutter 构建的某个已停服移动端剧场偶像音游私服服务端、Web 玩家门户及移动端控制面板。

## 部署

独立部署推荐 Linux / macOS；需安装 Rust 工具链与 Flutter SDK（用于构建 Web 静态产物）。

```bash
cd rust
cargo build --release --bin sod-server

cd ../app
flutter pub get
flutter build web --release --base-href /
```

或使用 Docker Compose（默认 SQLite）：

```bash
cd deploy
docker compose up -d --build
# 启用内置 MySQL 8.4（需配置 deploy/docker-compose.yml 中的 SOD_DATABASE_URL）：
# docker compose --profile mysql up -d --build
```

移动端构建（包名 `host.hoshino.sirius.mobileserver`）：

```bash
# Android（需 Android NDK + cargo-ndk）
./scripts/build_android_jni.sh
cd app && flutter pub get && flutter build apk --release

# iOS（需 macOS + Xcode，开启 Network Extensions 与 App Groups）
./scripts/build_ios_xcframework.sh
```

## 运行

```bash
./rust/target/release/sod-server \
  --data-dir /var/lib/server-of-dreams \
  --web-dir ./app/build/web \
  --local-assets-dir /opt/server-of-dreams/_data/assets
```

启动后访问 `http://<IP>:18080/`（玩家门户）与 `http://<IP>:18080/admin/`（管理后台）。

| 项目文档 / 参考 | 链接 |
|---|---|
| 架构说明 | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| 完整 API 文档 | [docs/API.md](docs/API.md) |
| 开发者 Open API 与授权 | [docs/OPEN_API.md](docs/OPEN_API.md) |
| 安全配置清单 | [SECURITY.md](SECURITY.md) |
| 归属与修改声明 | [NOTICE](NOTICE) |
| 贡献指南 | [CONTRIBUTING.md](CONTRIBUTING.md) |
| 游戏资源源 | [asset-of-dreams](https://github.com/Ryota537/asset-of-dreams) |

## 配置

常用启动参数与环境变量（亦可在 Web 管理后台运行期保存至 `config.json`）：

| 参数 | 环境变量 | 默认值 | 说明 |
|---|---|---|---|
| `--data-dir <DIR>` | `SOD_DATA_DIR` | `./sod_data` | 数据库、自制谱、缓存与证书目录 |
| `--http-port <PORT>` | `SOD_HTTP_PORT` | `18080` | Web 门户 `/` 与管理后台 `/admin/` 端口 |
| `--https-port <PORT>` | `SOD_HTTPS_PORT` | `18443` | 游戏 HTTPS API 与资源服端口 |
| `--realtime-port <PORT>` | `SOD_REALTIME_PORT` | `18444` | MagicOnion Realtime (`h2c`) 端口 |
| `--lan-dns` / `--no-dns` | `SOD_DNS_ENABLED` | 启用 | 内置 DNS（`--dns-port`，默认 `5353`） |
| `--public-ip <IP>` | `SOD_PUBLIC_IP` | 自动探测 | DNS 返回的局域网/公网服务端 IP |
| `--unlock-all-music` | `SOD_UNLOCK_ALL_MUSIC` | `false` | 全局乐曲全解 |
| `--allow-guest-register` | `SOD_ALLOW_GUEST_REGISTER` | `false` | 是否允许游戏内注册（默认强制 Web 引继登录） |
| `--admin-token <TOK>` | `SOD_ADMIN_TOKEN` | 空 | `/_sod/*` 管理接口鉴权令牌 |
| `--web-dir <DIR>` | `SOD_WEB_DIR` | 自动探测 | Flutter Web 构建目录 |
| `--local-assets-dir <DIR>` | `SOD_LOCAL_ASSETS_DIR` | 空 | 已解压本地游戏资源根目录 |
| `--enable-zip-streaming` | `SOD_ENABLE_ZIP_STREAMING` | `false` | 启用 ZIP Range 流式资源与索引 |
| `--webdav-url` / `SOD_S3_ENDPOINT` | 见 `--help` | 空 | WebDAV / S3 兼容远程资源存储 |
| `player_portal.site_title` / `site_logo_url` | `config.json` | `"Sirius"` / `""` | Web 门户标题与自定义网站 Logo（可在后台上传设置） |

## 功能

✅ 已实现 · 🚧 部分支持/持续完善

| 功能 | 状态 | 功能 | 状态 |
|---|:--:|---|:--:|
| Web 引继码 + 动态密码登录与设备管控 | ✅ | 角色养成 / 觉醒 / Sense / 才能开花 | ✅ |
| MasterData 下发与资源多后端存储 | ✅ | 角色/全局星级奖励、饰品强化 | ✅ |
| 好友系统、礼物箱与公告横幅 | ✅ | 剧团故事、角色支线、漫画与剧情奖励 | ✅ |
| 抽卡与卡池管理 | ✅ | Poster / Photo 相册与自定义名片 | ✅ |
| Live 打歌、结算与成绩排行榜 | ✅ | 音乐课程、训练、兑换所与商店 | ✅ |
| SpRate 计算（含 Stella / Olivier） | ✅ | 乐曲收藏夹与全曲目解锁开关 | ✅ |
| 自制谱审核、3D 预览、自动转码封装封面/音频 | ✅ | 推送自制谱自动收藏与搜索管理 | ✅ |
| 账号操作后对在线设备定向推送维护踢出 | ✅ | 玩家 Web 门户与管理员 Web 控制台 | ✅ |
| 自定义网站标题与 Logo（含浏览器图标） | ✅ | 内置 `smoltcp` 分流 VPN / LAN DNS / 转发 | ✅ |
| MagicOnion 实时多人 Live / 剧团聊天 | 🚧 | 活动排行与周期功能覆盖 | 🚧 |

## 致谢

- [UnknownSekai/server-of-dreams](https://github.com/UnknownSekai/server-of-dreams)：上游服务端协议设计与参考（GPL-3.0）
- [Ryota537/asset-of-dreams](https://github.com/Ryota537/asset-of-dreams)：游戏资源 ZIP Range 数据源
- [TeamOpenSirius/SiriusChartViewer](https://github.com/TeamOpenSirius/SiriusChartViewer)：Web 3D 谱面预览引擎（GPL-3.0-only）
- 上游致谢：[t-wy](https://github.com/t-wy)（User ID 哈希）、[wds-sirius/Adv-Resource](https://github.com/wds-sirius/Adv-Resource)（剧情资源）、[Alehero](https://github.com/Alehero/yumesute-preservation-server) / [ulong32](https://github.com/Alehero/yumesute-preservation-server/issues/1)（SpRate 算法）

## 开源协议与声明

- **开源协议**：依据 **GNU General Public License v3.0 (GPL-3.0)** 分发，完整文本见 [LICENSE](LICENSE)，修改说明见 [NOTICE](NOTICE)。
- **品牌自定义与署名要求**：支持自定义网站名称与 Logo；依据 **GPL-3.0 第 7(b) 条**，在二次分发、修改或公开部署传播时，**不得删除、隐藏或禁用 Credits（关于/致谢）页面**及其作者与上游署名信息。
- **免责声明**：仅供学习、技术研究与个人数据保存使用，与原游戏版权方及官方运营无关；仓库内不包含任何受版权保护的游戏资源或专有密钥。
