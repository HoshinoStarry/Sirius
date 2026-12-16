# Sirius · 独立服务端部署指南 (`sod-server`)

独立服务器部署版将纯 Rust 游戏服务端、资源服、MagicOnion Realtime 服务、内置 DNS 服务与**统一 Flutter Web 前端（玩家门户 `/` + 管理后台 `/admin/`）**合为单一可执行文件 `sod-server` + 静态前端目录，支持在 Linux VPS、Docker Compose、macOS 或家用 NAS 上运行。

---

## 1. 一键启动（Linux / macOS 本机）

```bash
./deploy/run-server.sh --unlock-all-music --admin-token my-secret-token
```

`deploy/run-server.sh` 会自动检查并使用 `--base-href /` 构建统一 Flutter Web 前端（如尚未构建），编译 `sod-server`，并启动服务。启动后可访问：

- **玩家网页门户（Player Portal）**：`http://<服务器IP>:18080/`（网页商店直达：`http://<服务器IP>:18080/web-shop`）
- **Web 管理后台（Admin Console）**：`http://<服务器IP>:18080/admin/`
- **HTTPS API / 资源服**：`https://<服务器IP>:18443`
- **MagicOnion Realtime (`h2c`)**：`http://<服务器IP>:18444`
- **内置 DNS 服务**：`<服务器IP>:5353/udp`（若使用 root 或 `CAP_NET_BIND_SERVICE` 监听标准 `53` 端口，可加 `--dns-port 53`；不需要内置 DNS 时可加 `--no-dns`）

---

## 2. Docker / Docker Compose 部署

### 2.1 默认 SQLite 模式（零外部依赖）

```bash
cd deploy
docker compose up -d --build
docker compose logs -f
```

### 2.2 可选 MySQL 8.4 模式（`--profile mysql`）

`rust/sod-core` 默认启用纯 Rust `mysql-backend` 特性（无需 OpenSSL C 依赖）。如需使用 MySQL 8.4：

1. 编辑 `deploy/docker-compose.yml`，取消 `sod-server` 服务下 `SOD_DATABASE_URL` 的注释，并按需修改默认密码（需与 `mysql` 服务一致）：
   ```yaml
   SOD_DATABASE_URL: "mysql://sod:sod_password@mysql:3306/sod"
   ```
2. 使用 `mysql` profile 启动：
   ```bash
   cd deploy
   docker compose --profile mysql up -d --build
   ```

> [!IMPORTANT]
> 公网暴露部署时，请务必在 `deploy/docker-compose.yml` 中配置强随机 `SOD_ADMIN_TOKEN` 与 `SOD_JWT_SECRET`，并通过 Nginx / Caddy / Traefik 为 `18080` 端口提供 HTTPS 反向代理。详情请参阅 [../SECURITY.md](../SECURITY.md)。

---

## 3. Linux systemd 常驻部署

1. 构建统一前端与服务端二进制：
   ```bash
   cd app && flutter build web --release --base-href /
   cd ../rust && cargo build --release --bin sod-server
   ```
2. 将 `rust/target/release/sod-server` 拷贝至 `/opt/server-of-dreams/sod-server`，将 `app/build/web` 拷贝至 `/opt/server-of-dreams/web`。
3. 编辑 `deploy/sod-server.service`，取消注释并设置 `SOD_ADMIN_TOKEN`、`SOD_PUBLIC_IP`，按需添加 `SOD_JWT_SECRET`、`SOD_DATABASE_URL`、`SOD_LOCAL_ASSETS_DIR`。
4. 安装并启动服务：
   ```bash
   sudo cp deploy/sod-server.service /etc/systemd/system/
   sudo systemctl daemon-reload
   sudo systemctl enable --now sod-server
   ```

---

## 4. 数据库后端配置（SQLite / MySQL）

| 模式 | 配置方式 | 说明 |
| --- | --- | --- |
| **SQLite（默认）** | 留空或 `sqlite://...` | 自动在 `<data_dir>/sod.db` 创建并维护数据库，支持 `sod-server export-db <PATH>` 与 `/_sod/db/export` 导出一致化快照 |
| **MySQL 8.x（纯 Rust）** | `--database-url` 或 `SOD_DATABASE_URL` | 例如 `mysql://user:pass@127.0.0.1:3306/sod` 或 `mysqls://...`，启动时自动初始化全部 37 张 `InnoDB utf8mb4` 表 |

---

## 5. 资源存储模式（服务端已解压存储 vs ZIP 流式解压）

服务端部署推荐直接使用**已解压资源（Unpacked Storage）**，无需在服务端反复执行 ZIP 中央目录索引或流式解压：

1. **本地已解压目录（`local_assets_dir`）**
   - 启动时通过 `--local-assets-dir /path/to/assets` 或环境变量 `SOD_LOCAL_ASSETS_DIR` 指定，或在管理后台 `/admin/` → **资源** 页填写并点击 **测试目录**。
   - 目录结构直接对应 `/production/` 下的分类（如 `2d-assets/`、`3d-assets/`、`cri-assets/`、`Notations/`、`static-assets/`、`scenes/`、`master-data/production/mastermemory.db`）。
2. **WebDAV / S3 兼容对象存储（Cloudflare R2 / MinIO / 阿里云 OSS / AWS S3）**
   - 可通过命令行参数 / 环境变量（`--webdav-*` / `SOD_WEBDAV_*`、`--s3-*` / `SOD_S3_*`）直接启用，或在 `/admin/` → **资源** 页配置 `webdav_assets`（HTTP Basic Auth + `root_prefix`）与 `s3_assets`（内置纯 Rust AWS SigV4 签名，支持 `path_style`、虚拟主机模式与自定义 `public_base_url`），保存至 `<data_dir>/config.json` 并可一键连通性测试。
3. **关闭 / 开启 ZIP 流式索引（`--enable-zip-streaming` / `SOD_ENABLE_ZIP_STREAMING`）**
   - `sod-server` **默认启用服务端已解压模式（`disable_zip_streaming = true`）**，启动时跳过预构建 ZIP 索引与 Catalog 自动加载，并优先从已解压存储（`local_assets_dir` / WebDAV / S3）读取 `mastermemory.db` 与资源包。
   - 若不方便准备全量已解压资源，启动时传入 `--enable-zip-streaming`（或设置环境变量 `SOD_ENABLE_ZIP_STREAMING=true`，或在 `/admin/` → **资源** 页关闭“禁用 ZIP 流式索引”）即可回退使用 `asset-of-dreams` HTTP Range 流式 ZIP 解压引擎（可搭配 `--sync-on-start` 启动时同步索引）。

---

## 6. 命令行子命令、参数与环境变量

### 子命令 (`sod-server [COMMAND] [OPTIONS]`)

| 子命令 | 说明 |
| --- | --- |
| `serve` | 启动服务端、玩家门户 `/` 与管理后台 `/admin/`（默认） |
| `sync-assets` | 同步并索引 GitHub Release / 本地 ZIP 资源 |
| `unlock-all-music` | 对当前数据库中所有现有游戏账号执行一次乐曲全解 |
| `patch-clients` | 对 Android `.xapk`/`.apk` 与 iOS `.ipa` 执行客户端 Patch（支持 `--api-url` / `--android` / `--ios` / `--out-dir`） |
| `export-db <PATH>` | 导出一致化 SQLite 快照文件（仅 SQLite 后端支持） |
| `status` | 输出当前配置与数据库状态 JSON |

### 参数与环境变量

| 命令行参数 | 环境变量 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `--data-dir <DIR>` | `SOD_DATA_DIR` | `./sod_data` | 数据目录（`config.json`、`sod.db`、自制谱、MasterData、静态图床、导出等） |
| `--bind <IP>` | `SOD_BIND_ADDR` | `0.0.0.0` | TCP 监听地址 |
| `--http-port <PORT>` | `SOD_HTTP_PORT` | `18080` | HTTP 服务、玩家门户 `/` 与管理后台 `/admin/` 端口 |
| `--https-port <PORT>` | `SOD_HTTPS_PORT` | `18443` | 游戏 HTTPS API 与资源服端口 |
| `--realtime-port <PORT>` | `SOD_REALTIME_PORT` | `18444` | MagicOnion HTTP/2 StreamingHub (`h2c`) 端口 |
| `--lan-dns` / `--no-dns` | `SOD_DNS_ENABLED` | 启用 (`true`) | 启用或关闭内置 DNS 服务 |
| `--dns-port <PORT>` | `SOD_DNS_PORT` | `5353` | 内置 DNS UDP 监听端口 |
| `--public-ip <IP>` | `SOD_PUBLIC_IP` | 自动探测 | 内置 DNS 返回的服务器 IP |
| `--unlock-all-music` | `SOD_UNLOCK_ALL_MUSIC` | `false` | 全局自动开启乐曲全解 |
| `--allow-guest-register` | `SOD_ALLOW_GUEST_REGISTER` | `false` | 允许游戏内游客注册（`sod-server` 默认禁用，强制 Web 引继码+6位动态密码登录） |
| `--admin-token <TOK>` | `SOD_ADMIN_TOKEN` | 空（免鉴权） | `/_sod/*` 管理接口令牌（公网部署必设） |
| `--web-dir <DIR>` | `SOD_WEB_DIR` | 自动探测 | Flutter Web 构建产物目录（`index.html`） |
| `--local-assets-dir <DIR>` | `SOD_LOCAL_ASSETS_DIR` | 空 | 本地已解压资源根目录 |
| `--enable-zip-streaming` | `SOD_ENABLE_ZIP_STREAMING` | `false` | 启用 ZIP 流式索引（`sod-server` 默认禁用） |
| `--webdav-url <URL>` | `SOD_WEBDAV_URL` | 空 | WebDAV 资源根 URL（设置即启用） |
| `--webdav-user <USER>` | `SOD_WEBDAV_USER` | 空 | WebDAV 用户名 |
| `--webdav-pass <PASS>` | `SOD_WEBDAV_PASS` | 空 | WebDAV 密码 |
| `--webdav-prefix <PFX>` | `SOD_WEBDAV_PREFIX` | 空 | WebDAV 路径前缀 |
| `--s3-endpoint <URL>` | `SOD_S3_ENDPOINT` | 空 | S3 / R2 / MinIO 端点 URL（设置即启用） |
| `--s3-region <REG>` | `SOD_S3_REGION` | `auto` | S3 Region |
| `--s3-bucket <NAME>` | `SOD_S3_BUCKET` | 空 | S3 Bucket 名称（设置即启用） |
| `--s3-prefix <PFX>` | `SOD_S3_PREFIX` | 空 | S3 对象前缀 |
| `--s3-access-key <AK>` | `SOD_S3_ACCESS_KEY` | 空 | S3 Access Key ID |
| `--s3-secret-key <SK>` | `SOD_S3_SECRET_KEY` | 空 | S3 Secret Access Key |
| `--s3-path-style <BOOL>` | `SOD_S3_PATH_STYLE` | `true` | S3 Path-Style 访问（`true` / `false`） |
| `--s3-public-url <URL>` | `SOD_S3_PUBLIC_URL` | 空 | S3 公开直链 Base URL（可选） |
| `--jwt-secret <SEC>` | `SOD_JWT_SECRET` | 默认开发密钥 | 游戏会话 JWT 与 Web 玩家 JWT 签名密钥（公网部署必改） |
| `--github-mirror <URL>` | `SOD_GITHUB_MIRROR` | `https://gh-proxy.com/` | 全局 GitHub 镜像前缀（设为空字符串可直连） |
| `--database-url <URL>` | `SOD_DATABASE_URL` | 空（SQLite） | 数据库连接 URL（`mysql://...` 或 `mysqls://...` 启用 MySQL） |
| `--client-packages-dir <DIR>` | `SOD_CLIENT_PACKAGES_DIR` | `<data_dir>/clients/originals` | 原始客户端安装包目录（支持 `.xapk` / `.apk` / `.ipa`） |
| `--public-api-url <URL>` | `SOD_PUBLIC_API_URL` | 自动探测 | 对外 API 根地址（用于客户端 Patch 及直连 `/api/Environment` 返回） |
| `--sync-on-start` | `SOD_SYNC_ON_START` | `false` | 启动时在后台同步 ZIP 资源索引（需启用 ZIP 流式） |

---

## 7. 统一 Flutter Web 前端说明

前端与 Android / iOS 客户端共用同一套 Flutter 代码（`app/`），构建时必须使用根路径 `--base-href /`：

```bash
cd app
flutter build web --release --base-href /
```

- 访问 `/`：进入 **玩家门户**（账号注册/登录、创建或绑定游戏档案、导入导出 JSON 存档、复制引继码与 10 分钟轮换 6 位动态密码登录游戏、成绩与 Box 查看、CDKey 兑换、Web 商店、排行榜与协力房间看板、自制谱社区（支持 **Web 3D 谱面预览**、投稿自动 **Criware `.acb`/`.awb` 音频转码** 与 **定向推送至指定绑定账号**））。
- 访问 `/web-shop`：直接定位至玩家门户的 **Web 商店 / CDKey** 页面。
- 访问 `/admin/`：进入 **Web 管理后台**（右上角支持与玩家门户互切，并提供 **中文 / English / 日本語** 实时语言切换）。
- 也可通过管理后台右上角 **连接与鉴权** 图标，从浏览器连接远端服务器地址并配置 `X-Admin-Token`。

### 玩家入驻与游戏内引继码登录流程（默认无游客模式）

`sod-server` 默认启用 `require_web_takeover_login = true`，禁用游戏客户端直接游客注册（`/api/Account/Register`，若需恢复可在启动时传 `--allow-guest-register` / `SOD_ALLOW_GUEST_REGISTER=true`，或在 `/admin/` **设置** 页随时热切换无需重启）：
1. 玩家访问 `/` 注册独立的 Web 账号（已有游客玩家也可在注册/登录页直接填写游戏内 **引继码 + 密码** via `POST /_player/auth/register` / `login-with-takeover`，或导入导出的 **JSON 存档** 迁入并保留全部进度）；
2. 登录后在“档案与绑定”页 **创建新游戏账号**（`POST /_player/bindings/create-game-account`）、用已有引继码绑定或执行 **导入存档 JSON**（`POST /_player/bindings/import-save`）；
3. 在“游戏内引继码登录（6 位动态密码）”卡片复制 **引继码 (`linkage_code`)** 与每 **10 分钟（`600s`）** 轮换的 **6 位 TOTP 动态密码**（`GET /_player/bindings/:id/takeover-code`）；
4. 在游戏客户端登录界面选择 **引继 / Data Transfer**（`/api/Account/GetTakeOverAccount`）输入即可登入。

### 自制谱 3D 预览与 Criware 音频转码配置（`<data_dir>/config.json`）

- **`player_portal.chart_viewer_url`**：默认为 `https://teamopensirius.github.io/SiriusChartViewer/`（基于 GPL-3.0-only 的 `TeamOpenSirius/SiriusChartViewer`）；若需离线或内网自托管，可将其指向自托管路径（如 `/chart-viewer/`）。
- **`criware_converter_cmd`**：可选外部音频转换命令钩子（支持 `{input}`、`{acb}`、`{awb}`、`{music_id}` 占位符）。留空时默认使用内置流程：`ffmpeg` 转 CRI ADX（若环境无 `ffmpeg` 则自动回退至纯 Rust WAV→ADX 编码器）+ 纯 Rust `AFS2` (`.awb`) & CRI `@UTF` (`.acb`) 打包。所有用户投稿谱面与音频**必须经管理员审核通过后**方可向游戏客户端下发。

### 客户端自动 Patch 与分发（Android XAPK/APK & iOS IPA）

- 将原始 `.xapk`/`.apk` 与 `.ipa` 放入 `<data_dir>/clients/originals/`（或在管理后台 `/admin/` → **设置** → **客户端自动 Patch 与分发** 直接流式上传），也可配置 `SOD_CLIENT_PACKAGES_DIR` 与 `SOD_PUBLIC_API_URL`。
- 服务端启动或配置变更时自动执行纯 Rust Patch：
  - **Android (`.xapk` / `.apk`)**：自动合并拆分 APK（base + `UnityDataAssetPack` + `config.arm64_v8a`），修改 `sharedassets0.assets` 中的 API 地址，剔除 Play Split 强制校验元数据，按 4 / 16384 字节对齐，并使用持久化 ECDSA P-256 密钥完成 APK Signature Scheme v2 签名。
  - **iOS (`.ipa`)**：自动修改 `sharedassets0.assets` 中的 API 地址，移除 `SC_Info/` 与主程序 `_CodeSignature/`，生成可直接供 AltStore / SideStore / Sideloadly / TrollStore 侧载安装的 `.ipa`。
- 玩家可通过玩家门户首页卡片直接下载，或直接访问 `/_player/public/clients/android` 与 `/_player/public/clients/ios`（支持 HTTP `Range` 断点续传）。
