# Game Client API (`/api/*`)

> 返回 [API 总览](../API.md)

Game Client API 兼容游戏客户端的 HTTP/HTTPS 通信协议，共包含 **312 个路由**，分布于 `rust/sod-core/src/server/routes/` 下的 8 个模块。各端点的完整解码请求体 JSON、响应模型及位置索引注释已拆分至两份子文档中。

---

## 1. 子文档导航

| 模块文档 | 源码文件 | 路由数 | 主要覆盖范围 |
| --- | --- | ---: | --- |
| [核心与玩法接口 (game-core-and-gameplay.md)](game-core-and-gameplay.md) | `core_routes.rs` (34), `gameplay_routes.rs` (70), `progression_routes.rs` (51) | 155 | 环境配置、注册/鉴权/引继、登录同步、公告、名片、Live 演出、稽古、编队、角色/饰品/海报养成、抽卡、商店、剧情/漫画、任务、礼物箱、道具 |
| [社交、相册、活动与多人房间 (game-social-and-events.md)](game-social-and-events.md) | `friends_routes.rs` (21), `circles_routes.rs` (36), `photo_routes.rs` (20), `events_leagues_routes.rs` (68), `social_and_extra_routes.rs` (12) | 157 | 好友与邀请、剧团管理与排行、照片/相册/MV、试镜、各类活动排行与奖励、内购模拟、联赛与 TripleCast、多人房间管理与 `/api/*rest` 兜底 |

---

## 2. 通信协议与编码格式（MessagePack-CSharp Wire）

源码位置：`rust/sod-core/src/server/helpers/msgpack_wire.rs`、`rust/sod-core/src/server/helpers/schema.rs`、`rust/sod-core/assets/schema/keys.json`

### 请求编码与压缩

- 游戏客户端向 `/api/*` 发送 **MessagePack-CSharp 位置数组**（非字符串键 Map），其中数组下标 `key` 对应 `rust/sod-core/assets/schema/keys.json` 中各 Payload 模型的 `[key]` 位置。
- 支持以下 LZ4 压缩扩展类型，服务端 `unpack_request` 会自动递归解压：
  - `Ext(99)`（`LZ4Block`）：内含解压后长度与单段 LZ4 块。
  - `Ext(98)`（`LZ4BlockArray`）：多段 LZ4 分块数组。
- 子文档中的 JSON 请求体与响应体展示的是服务端经过 `decode_payload` / `to_wire_model` 映射后的字段结构，并在注释中标注 `// [key] type` 位置索引。

### 身份鉴权（Game Session JWT）

请求头携带：

```http
Authorization: Bearer <game_jwt>
```

JWT Claims 结构（HS256，使用 `config.jwt_secret` 签名，`iss = "server-of-dreams"`, `aud = "github.com/UnknownSekai/server-of-dreams"`）：

- `uid` (`string`): 游戏用户 ID
- `did` (`string`, 可选): 授权设备 ID（用于单设备吊销检查）
- `lc`, `pf`, `gv`, `ld`（会话 token 附加字段，由 `/api/Account/Authenticate` 签发）
- 有效期：注册/引继短期 Token 为 `3600s`，`Authenticate` 会话 Token 为 `86400s`。

### 响应格式（`CommonResponse` 5 元组）

响应固定返回 `Content-Type: application/vnd.msgpack` 与功能维护掩码头 `X-FM: <feature_maintenance_flags>`（HTTP 状态码通常为 `200 OK`；维护拦截时为 `403 Forbidden`）。响应体为**连续写入的 5 个 MessagePack 值**（非外层数组包裹）：

1. `faults`: `Fault[]` — 业务错误列表，每项为 `[error_code, message, stack_trace]`
2. `result`: `Any` — 主返回值（`EnvironmentResult` / `AuthenticateResult` / `bool` / 对象数组或 `Nil`）
3. `present`: `DataObject[]` — 本次增量同步下发的用户实体列表，每项为 `[union_key, fields_array]`
4. `deleted`: `Deleted[]` — 需客户端本地移除的对象列表，每项为 `[type_name, id]`
5. `notifications`: `Notification[]` — 推送通知列表

---

## 3. 全局中间件机制（`upstream_proxy_mw`）

源码位置：`rust/sod-core/src/server/routes/mod.rs`

所有进入 `/api/*` 的请求会依次经过以下中间件处理：

1. **Token 隔离检查**：若传入的是 Web Portal JWT（`aud = "sirius-web-portal"`），直接返回 `401 Unauthorized`，严禁门户令牌直接访问游戏接口。
2. **设备吊销检查**：除重新鉴权入口（`/api/Account/Authenticate`、`/api/Account/GetTakeOverAccount`、`/api/Account/Register`、`/api/Account/Regist`）及维护豁免路径外，若 JWT 中 `did` 已被吊销或 `iat` 早于吊销时间戳，返回 `401 Unauthorized`。
3. **定向在线维护推送**：当管理员或玩家门户修改了某账号数据后，若该账号在线设备的 JWT `iat <= triggered_at_secs`，中间件返回 `403 Forbidden`（`Fault("MAINTENANCE", reason)`）并携带维护响应头，提示客户端返回标题页重载。
4. **全局维护模式**：当 `config.maintenance == true` 时，除以下豁免路径外一律返回 `403 Forbidden`：
   - `/api/Environment`
   - `/api/Ping`
   - `/api/Home/GetNotificationsInTitleAsync`
   - `/api/Home/GetNotificationsInTitleAsync/*`
   - 维护响应头：`X-Maintenance: 1`、`X-FM: <flags>`、`X-Maintenance-Message: <base64_utf8>`。
5. **上游代理转发（Remote Forward）**：当 `config.remote_forward.enabled == true` 或 `config.upstream_api_url` 非空时，将 `/api/*` 请求（最大 16 MiB Body）透明转发至上游 API 服务器。
