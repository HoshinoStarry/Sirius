# 资源分发、Web UI、实时联机与原生嵌入接口

本文档覆盖 Sirius (`server-of-dreams-mobile`) 的四类核心接口与运行时边界：

1. **资源分发 HTTP 路由**（`rust/sod-core/src/assets/routes.rs`，8 条路由 + 远程转发中间件）
2. **Web UI 静态资源与 SPA 托管路由**（`rust/sod-core/src/server/admin.rs` `web_ui_router`，7 条路由 + fallback）
3. **MagicOnion HTTP/2 StreamingHub 实时联机协议**（`rust/sod-core/src/realtime/`，默认端口 `18444`）
4. **Cloudflare Assets Worker 边缘分发与 UGC 管理**（`deploy/cf-assets-worker/src/index.ts`、`manifest.ts`、`patch-stream.ts`）
5. **C FFI 与 Android JNI 原生嵌入接口**（`rust/sod-core/include/sod_core.h`、`ffi.rs`、`jni_android.rs`）

---

## 1. 资源分发路由（`assets/routes.rs`）

所有资源路由均挂载在主 HTTP/HTTPS 服务上，仅支持 **`GET`** 方法，**无需客户端鉴权**，未单独设置 `DefaultBodyLimit`。

### 1.1 全局中间件：`remote_asset_forward_mw`

在进入任意资源路由前，中间件会检查请求路径是否以 `/production/` 或 `/master-data/` 开头：

- 触发条件：`config.remote_forward.enabled == true` 且 `config.remote_forward.forward_assets == true`。
- 上游基址：优先取 `remote_forward.asset_url`（去除末尾 `/`），若为空则回退至 `remote_forward.api_url`。
- 透传行为：保留原 HTTP 方法、路径、查询串以及除逐跳头（`host`、`content-length`、`transfer-encoding`、`connection`、`keep-alive`、`upgrade`）外的全部请求头；TLS 证书校验受 `remote_forward.allow_insecure_tls` 控制。
- 响应处理：流式透传上游状态码、非逐跳响应头、`Content-Length` 与响应体；若构建客户端或请求上游失败，返回 **`502 Bad Gateway`**。

### 1.2 关键请求头与响应头

| Header | 方向 | 值 / 格式 | 说明 |
| --- | --- | --- | --- |
| `X-Sod-Cf-Origin` | 请求头 | 任意非空值 | 标记请求来自 Cloudflare 回源（`is_cf_origin_fallback`）。携带此头时，`asset_notation`、`serve_shared_category`（`static-assets`、`scenes`）与 `asset_production` 将**跳过** WebDAV `302` 重定向以及 WebDAV / S3 远程回退，防止出现“CDN -> 源站 -> 远端存储”环路。 |
| `Content-MD5` | 响应头 | Base64 编码的 128-bit MD5 摘要 | 由 `content_md5(&bytes)`（`catalog.rs`）计算，在 `octet_bytes_response`、`octet_or_image_response` 及自制谱 `music_config.enc` 响应中下发。 |
| `X-Sod-Source` | 响应头 | `custom-chart` 或 `custom-chart-config` | 仅在 `/production/Notations/:music_id/:filename` 命中已审核启用的自制谱文件或自制谱 `music_config.enc` 时返回。 |

### 1.3 四级（含覆盖层）资源解析顺序

以核心路由 `/production/:kind/:platform/:version/*filepath` 为例，实际解析分为前置覆盖与四级回退：

0. **前置覆盖（自制曲 / 自制谱动态 Bundle 与音频）**：
   - `2d-assets` 下的 `jacket_assets_jacket/<music_id>.bundle`：若该 `music_id` 存在已审核且启用的自制谱，动态生成/读取自定义封面 Bundle。
   - `cri-assets` 下的 `music_assets_music/<music_id>.bundle`、`musicpreview_assets_music/musicpreview_<music_id>.bundle`、`cridata_remote_assets_criaddressables/music_<music_id>.acb.bundle`、`cridata_remote_assets_criaddressables/musicpreview_<music_id>.acb.bundle`：命中已审核自制谱时动态生成 Criware 封装/内嵌 ACB Bundle。
   - `cri-assets` 下的原始 `<name>.acb` / `<name>.awb`（文件名匹配可选 `music_` 前缀加纯数字 `music_id`）：若存在已审核自制谱音频（`find_approved_chart_audio_by_music`），从本地 `custom_charts` 或 R2 UGC 存储读取返回。
1. **Tier 1 — 本地解包目录（`local_assets_dir`）**：
   - 依次检查动态配置 `cfg.local_assets_dir` 与启动时回退 `st.local_assets_dir`。
   - 优先查找 `{kind}/{platform}/{rel}`；若未命中，按 `["2d-assets", "3d-assets", "cri-assets"]` 跨类别回退查找 `{k}/{platform}/{rel}`（`platform` 统一转为小写）。命中返回 `200 OK` + `Content-MD5`。
2. **Tier 2 — WebDAV / S3 远端对象存储**（未携带 `X-Sod-Cf-Origin` 时执行）：
   - 非 Catalog 请求（非 `.hash` / `.json.br` / `.json` 结尾）且 `webdav_assets.enabled && webdav_assets.redirect_client` 时，返回 **`302 Found`**（`Location: <webdav_url>`，`Cache-Control: public, max-age=3600`）。
   - 否则依次尝试 WebDAV 与 S3 拉取候选路径（`{kind}/{plat}/{rel}`、`production/{kind}/{plat}/{version}/{rel}`、`2d-assets/{plat}/{rel}`、`3d-assets/{plat}/{rel}`、`cri-assets/{plat}/{rel}`），命中则流式返回 `200 OK`（`Content-Type: application/octet-stream`）。
3. **Tier 3 — 解包 / 缓存 Catalog（`.hash` / `.json.br` / `.json`）**：
   - 即使 `cfg.disable_zip_streaming == true` 也会执行。
   - `.hash`：优先查 `st.catalog.cached_hash`，再依次从本地/WebDAV/S3 读取 `{kind}/{plat}/catalog.hash`、`production/{kind}/{plat}/{version}/catalog.hash`，或读取 `catalog.json` 通过 `st.catalog.build_from_raw_json` 即时构建。
   - `.json.br`：优先查 `st.catalog.cached_br`，再查找解包 `catalog.json.br` 或由 `catalog.json` 即时构建。
   - `.json`：从本地/WebDAV/S3 查找解包 `catalog.json`。
4. **Tier 4 — ZIP 索引按需流式解压**（仅当 `!cfg.disable_zip_streaming` 时执行；若开启 `disable_zip_streaming` 直接返回 `404`）：
   - `.json.br` / `.hash` 调用 `st.catalog.catalog_br` / `st.catalog.catalog_hash` 从 ZIP 索引生成（失败返回 `502`）。
   - 其余 Bundle 调用 `st.streamer.lookup_bundle(&kind, &platform, rel)` 与 `open_stream`，成功返回 `200 OK`（`application/octet-stream` + `Content-Length`），索引缺失返回 `404`，流解压失败返回 `502`，索引查询异常返回 `500`。

### 1.4 资源路由清单（8 条）

| 方法 | 路径 | 路径参数 | 解析逻辑与响应细节 |
| --- | --- | --- | --- |
| `GET` | `/static/*filepath` | `filepath`: 相对路径 | 从 `cfg.static_uploads_dir()` 或 R2 `static_uploads/{rel}` 读取静态上传文件；若不存在，尝试读取 `{rel}.gz` 并在内存中 gunzip 后返回原始文件名；在 Linux ext4 上还会进行目录内大小写不敏感文件名回退。响应附带 `Content-Type`（按扩展名推断）、`Cache-Control: public, max-age=86400`、`Access-Control-Allow-Origin: *`、`Content-Length`。未找到返回 `404`。 |
| `GET` | `/production/Notations/:music_id/:filename` | `music_id`: 曲目 ID<br>`filename`: 谱面或配置文件名 | 1. 若 `music_id` 为数字且数据库存在已审核启用的自制谱文件，从本地或 R2 `custom_charts/...` 读取，返回 `200 OK` + `X-Sod-Source: custom-chart`。<br>2. 若 `music_id > 0` 且 `filename` 为 `music_config.enc`（忽略大小写）且属于自制谱曲目，优先读取磁盘 `music_config.enc`，否则按是否含自制音频与 `music_override_json` 的 `delay_seconds` 动态 AES 加密生成 CSV 配置，返回 `200 OK` + `Content-MD5` + `X-Sod-Source: custom-chart-config`。<br>3. 读取本地 `Notations/{music_id}/{filename}`（返回 `Content-MD5`）。<br>4. 无 `X-Sod-Cf-Origin` 时尝试 WebDAV `302` 重定向或 WebDAV/S3 回源（`Notations/...` 与 `production/Notations/...`）。<br>5. 若 `!disable_zip_streaming`，从 `Notations/shared/{music_id}/{filename}` ZIP 流式解压返回。 |
| `GET` | `/production/static-assets/*filepath` | `filepath`: 静态资源路径 | 提取候选文件名（剥离 `Resources/Textures/Banners/{Information,Notification,Event,Gacha}/` 前缀及冗余扩展名）：<br>- 若请求 `.astc.gz` 或 `.astc`：依次尝试读取预编码 `.astc.gz`/`.astc` -> 查找同名 `.png`/`.jpg`/`.jpeg`/`.webp` 实时转码 ASTC（最大边 `1024`）并回写本地与 R2 缓存 -> 解析 `game_{kind}_{id}` 虚拟图（调用 `render_game_image_png` 后转码 ASTC）-> 回退 `serve_shared_category("static-assets")`。响应均含 `Content-MD5`。<br>- 其他扩展名：先查 `static_uploads`（忽略 `.astc*`），再查 `game_{kind}_{id}` 虚拟图渲染 PNG，最后回退 `serve_shared_category("static-assets")`（本地 -> 非 CF 回源 WebDAV/S3 -> ZIP `static-assets/shared`）。 |
| `GET` | `/production/scenes/*filepath` | `filepath`: 场景资源路径 | 调用 `serve_shared_category("scenes")`: 本地 `scenes/{rel}`（含 `Content-MD5`）-> 无 `X-Sod-Cf-Origin` 时 WebDAV `302` 或 WebDAV/S3 拉取（`scenes/{rel}` / `production/scenes/{rel}`）-> 若 `!disable_zip_streaming`，ZIP 流式解压 `scenes/shared/{rel}`。 |
| `GET` | `/photos/*filepath` | `filepath`: 照片相对路径 | 从 `cfg.photos_dir()` 或 R2 `photos/{rel}`（支持剥离多余 `photos/` 前缀）读取用户照片。路径非法（如包含 `..`）返回 `400 Bad Request`，不存在返回 `404`。响应 `Content-Type` 按 `.png`/`.jpg`/`.jpeg`/`.webp` 推断，其余为 `application/octet-stream`。 |
| `GET` | `/production/photos/*filepath` | `filepath`: 照片相对路径 | 与 `/photos/*filepath` 共用同一处理函数 `asset_photo_content`。 |
| `GET` | `/production/:kind/:platform/:version/*filepath` | `kind`: 如 `2d-assets`/`3d-assets`/`cri-assets`<br>`platform`: `android`/`ios`<br>`version`: 资源版本号<br>`filepath`: 资源相对路径 | 按 1.3 节所述前置自制谱覆盖 + 四级解析策略返回 Bundle 或 Catalog（`.hash` / `.json.br` / `.json`）。 |
| `GET` | `/master-data/production/*path` | `path`: MasterData 路径 | 1. 若 `disable_zip_streaming` 开启，先调用 `masterdata.ensure_blob_from_unpacked`；若本地 `masterdata.blob_path()` 存在，读取（应用数据库补丁后）返回 `200 OK` + `Content-MD5`。<br>2. 若 `rel` 非空，依次从本地、WebDAV、S3 查找 `master-data/production/{rel}`、`masterdata/{rel}`、`{rel}`，或回退查找 `mastermemory.db`。<br>3. 若 `!disable_zip_streaming`，调用 `masterdata.ensure_blob_file` 从 ZIP 打包生成并返回 `200 OK` + `Content-MD5`（未索引返回 `404`，打包失败返回 `502`，读盘失败返回 `500`）。 |

---

## 2. Web UI 托管路由（`server/admin.rs` `web_ui_router`）

`web_ui_router` 托管统一的 Flutter Web 前端（玩家门户与管理后台）以及谱面预览器，共包含 **7 条显式路由 + 1 个 fallback**，全部仅响应 `GET`，**无需服务端鉴权**。

| 方法 | 路径 | 处理函数 | 说明 |
| --- | --- | --- | --- |
| `GET` | `/` | `serve_web_index` | 返回 `web_dir/index.html`；若未配置或不存在已编译前端，返回内置提示 HTML（`200 OK`，指引构建前端并提供 `/_sod/status` 链接）。 |
| `GET` | `/admin` | `serve_web_index` | 同 `/`（统一 SPA 入口）。 |
| `GET` | `/admin/` | `serve_web_index` | 同 `/`。 |
| `GET` | `/admin/*path` | `serve_web_admin_asset` | 校验相对路径安全（含 `..` 返回 `400`）；尝试读取 `web_dir/{path}`，未命中则回退到 `web_dir/index.html` 支持 SPA 前端路由；无 `web_dir` 返回内置提示 HTML。 |
| `GET` | `/chart-viewer` | `serve_chart_viewer_index` | 在 `web_dir/chart-viewer` 或 `{data_dir}/chart-viewer` 中查找并返回 `index.html`，均不存在则返回 `404`。 |
| `GET` | `/chart-viewer/` | `serve_chart_viewer_index` | 同 `/chart-viewer`。 |
| `GET` | `/chart-viewer/*path` | `serve_chart_viewer_asset` | 校验路径安全（`400`），优先读取 `chart-viewer/{path}`，未命中回退 `chart-viewer/index.html`，目录不存在返回 `404`。 |
| `GET` | *fallback* | `serve_web_root_fallback` | 对所有未匹配前缀（`/api`、`/production`、`/master-data`、`/_sod`、`/_player`、`/open`、`/static` 及其子路径直接返回 `404`），先按静态文件尝试 `web_dir/{path}`，未命中回退 `web_dir/index.html`。 |

### 静态文件响应优化（`serve_web_file`）

- **协商缓存**：生成弱/强对比 `ETag: "<file_len>-<mtime_secs>"`，若请求头 `If-None-Match` 匹配则返回 **`304 Not Modified`**。
- **Cache-Control**：对于 `.html`、`.js`、`.mjs`、`.json`、`.otf`、`.ttf`、`.woff`、`.woff2` 下发 `Cache-Control: no-cache`。
- **预压缩协商**：始终下发 `Vary: Accept-Encoding`；若请求头 `Accept-Encoding` 包含 `br` 且存在 `{file}.br`，则下发 `Content-Encoding: br`；否则检查 `gzip` 与 `{file}.gz`。
- **MIME 映射**：支持 `.html`、`.js`/`.mjs`（`application/javascript; charset=utf-8`）、`.wasm`（`application/wasm`）、`.css`、`.json`、`.png`、`.jpg`/`.jpeg`、`.svg`、`.ico`、`.ttf`、`.otf`、`.woff`、`.woff2`，其余回退 `application/octet-stream`。

---

## 3. 实时联机协议（MagicOnion HTTP/2 StreamingHub）

实现位于 `rust/sod-core/src/realtime/mod.rs`、`multilive.rs`、`circle_hub.rs` 与 `common_hub.rs`。

### 3.1 传输层与工作模式

- **监听端口**：默认 **`18444`**（由 `config.realtime_port` 或局域网模式下的 `config.lan_realtime_port` 指定）。
- **运行模式（`RealtimeMode`）**：
  - `H2c`（默认）：明文 HTTP/2（`cleartext h2c`），在配置了默认 TLS 证书时支持自动识别首字节 `0x16` 进行 TLS HTTP/2（ALPN `h2`）或 h2c 分流。
  - `TlsCustom { cert_path, key_path }`：加载自定义 PEM 证书与私钥（ALPN `["h2"]`）。
  - `Disabled`：不启动监听直接返回。
- **远端 TCP 中继（`relay_tcp`）**：当 `remote_forward.enabled && remote_forward.forward_realtime` 且 `remote_forward.realtime_target` 非空时，直接建立双向 TCP 透传（`https://` 或裸主机默认端口 `443`，`http://` 默认端口 `80`）。

### 3.2 连接鉴权与 gRPC / MagicOnion 帧格式

- **HTTP/2 Path**：格式为 `/{HubName}/{MethodOrConnect}`，服务端提取首段路径作为 Hub 名称（`IMultiLiveHub`、`ICircleHub`、`ICommonHub`）。
- **鉴权**：读取 HTTP/2 请求头 `authorization`（支持 `Bearer <game_jwt>` 或裸 token），通过 `decode_jwt(tok, &jwt_secret, false)` 解码 `user_id`：
  - 携带合法 JWT：绑定 `user_id` 与 `hash_user_id`。
  - 携带无效 JWT：直接返回 **`401 Unauthorized`** 并关闭流。
  - 未携带 `authorization` 头：允许作为访客连接进入（`user_id = None`）。
- **gRPC 响应头与初始握手**：
  - 服务端立即回复 `200 OK`，携带响应头 `content-type: application/grpc`、`grpc-encoding: identity`（流结束时附带 trailer `grpc-status: 0`）。
  - 紧接着发送 MagicOnion `ConnectAsync` 强制初始标记帧（5 字节 gRPC 帧封装 4 字节负载）：
    - 负载固定为 `MARKER_PAYLOAD = [0x93, 0xFF, 0x00, 0x0C]`（MessagePack 3 元素数组 `[-1, 0, 12]`）。
- **5 字节 gRPC 帧格式**：
  ```text
  +-------------------+-------------------------------+------------------------+
  | Compressed (1 B)  | Payload Length (4 B, Big-End) | Payload Bytes (N B)    |
  | 0x00              | u32::to_be_bytes(N)           | Raw / MessagePack      |
  +-------------------+-------------------------------+------------------------+
  ```
- **心跳包**：若客户端发送的 `payload[0] == 0x7E`，服务端原样封装 1 字节响应 `[0x7F]` 返回。
- **MessagePack 方法 ID 哈希（`fnv1a32`）**：
  - 采用 FNV-1a 32-bit 算法（初始值 `2166136261`，质数 `16777619`，UTF-8 逐字节 `h = (h ^ b) * 16777619`，最终强转为有符号 `i32`）。
- **上行与下行帧结构**：
  - **Client FireAndForget**（2 元素 MessagePack 数组）：`[methodId (i32), arg]` — 服务端处理后**不返回** RPC 响应帧。
  - **Client RPC**（3 个及以上元素数组）：`[msgId (i64 >= 0), methodId (i32), arg...]` — 服务端返回 3 元素数组：`[msgId, methodId, result]`。
  - **Server Broadcast**（2 元素 MessagePack 数组）：`[fnv1a32(eventName), payload]`：
    - 0 参数广播（`pack_broadcast_0`）：`[methodId, null]`
    - 1 参数广播（`pack_broadcast_1`）：`[methodId, arg]`
    - 多参数广播（`pack_broadcast_tuple`）：`[methodId, [arg0, arg1, ...]]`

---

### 3.3 `IMultiLiveHub`

#### 常用枚举与常量（`multilive.rs`）

- **房间人数上限**：`MAX_MEMBERS = 4`
- **房间状态（`MultiLiveHallStatus`）**：`1` = `Recruiting`、`2` = `StandbyGame`、`3` = `ReadyGame`、`4` = `BeforeGameCalculate`、`5` = `PlayingGame`
- **成员状态（`MultiLiveUserStatus`）**：`0` = `Joined`、`1` = `SelectedMusic`、`2` = `SelectedDifficulty`、`3` = `ReadyGame`、`4` = `BeforeGameCalculate`、`5` = `PlayingGame`、`6` = `ExitGame`
- **加入错误码（`MultiLiveJoinErrorCodes`）**：`0` = `None`、`1` = `ReachedMaxMember`、`2` = `RoomClosed`、`3` = `NotFoundHall`
- **房间类型（`MultiLiveHallType`）**：`11` = `Sirius`（常规协力）、`21` = `TeamChallenge`（以及 `14`/`15` 原样透传）

#### 共享子结构解码表示

- **`MultiLiveUser`**（14 元位置数组）：
```json
[
  1,          // [0] int: memberId
  "Player",   // [1] string: userName
  false,      // [2] bool: isRandomMusic
  0,          // [3] long: selectedMusicId
  0,          // [4] int: MultiLiveUserStatus
  [           // [5] array(11): leaderCharacter (Character 简化/完整数组，不足11位服务端自动补齐)
    110010,   //   [0] long: characterMasterId
    0,        //   [1] int
    1,        //   [2] int: level
    null,     //   [3..6] nullable
    null,
    null,
    null,
    false,    //   [7] bool: displayAwakeningStatus
    null,     //   [8] nullable
    0,        //   [9] int
    180001    //   [10] long
  ],
  1,          // [6] long: userNamePlateColorId
  0,          // [7] int: difficulty
  0,          // [8] int: clearLamp
  0,          // [9] long: score
  "A1B2C3D4", // [10] string: hashUserId
  false,      // [11] bool: isExitGame
  false,      // [12] bool: isAfk
  false       // [13] bool: isReadyDecideMember
]
```

- **`MultiLiveJoinResult`**（6 元位置数组）：
```json
[
  0,          // [0] int: MultiLiveJoinErrorCodes (0=None, 1=MaxMember, 2=RoomClosed, 3=NotFound)
  "12345678", // [1] string: hallId
  1,          // [2] int: memberId
  654321,     // [3] int: keyCode (公开房为 0)
  1,          // [4] long: liveSettingMasterId
  null        // [5] DateTime?: restrictionFinishedAt
]
```

#### 客户端调用方法（22 个）

> 注：参数若在客户端打包为元组（`[arg0, arg1, ...]`），服务端经 `unpack_tuple_args` 解包后读取；下表同时给出 `fnv1a32` 方法 ID。

| 方法名 | `methodId` | 参数（位置数组解码） | 返回值（RPC Result） | 服务端行为与触发广播 |
| --- | --- | --- | --- | --- |
| `CreatePrivateHallAsync` | `-720893679` | `[hallType (i32), liveSettingMasterId (i64), userName (str), plateColorId (i64), leaderCharacter (arr)]` | `MultiLiveCreatePrivateHallResult`:<br>`[true, hallId, memberId, keyCode, null]` | 清理旧房间连接，创建私有房（8 位 `hallId` + 6 位 `keyCode`），同步 DB 与快照。 |
| `JoinPrivateHallWithKeyCodeAsync` | `1751358585` | `[keyCode (i32), userName (str), plateColorId (i64), leaderCharacter (arr)]` | `MultiLiveJoinResult`（6 元数组） | 按房间号加入私有房；若未找到返回 `ErrorCode=3`。成功向房内其他成员广播 `OnJoin`。 |
| `JoinPrivateHallFromInviteAsync` | `-46236970` | `[hallId (str), userName (str), plateColorId (i64), leaderCharacter (arr)]` | `MultiLiveJoinResult`（6 元数组） | 按 `hallId` 加入私有房；成功向其他成员广播 `OnJoin`。 |
| `JoinPublicHallAsync` | `1531966145` | `[liveSettingMasterId (i64), userName (str), plateColorId (i64), leaderCharacter (arr)]` | `MultiLiveJoinResult`（6 元数组） | 匹配同 `liveSettingMasterId` 且招募中未满 4 人的公开房（无匹配则新建公开房）；加入后若满 4 人，置房间为 `StandbyGame(2)` 并向全员广播 `OnReadyGroup(false)`。 |
| `OpenPrivateRoomAsync` | `-1014154891` | 无 | `null` | 将当前私有房转为公开房（`is_public = true`），更新 DB 与快照。 |
| `FetchUsersAsync` | `-1003391021` | 无 | `[hostMemberId (i32), MultiLiveUser[], canOpenHall (bool)]` | 拉取当前房间房主 ID、全员 `MultiLiveUser` 列表与 `!is_public && status == 1`。 |
| `ReadyForDecideMember` | `-1428825615` | `isReady (bool)` | `null` | 更新成员 `is_ready_decide_member` 并全员广播 `OnReadyDecideMember`；若房间人数 `>= 2` 且全员就绪且处于招募中，置房间为 `StandbyGame(2)` 并广播 `OnReadyGroup(!is_public)`。 |
| `DecideMemberAsync` | `1790346449` | 无 | `null` | 房主强制结束招募：重置成员状态、置房间为 `StandbyGame(2)`，全员广播 `OnReadyGroup(!is_public)`。 |
| `SelectMusicAsync` | `163874992` | `[musicId (i64), isRandom (bool), isAfk (bool)]` | `null` | 置成员状态为 `SelectedMusic(1)`，广播 `OnSelectMusic`；若全员均已选曲且房间未抽曲，随机抽选曲目并全员广播 `OnLotMusic`。 |
| `SelectStampAsync` | `243509744` | `stampId (i64)` | `null` | 向房间全员广播 `OnSelectStamp`。 |
| `SelectDifficultyAsync` | `1821524908` | `[difficulty (i32), isAfk (bool)]` | `null` | 更新成员难度（`> 0` 置 `SelectedDifficulty(2)`，否则 `SelectedMusic(1)`）并广播 `OnSelectDifficulty`；若全员难度 `> 0`，置房间 `ReadyGame(3)` 并广播 `OnGoGame`。 |
| `ReadyGameAsync` | `-342630558` | 无 | `null` | 若成员状态 `< 3`，更新为 `ReadyGame(3)`。 |
| `BeforeGameCalculateAsync` | `926293932` | 无 | `null` | 置成员状态为 `BeforeGameCalculate(4)`；若全员达到状态 4，置房间 `4` 并全员广播 `OnBeforeGameCalculate`。 |
| `StartGameAsync` | `-1612571457` | 无 | `null` | 置成员状态为 `PlayingGame(5)`；若全员达到状态 5，置房间 `5` 并全员广播 `OnPlayGame`。 |
| `SyncInGameStatusAsync` | `-279402325` | `[comboCount (i32), comboType (i32), life (i32)]` | `null` | 转发 `OnSyncInGameStatus` 给房间内**其他**成员（不包含发送者自身）。 |
| `ExitGameAsync` | `739698697` | `[score (i64), clearLamp (i32), timingCounts (Map), maxCombo (i32)]` | `null` | 记录分数与 `clearLamp`、置 `is_exit_game = true` 与状态 `6`；广播 `OnSyncGameResult` 与 `OnExitGameAnyOne`；若全员已退出，广播 `OnExitAllGames` 或 `OnExitAllGamesForTeamChallenge`。 |
| `EntryFinalResultAsync` | `-215208660` | 无 | `null` | 空操作（返回 `null`）。 |
| `ContinuePlayAsync` | `-202232398` | 无 | `MultiLiveJoinResult`（6 元数组） | 重置房间至 `Recruiting(1)` 及调用方成员游戏状态，返回更新后的 `MultiLiveJoinResult`（若未在房内返回 `ErrorCode=3`）。 |
| `SelectGoalDifficultyForTeamChallengeAsync` | `187528340` | `difficulty (i32, min 1)` | `null` | 记录成员选择的目标难度；全员选择后生成 `multiLiveId` 与 `goalValue = 100000 * difficulty`，广播 `OnStartSessionForTeamChallenge`。 |
| `SelectMusicDifficultyAndPartyForTeamChallengeAsync` | `1890195787` | `[leaderCharacter (arr), difficulty (i32)]` | `null` | Team Challenge 模式选择队长卡与难度，全员广播 `OnSelectDifficultyAndPartyForTeamChallenge`；若全员已选难度则触发 `OnGoGame`。 |
| `NotifyFriendsAsync` | `429515023` | `[friendHashIds (string[]), mainCharId (i64), displayAwakening (bool), playerRank (i32), trophy1 (i64?), trophy2 (i64?), trophy3 (i64?), iconFrameId (i64)]` | `null` | 为指定好友写入邀请队列，并通过 **`ICommonHub`** 向在线好友连接推送 `OnNotifyInviteMultiLiveFromFriend`。 |
| `NotifyCircleMemberAsync` | `139215766` | `[mainCharId (i64), displayAwakening (bool), iconFrameId (i64)]` | `null` | 向所属剧团写入类型为 `4`（`RecuitingMultiLive`）的聊天记录并通过 **`ICircleHub`** 广播 `OnReceiveChat` 与 `OnNotifyMultiLiveRequest`。 |

#### 服务端广播事件（19 个，不含跨 Hub 推送）

| 事件名 | `methodId` | 接收范围 | 解码 Payload（JSON 示意） |
| --- | --- | --- | --- |
| `OnJoin` | `-1297457280` | 房内其他成员 | 新加入成员的 `MultiLiveUser`（14 元数组） |
| `OnReadyGroup` | `-1792662194` | 房间全员 | `true`（私有房）或 `false`（公开房）`// bool: isPrivate` |
| `OnReadyDecideMember` | `-1619542323` | 房间全员 | `[1, true]` `// [0] memberId (int), [1] isReady (bool)` |
| `OnSelectMusic` | `1433190475` | 房间全员 | `[1, 10001, false]` `// [0] memberId (int), [1] musicId (long), [2] isRandom (bool)` |
| `OnLotMusic` | `-1530600590` | 房间全员 | `[10001, 1]` `// [0] selectedMusicId (long), [1] multiLiveId (long)` |
| `OnSelectStamp` | `393534911` | 房间全员 | `[1, 101]` `// [0] memberId (int), [1] stampId (long)` |
| `OnSelectDifficulty` | `-1474460807` | 房间全员 | `[1, 4]` `// [0] memberId (int), [1] difficulty (int)` |
| `OnGoGame` | `1531511588` | 房间全员 | `null`（0 参数） |
| `OnBeforeGameCalculate` | `-1896080077` | 房间全员 | `null`（0 参数） |
| `OnPlayGame` | `-589089568` | 房间全员 | `null`（0 参数） |
| `OnSyncInGameStatus` | `897737044` | 房内其他成员 | `[1, 120, 2, 1000]` `// [0] memberId, [1] comboCount, [2] comboType, [3] life` |
| `OnSyncGameResult` | `-2124178744` | 房间全员 | `[1, {"1": 300}, 450]` `// [0] memberId, [1] timingCounts (map), [2] maxCombo` |
| `OnExitGameAnyOne` | `1202651160` | 房间全员 | `[4, 2]` `// [0] totalMemberCount (int), [1] exitedCount (int)` |
| `OnExitAllGames` | `291850582` | 房间全员（普通房） | `[[1], [1, [...], false]]` `// [0] mvpMemberIds (int[]), [1] FetchUsersResult` |
| `OnExitAllGamesForTeamChallenge` | `1066345045` | 房间全员（TC 房） | `[[1], [1, [...], false], [[1, null, 100000], true, 1250000]]` `// [2] [goalLot, isSuccess, totalScore]` |
| `OnStartSessionForTeamChallenge` | `-2011531409` | 房间全员（TC 房） | `[1, [1, null, 100000]]` `// [0] multiLiveId (long), [1] [difficulty, null, goalValue]` |
| `OnSelectDifficultyAndPartyForTeamChallenge` | `969327597` | 房间全员（TC 房） | `[1, [[110010, ...], 4]]` `// [0] memberId, [1] [leaderCharacter, difficulty]` |
| `OnDestroy` | `-2105099478` | 房间全员（管理强制关房） | `null`（0 参数） |
| `OnLeaveAnyOne` | `759094333` | 房间剩余成员（断线触发） | `2` `// leftMemberId (int); 若房主离开将自动顺延新房主` |

---

### 3.4 `ICircleHub`

#### 共享子结构解码表示

- **`CircleChatResult`**（11 元位置数组）：
```json
[
  101,              // [0] long: chatId
  "A1B2C3D4",       // [1] string: hashUserId
  "Hello!",         // [2] string?: message (空则为 null)
  null,             // [3] long?: stampId (<=0 则为 null)
  "2026-12-15T08:00:00Z", // [4] DateTime (MessagePack Timestamp Ext -1): sendTime
  0,                // [5] int: chatType (0=普通, 4=RecuitingMultiLive)
  "Player",         // [6] string: userName
  110010,           // [7] long?: mainCharacterMasterId
  false,            // [8] bool?: displayAwakeningStatus
  null,             // [9] string?: mentionHashUserId
  190001            // [10] long: iconFrameMasterId (默认 190001)
]
```

- **`CircleActivityLogResult`**（8 元位置数组）：
```json
[
  "A1B2C3D4",       // [0] string: hashUserId
  "Player",         // [1] string: userName
  110010,           // [2] long: mainCharacterMasterId
  false,            // [3] bool: displayAwakeningStatus
  1,                // [4] int: activityType
  "10001",          // [5] string?: logValue (来自 payload_json.log_value 或 .value)
  42,               // [6] long: logId
  "2026-12-15T08:00:00Z" // [7] DateTime (MessagePack Timestamp Ext -1): createdAt
]
```

#### 客户端调用方法（7 个）

| 方法名 | `methodId` | 参数（位置数组解码） | 返回值（RPC Result） | 服务端行为与广播 |
| --- | --- | --- | --- | --- |
| `JoinAsync` | `-733403293` | 无 | `null` | 按当前用户所在剧团将连接注册到 `circle_conns[circle_id]`，仅向调用方推送 `OnJoin()`（不推送 `OnJoinStatus`，因客户端该回调未实现）。 |
| `TrySendChatAsync` | `1228383846` | `[message (str), stampId (i64?), userName (str), mainCharId (i64?), displayAwakening (bool?), mentionHash (str?), iconFrameId (i64?)]` | `[code]`：<br>`[0]` = `None`（成功）<br>`[2]` = `LongWordLength`（纯文本超 140 字符）<br>`[3]` = `NgWordContained`（触发敏感词过滤拒绝）<br>`[4]` = `NotFinishedJoin` / 写库失败 | 校验未加入剧团、长度（`MAX_CHAT_LEN = 140`）与敏感词；写库成功后向剧团内所有在线连接广播 `OnReceiveChat`。 |
| `GetChatsAsync` | `-2009883502` | `lastChatId (i64?)` | `CircleChatResult[]`（最多最近 `100` 条，按时间正序；若传 `lastChatId` 则仅返回 `chat_id > lastChatId`） | 读取剧团历史聊天记录。 |
| `GetReadChatAsync` | `1761599535` | 无 | `[lastReadChatId (i64), latestChatId (i64)]` | 查询当前用户在剧团的已读游标与最新聊天 ID。 |
| `SaveReadChatAsync` | `-764548850` | `lastReadChatId (i64)` | `null` | 持久化用户的 `last_read_chat_id`，并向调用方推送 `OnReceiveReadChat([lastReadChatId, latestChatId])`。 |
| `DeleteChatAsync` | `584098408` | `chatId (i64)` | `null` | 删除指定聊天记录；若删除成功，向剧团全员广播 `OnDeleteChat(chatId)`。 |
| `GetActivityLogsAsync` | `703425415` | 无 | `CircleActivityLogResult[]`（最多 `100` 条） | 拉取剧团活动日志列表。 |

#### 服务端广播事件（5 个）

| 事件名 | `methodId` | 接收范围 | 解码 Payload（JSON 示意） |
| --- | --- | --- | --- |
| `OnJoin` | `-1297457280` | 当前连接 | `null`（0 参数） |
| `OnReceiveChat` | `-2107295005` | 剧团在线连接（及剧团成员） | `CircleChatResult`（11 元数组） |
| `OnReceiveReadChat` | `1256874179` | 当前连接 | `[101, 105]` `// [0] lastReadChatId (long), [1] latestChatId (long)` |
| `OnDeleteChat` | `1013859701` | 剧团在线连接 | `101` `// deletedChatId (long)` |
| `OnNotifyMultiLiveRequest` | `886404437` | 剧团在线连接 | `[1, "12345678", "Player"]` `// [0] multiLiveType (1=普通, 2=TeamChallenge), [1] hallId, [2] senderName` |

---

### 3.5 `ICommonHub`

#### 共享子结构解码表示

- **`MultiLiveInvitation`**（13 元位置数组，上限保留 `MAX_MULTILIVE_INVITATIONS = 100` 条，同一 `hallId` 自动去重更新）：
```json
[
  "inv-1765787416000-1", // [0] string: inviteId
  "Player",              // [1] string: userName
  110010,                // [2] long: characterMasterId
  false,                 // [3] bool: displayAwakeningStatus
  15,                    // [4] int: playerRank
  20001,                 // [5] long?: trophyMasterId1
  null,                  // [6] long?: trophyMasterId2
  null,                  // [7] long?: trophyMasterId3
  1,                     // [8] int: multiLiveType (1=普通, 2=TeamChallenge)
  "12345678",            // [9] string: hallId
  2,                     // [10] int: memberCount (实时读取房内人数，无房则用缓存值)
  "2026-12-15T08:00:00Z",// [11] DateTime (MessagePack Timestamp Ext -1): invitedAt
  190001                 // [12] long: iconFrameMasterId (默认 190001)
]
```

#### 客户端调用方法（2 个）

| 方法名 | `methodId` | 参数 | 返回值（RPC Result） | 服务端行为与广播 |
| --- | --- | --- | --- | --- |
| `JoinAsync` | `-733403293` | 无 | `null` | 将连接注册到 `common_hub.joined_conns[user_id]`，向当前连接推送 `OnJoin()`。 |
| `GetMultiLiveInvitationsFromFriendAsync` | `365690402` | 无 | `MultiLiveInvitation[]` | 返回当前用户仍处于招募状态（`room.status == 1` 或未知外部房）的好友协力邀请列表。 |

#### 服务端广播事件（2 个）

| 事件名 | `methodId` | 接收范围 | 解码 Payload（JSON 示意） |
| --- | --- | --- | --- |
| `OnJoin` | `-1297457280` | 当前连接 | `null`（0 参数） |
| `OnNotifyInviteMultiLiveFromFriend` | `1249119123` | 目标好友的所有 `ICommonHub` 在线连接 | `[1, "12345678", "Player"]` `// [0] multiLiveType (int), [1] hallId (string), [2] inviterName (string)` |

---

## 4. Cloudflare Assets Worker 边缘分发（`deploy/cf-assets-worker/`）

`cf-assets-worker` 用于托管全量静态/分片打包资源（`ASSETS` binding）、iOS/Android 字节级去重别名补丁以及 R2 UGC 存储（`UGC_BUCKET`）。未捕获异常返回 `500 Internal Server Error`。

### 4.1 端点列表

| 方法 | 路径 | 鉴权 | 说明与响应 |
| --- | --- | --- | --- |
| `GET`, `HEAD` | `/healthz` | 无 | 健康检查，响应 `Cache-Control: no-store` 与 JSON 状态（`HEAD` 无 Body）。 |
| `GET`, `HEAD` | `/ugc/*` | 无 | 公开读取 R2 `UGC_BUCKET` 对象（支持 `ETag` / `If-None-Match` `304`、单区间 `Range` `206` / `416`、`Cache-Control: public, max-age=3600`、`Access-Control-Allow-Origin: *`）。未绑定 `UGC_BUCKET` 或路径含 `..`/`\`/`\0` 返回 `404`。 |
| `GET` | `/_ugc` 或 `/_ugc/` | `Authorization: Bearer <UGC_AUTH_TOKEN>` | 列出 R2 UGC 对象，支持 Query 参数 `prefix`、`cursor`（每页最多 `1000` 条）。非 `GET` 返回 `405` (`Allow: GET`)。 |
| `GET`, `HEAD` | `/_ugc/*key` | `Authorization: Bearer <UGC_AUTH_TOKEN>` | 管理员读取 R2 UGC 对象（同 `/ugc/*`，但 `Cache-Control: no-store`）。 |
| `PUT` | `/_ugc/*key` | `Authorization: Bearer <UGC_AUTH_TOKEN>` | 上传/覆盖 R2 UGC 对象（`Content-Type` 取请求头或按扩展名自动推断），返回对象元数据 JSON。 |
| `DELETE` | `/_ugc/*key` | `Authorization: Bearer <UGC_AUTH_TOKEN>` | 删除 R2 UGC 对象并返回确认 JSON。 |
| `GET`, `HEAD` | `/production/*` 及规范资源路径 | 无 | 边缘资源分发（支持分片流式重组、`Range` `206`、iOS 别名透明重定向与流式字节补丁）。非 `GET`/`HEAD` 返回 `405` (`Allow: GET, HEAD`)。 |

- **UGC 管理鉴权细节（`/_ugc` 与 `/_ugc/*`）**：使用 SHA-256 恒定时间比对 `Authorization: Bearer <UGC_AUTH_TOKEN>`。未绑定 `UGC_BUCKET` 或未配置 `UGC_AUTH_TOKEN` 返回 `503 Service Unavailable`；令牌缺失或错误返回 `401 Unauthorized`（`WWW-Authenticate: Bearer`）；`key` 非法（空、`..`、`\`、`\0`）返回 `400 Bad Request`。

#### Worker JSON 响应示例

**`GET /healthz`**
```json
{
  "ok": true,
  "stats": {
    "exactCount": 12450,
    "plat1Count": 320,
    "smallCount": 85,
    "chunkedCount": 42
  },
  "ugcR2Enabled": true
}
```

**`GET /_ugc?prefix=custom_charts/&cursor=...`**
```json
{
  "ok": true,
  "objects": [
    {
      "key": "custom_charts/20001/chart.txt",
      "size": 48192,
      "etag": "a1b2c3d4e5f6",
      "uploaded": "2026-12-15T08:00:00.000Z"
    }
  ],
  "truncated": false,
  "cursor": null
}
```

**`PUT /_ugc/{key}`**
```json
{
  "ok": true,
  "key": "photos/1001/photo_1.png",
  "size": 102400,
  "etag": "f0e1d2c3b4a5"
}
```

**`DELETE /_ugc/{key}`**
```json
{
  "ok": true,
  "key": "photos/1001/photo_1.png"
}
```

### 4.2 路径规范化与拦截规则（`normalizeAssetPath`）

- **屏蔽路径（固定返回 `404 Not Found`）**：
  - `/__chunks`、 `/__chunks/*`（内部大文件分片目录，禁止外部直访）
  - `/_headers`
  - 任意平台类资源末尾文件名为 `catalog.json`、`catalog.json.br` 或 `catalog.hash`（即 `"catalog-excluded"`，强制由动态服务端或源站处理，不从静态 CDN 缓存分发）。
  - 路径含 `\`、`\0`、`.`、`..` 或 URL 解码失败的路径。
- **规范化映射**：
  - 平台类（`PLATFORM_KINDS = ["2d-assets", "3d-assets", "cri-assets"]`，`platform` 仅限 `android` / `ios`）：
    - `/{kind}/{platform}/{rel}` 或 `/production/{kind}/{platform}/{version}/{rel}` $\rightarrow$ `{kind}/{platform}/{rel}`
  - 共享类（`SHARED_KINDS`，大小写不敏感，映射到规范目录名）：
    - `static-assets`（或 `/production/static-assets/{rel}`）$\rightarrow$ `static-assets/{rel}`
    - `notations`（或 `/production/Notations/{rel}`）$\rightarrow$ `Notations/{rel}`
    - `scenes`（或 `/production/scenes/{rel}`）$\rightarrow$ `scenes/{rel}`

### 4.3 iOS 别名字节补丁、分片流式分发与 `Range` 处理

1. **iOS 别名解析（`resolveIosAlias`，`manifest.ts`）**：
   当请求平台为 `ios` 时，按 `{kind}/{rel}` 查询 `MANIFEST` 索引：
   - `iosExact`：与 Android 资源字节完全一致，直接指向 Android 文件且无补丁（`patches = []`）。
   - `iosPlat1`：与 Android 仅相差 Unity AssetBundle 平台标识字节（1 字节），指向 Android 文件并应用单点补丁 `[offset, 0x09]`。
   - `iosSmall`：与 Android 仅有少量已知差异，指向 Android 文件并按升序应用若干 `[offset, value]` 字节补丁。
   - **ETag 清理**：当 `patches.length > 0` 且通过非分片 `ASSETS` 路径返回时，Worker 自动移除原始 `ETag` 响应头，避免返回与补丁后内容不匹配的校验值；同时通过 `TransformStream`（`createBytePatchStream`）在流式传输时按当前全局偏移 `startOffset` 就地覆写对应字节，无需全量缓冲内存。
2. **分片大文件流式组装（`index.chunksMap` + `createChunkedStream`）**：
   - 若目标路径位于 `MANIFEST.chunks`（超过单文件大小限制而被切分为 `/__chunks/{prefix}.{000,001,...}` 的资源），Worker 根据 `Range` 计算起始/结束分片索引（`Math.floor(pos / chunkSize)`），逐片从 `ASSETS` 拉取并裁剪切片，在输出前内联应用字节补丁。
3. **HTTP `Range` 与响应头**：
   - `parseRangeHeader` 仅支持单个字节区间（`bytes=start-end`、`bytes=start-`、`bytes=-suffix`）；不合法、多区间（含 `,`）或越界返回 **`416 Range Not Satisfiable`**（`Content-Range: bytes */{totalSize}`）。
   - 合法 `Range` 请求返回 **`206 Partial Content`** 与 `Content-Range: bytes {start}-{end}/{totalSize}`。
   - 全部资源响应统一设置：`Content-Type: application/octet-stream`、`Cache-Control: public, max-age=31536000, immutable`、`Access-Control-Allow-Origin: *`、`Accept-Ranges: bytes`、`Content-Length`。

---

## 5. C FFI 与 Android JNI 原生接口

面向桌面端/iOS（C ABI）及 Android（JNI）的嵌入式核心库导出接口。

### 5.1 C FFI（`include/sod_core.h` & `src/ffi.rs`，共 13 个函数）

回调类型定义：
```c
typedef void (*sod_packet_write_cb)(const uint8_t *data, size_t len, void *ctx);
```

> **内存所有权规则**：凡返回值类型为 `char *` 的函数（`sod_get_status_json`、`sod_get_logs_json`、`sod_last_error`），均返回由 Rust `CString::into_raw()` 分配的堆字符串，调用方使用完毕后**必须**调用 `sod_free_string(ptr)` 释放，否则将导致内存泄漏。

| # | C 函数签名 | 参数说明 | 返回值 / 错误码 |
| --- | --- | --- | --- |
| 1 | `int32_t sod_init(const char *data_dir)` | `data_dir`: UTF-8 数据目录路径（幂等，若全局引擎已初始化直接返回 `0`） | `0` 成功；`-1` `data_dir` 为 NULL；`-2` 非法 UTF-8；`-3` `SodEngine::init` 失败（可用 `sod_last_error` 获取详情） |
| 2 | `int32_t sod_start_server(void)` | 无 | `0` 成功；`-1` 引擎未初始化；`-2` 启动 HTTP/HTTPS/Realtime/Proxy 服务失败 |
| 3 | `int32_t sod_stop_server(void)` | 无（内部会先停止 VPN，再关闭服务） | `0` |
| 4 | `int32_t sod_vpn_start_fd(int32_t tun_fd)` | `tun_fd`: Unix/Android `VpnService` 授予的 TUN 文件描述符 | `0` 成功；`-1` 引擎未初始化；`-2` 启动 TUN fd 引擎失败；`-3` 非 Unix 平台不支持 |
| 5 | `int32_t sod_vpn_start_callback(sod_packet_write_cb write_cb, void *ctx)` | `write_cb`: 下行 IP 包写回回调（如 iOS `NEPacketTunnelProvider`）<br>`ctx`: 用户透传上下文指针 | `0` 成功；`-1` 引擎未初始化；`-2` 启动回调式 TUN 引擎失败 |
| 6 | `int32_t sod_vpn_push_packet(const uint8_t *data, size_t len)` | `data`: 上行 IP 数据包缓冲区<br>`len`: 字节长度（需 `> 0`） | `0` 成功；`-1` 空指针或 `len == 0`；`-2` 引擎未初始化 |
| 7 | `int32_t sod_vpn_start_proxy(void)` | 无（启动本地 MITM HTTP 代理模式） | `0` 成功；`-1` 引擎未初始化；`-2` 启动代理失败 |
| 8 | `int32_t sod_vpn_stop(void)` | 无 | `0` |
| 9 | `int32_t sod_sync_assets(void)` | 无（阻塞执行 `sync_assets_blocking`） | `>= 0` 成功索引条目总数；`-1` 引擎未初始化；`-2` 同步失败 |
| 10 | `char *sod_get_status_json(void)` | 无 | 引擎未初始化返回 `"{}"`；已初始化返回 `build_status_json` 序列化的 JSON 字符串 |
| 11 | `char *sod_get_logs_json(uint64_t since_id)` | `since_id`: 增量游标，仅返回 `id > since_id` 的日志 | 引擎未初始化返回 `"{}"`；已初始化返回 `{"logs": [...]}` JSON 字符串 |
| 12 | `char *sod_last_error(void)` | 无 | 返回最近一次 FFI 错误描述字符串（无错误时为空字符串 `""`） |
| 13 | `void sod_free_string(char *ptr)` | `ptr`: 由上述返回 `char *` 的函数分配的指针（传 `NULL` 安全） | 无 |

#### `sod_get_status_json()` 返回 JSON Schema（来自 `admin::build_status_json`）

```json
{
  "server_running": true,
  "vpn_running": false,
  "per_app_vpn": false,
  "lan_enabled": false,
  "live_notifications_enabled": true,
  "auto_start_vpn": false,
  "unlock_all_music": true,
  "admin_auth_required": true,
  "web_ui_available": true,
  "custom_chart_count": 3,
  "custom_event_count": 1,
  "http_port": 18080,
  "https_port": 18443,
  "realtime_port": 18444,
  "proxy_port": 18888,
  "github_mirror": "",
  "server_version": "1.0.0",
  "asset_version": "1.0.0",
  "total_indexed_assets": 45210,
  "index_stats": [
    {
      "category": "2d-assets",
      "platform": "ios",
      "count": 15000
    }
  ],
  "cache_bytes": 1048576,
  "cache_max_mb": 512,
  "catalog_cached": ["2d-assets/ios", "3d-assets/ios"],
  "catalog_cached_count": 2,
  "master_tables_loaded": 120,
  "account_count": 5,
  "sync": {
    "running": false,
    "total_zips": 0,
    "done_zips": 0,
    "indexed_entries": 0,
    "current_zip": "",
    "last_error": null
  },
  "telemetry": {
    "active_streams": 0,
    "current_asset": "",
    "current_asset_progress": 0.0,
    "current_source_kind": "",
    "bytes_per_sec": 0,
    "total_streamed_bytes": 0,
    "cache_hits": 0,
    "api_requests": 12,
    "dns_intercepted": 0,
    "lan_dns_running": false,
    "lan_ip": "",
    "lan_dns_port": 0
  },
  "upstream_api_url": ""
}
```

#### `sod_get_logs_json(uint64_t since_id)` 返回 JSON Schema（来自 `engine::logs_json` & `LogBus`）

```json
{
  "logs": [
    {
      "id": 1,
      "timestamp": "08:30:16.123",
      "level": "INFO",
      "category": "realtime",
      "message": "Realtime StreamingHub 已启动 (cleartext h2c) -> 0.0.0.0:18444"
    }
  ]
}
```

> 日志环形缓冲区上限 `MAX_LOGS = 500` 条，`level` 为 `"INFO"` / `"WARN"` / `"ERROR"`，`timestamp` 为 UTC `"%H:%M:%S%.3f"` 格式。

---

### 5.2 Android JNI 导出（`src/jni_android.rs`，共 9 个导出函数）

所有函数均导出至 Java 类 `host.hoshino.sirius.mobileserver.SodNative`，内部直接复用 C FFI 函数，且对返回 `jstring` 的函数自动调用 `sod_free_string` 释放原生内存（若无法构造 `jstring` 返回 `NULL`）。

| # | JNI 导出符号名 | Java 参数 | 返回类型 | 委托 C FFI |
| --- | --- | --- | --- | --- |
| 1 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeInit` | `String dataDir` | `jint` | `sod_init`（取 `JString` 失败返回 `-1`，含 NUL 字节构造 `CString` 失败返回 `-2`） |
| 2 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeStartServer` | 无 | `jint` | `sod_start_server` |
| 3 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeStopServer` | 无 | `jint` | `sod_stop_server` |
| 4 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeStartVpnFd` | `jint tunFd` | `jint` | `sod_vpn_start_fd(tun_fd)` |
| 5 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeStartProxyVpn` | 无 | `jint` | `sod_vpn_start_proxy` |
| 6 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeStopVpn` | 无 | `jint` | `sod_vpn_stop` |
| 7 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeSyncAssets` | 无 | `jint` | `sod_sync_assets` |
| 8 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeGetStatusJson` | 无 | `jstring` | `sod_get_status_json`（空指针回退 `"{}"`，自动释放原指针） |
| 9 | `Java_host_hoshino_sirius_mobileserver_SodNative_nativeLastError` | 无 | `jstring` | `sod_last_error`（空指针回退 `""`，自动释放原指针） |
