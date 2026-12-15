# Sirius 完整 API 参考文档

> 架构总览见 [ARCHITECTURE.md](ARCHITECTURE.md) · 开发者 Open API 英文指南见 [OPEN_API.md](OPEN_API.md)

Sirius（`sod-core`）提供面向 **玩家 Web 门户**、**管理员后台**、**游戏客户端**、**第三方开发者 Open API**、**实时多人协同（MagicOnion）**、**资源与 MasterData 分发**（含 Cloudflare Edge Worker）以及 **移动端原生 FFI/JNI** 的完整接口体系。全仓共包含 **505 个 Axum HTTP 路由**，所有接口参数与请求/响应体 JSON 示例均已从源码与 Schema 逐一核对生成。

---

## 1. 服务端口与传输协议

源码位置：`rust/sod-core/src/server/runtime.rs`

| 服务组件 | 默认端口 | 环境变量 / 配置项 | 传输协议 | 用途说明 |
| --- | --- | --- | --- | --- |
| HTTP 入口 | `18080` | `SOD_HTTP_PORT` / `http_port` | HTTP/1.1 + `h2c` | Player Portal (`/`)、Admin Console (`/admin/`)、`/_player/*`、`/_sod/*`、`/open/v1/*` |
| HTTPS 入口 | `18443` | `SOD_HTTPS_PORT` / `https_port` | HTTPS (TLS ALPN `h2` / `http/1.1`) | 游戏客户端 API (`/api/*`) 与资源分发 (`/production/*`, `/master-data/*`) |
| MagicOnion 实时服 | `18444` | `SOD_REALTIME_PORT` / `realtime_port` | HTTP/2 gRPC StreamingHub (`h2c` / TLS / TCP Relay) | 多人 Live (`IMultiLiveHub`)、剧团聊天 (`ICircleHub`)、好友邀请通知 (`ICommonHub`) |
| 内置 HTTP/CONNECT 代理 | `18888` | `proxy_port` | HTTP / HTTPS MITM CONNECT | iOS `NEProxySettings`、Android `VpnService.setHttpProxy` 及局域网流量拦截转发 |
| 内置局域网 DNS | `5353` | `SOD_DNS_ENABLED` / `lan_dns_port` | UDP DNS | 局域网解析游戏域名至服务端 IP |
| Cloudflare Assets Worker | 边缘节点 | `deploy/cf-assets-worker` | HTTPS (Edge) | 静态游戏资源分片加速、iOS 字节补丁、R2 UGC 托管与管理 (`/_ugc/*`, `/ugc/*`, `/healthz`) |

---

## 2. 鉴权体系与隔离模型

Sirius 严格隔离 4 类身份凭证，不同模块的令牌不可混用：

| 体系 | 适用路由前缀 | 凭证传递方式 | 签发 / 校验机制 | 隔离与安全策略 |
| --- | --- | --- | --- | --- |
| **Game Session JWT** | `/api/*`、`MagicOnion Hubs` | `Authorization: Bearer <game_jwt>` | HS256 JWT (`iss = "server-of-dreams"`, `aud = "github.com/UnknownSekai/server-of-dreams"`) | 含 `uid` 与设备 `did`；支持单设备吊销检查、定向上线维护踢出；拦截 Web JWT（`401`） |
| **Web Portal JWT** | `/_player/*`（受保护路由） | `Authorization: Bearer <web_jwt>` | HS256 JWT (`iss = "server-of-dreams-web"`, `aud = "sirius-web-portal"`, 7 天有效) | `wid` 绑定 `web_users`；不能访问 `/api/*`；禁用账号返回 `403` |
| **Admin 鉴权** | `/_sod/*` | `X-Admin-Token` / `Authorization: Bearer` / `?token=` | 支持 3 种模式：`open`（未设 `admin_token` 且无 Web 用户时初始化放行）、`admin_token`（静态令牌）、`web_admin`（`role == "admin"` 且未禁用的 Web JWT） | 普通 `player` Web 账号返回 `403 ADMIN_ROLE_REQUIRED`；Game JWT 返回 `401` |
| **Developer Open API Key** | `/open/v1/*` | `X-Api-Key` / `Authorization: ApiKey <k>` / `Authorization: Bearer <k>` | 格式 `sod_dev_...`，数据库仅存 `key_prefix` 与 SHA-256 哈希；关联应用须为 `approved` | 按 `rate_limit_per_min`（默认 60）执行 60 秒滑动窗口限流；强制校验目标玩家 `allow_third_party_read` 与 `third_party_scopes`（默认关闭） |

---

## 3. 通用协议与响应约定

1. **JSON 管理与门户接口（`/_player/*`, `/_sod/*`, `/open/v1/*`）**：
   - 成功响应包含 `"ok": true` 及业务数据字段。
   - 错误响应返回对应 HTTP 状态码（`400` / `401` / `403` / `404` / `409` / `429` / `500` / `503`）与：
     ```json
     {
       "ok": false,
       "error": "<错误信息>",
       "code": "<可选错误码>"
     }
     ```
   - `/_player/*` 与 `/_sod/*` 与 `/open/v1/*` 均启用 `Access-Control-Allow-Origin: *` 跨域支持。
2. **游戏客户端协议（`/api/*`）**：
   - 使用 `application/vnd.msgpack`（MessagePack-CSharp 位置数组 + 可选 `LZ4Block` / `LZ4BlockArray` 压缩）。
   - 响应体固定为 5 个连续 MessagePack 值：`[faults, result, present, deleted, notifications]`，附带 `X-FM` 功能开关头。
   - 触发全局维护或定向账号维护时返回 `403 Forbidden`，附带 `X-Maintenance: 1` 与 Base64 编码的 `X-Maintenance-Message`。

---

## 4. API 模块文档导航

| 模块 | 文档链接 | 路由 / 接口规模 | 内容摘要 |
| --- | --- | --- | --- |
| **Player Portal API** | [docs/api/player-portal.md](api/player-portal.md) | **75 路由**（77 HTTP 操作） | 门户公开信息、排行榜、房间与相册、AssetBundle 图像/纹理解码、注册/登录/邮箱验证/Passkey/引继码、游戏账号绑定、个人仓库/成绩/导出/兑换码/Web 商店/自制谱投稿与推送/沙盒、好友系统、开发者应用申请与 Key 管理（含全部请求/响应 JSON 示例） |
| **Admin Console API 入口** | [docs/api/admin.md](api/admin.md) | **97 路由**（111 HTTP 操作） | 管理端鉴权模式、CORS 规则与子模块入口 |
| ↳ 系统与游戏账号管理 | [docs/api/admin-system.md](api/admin-system.md) | 38 路由 / 44 操作 | `admin.rs`（状态/日志/配置/邮件测试/资源同步缓存/证书/数据库导入导出）与 `user_admin.rs`（游戏账号 CRUD、全曲解锁、群发邮件、14 项快捷维护、引继码、设备吊销、对象编辑器、存档导入导出） |
| ↳ 内容、运营与后台运维 | [docs/api/admin-ops.md](api/admin-ops.md) | 59 路由 / 67 操作 | `content_admin.rs`（自制谱审核与 Criware 音频转码、自定义活动与排行结算）与 `ops_admin.rs`（远程转发与 WebDAV/S3 存储测试、公告、登录奖励、CDKey、Web 商店、静态媒体、敏感词、Web 用户、开发者审核、实时房间、剧团监控、联赛、MasterData 补丁） |
| **Developer Open API** | [docs/OPEN_API.md](OPEN_API.md) | **6 路由** | 面向第三方工具的只读开放接口（`/open/v1/ping`、`summary`、`profile`、`scores`、`box`、`gacha-history`），含申请流程、限流、隐私授权与完整错误码 |
| **Game Client API 入口** | [docs/api/game-api.md](api/game-api.md) | **312 路由** | MessagePack-CSharp 位置数组编解码规范、`CommonResponse` 5 元组、Game JWT 隔离与 `upstream_proxy_mw` 维护转发机制 |
| ↳ 核心、演出与养成模块 | [docs/api/game-core-and-gameplay.md](api/game-core-and-gameplay.md) | 155 路由 | `core_routes` (34)、`gameplay_routes` (70)、`progression_routes` (51)，附基于 `keys.json` 解码的完整请求体 JSON 与 `[key]` 位置注释 |
| ↳ 社交、相册与活动模块 | [docs/api/game-social-and-events.md](api/game-social-and-events.md) | 157 路由 | `friends_routes` (21)、`circles_routes` (36)、`photo_routes` (20)、`events_leagues_routes` (68)、`social_and_extra_routes` (12)，附完整解码请求体 JSON 与响应模型 |
| **资源、实时与原生桥接** | [docs/api/assets-and-realtime.md](api/assets-and-realtime.md) | 8 资源路由 + 7 Web UI 路由 + 31 RPC + CF Worker + 22 原生导出 | 游戏静态资源与 MasterData 4 级解析（`assets/routes.rs`）、Web UI SPA 路由（`web_ui_router`）、MagicOnion HTTP/2 StreamingHub（`IMultiLiveHub` / `ICircleHub` / `ICommonHub`）、Cloudflare Assets Worker（`/_ugc/*`, `/ugc/*`, `/healthz`, Range/补丁）以及 C FFI / Android JNI |

---

## 5. Developer Open API（`/open/v1/*`）快速参考

详细英文规范与完整 JSON 示例请参阅 [OPEN_API.md](OPEN_API.md)。

| 方法 | 路径 | 所需 Scope | 说明 |
| --- | --- | --- | --- |
| `GET` | `/open/v1/ping` | 任意有效 Key | 校验 API Key 有效性、已授权 scopes 及每分钟限流配额（`rate_limit_per_min`） |
| `GET` | `/open/v1/users/:target/summary` | `profile` | 获取已授权用户的摘要信息（支持数字 `user_id` 或 `hash_user_id` 查询） |
| `GET` | `/open/v1/users/:target/profile` | `profile` | 获取已授权用户的个人名片详情（昵称、简介、Rank、Rate、SP、称号等） |
| `GET` | `/open/v1/users/:target/scores` | `scores` | 获取已授权用户的歌曲成绩列表（支持可选 `?difficulty=` 过滤） |
| `GET` | `/open/v1/users/:target/box` | `box` | 获取已授权用户的持有物仓库（`?category=` 支持 `characters`, `posters`, `accessories`, `photos`, `items` 等） |
| `GET` | `/open/v1/users/:target/gacha-history` | `gacha` | 获取已授权用户的抽卡历史记录 |
