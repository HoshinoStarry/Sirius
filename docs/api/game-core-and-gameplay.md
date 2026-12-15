# Game Client API 详细参考：核心、演出养成与游戏进程

> 返回 [API 总览](../API.md) | [Game API 总览](game-api.md)

本文档覆盖游戏客户端 API（`/api/*` 及场景剧本接口）三大核心路由模块共 **155 个路由** 的完整接口规范：

- **模块一**：[`core_routes.rs`](../../rust/sod-core/src/server/routes/core_routes.rs) — 核心、账号、数据同步、主页与玩家配置（**34 路由**）
- **模块二**：[`gameplay_routes.rs`](../../rust/sod-core/src/server/routes/gameplay_routes.rs) — Live 演出、稽古（Lesson）、编队（Party）、角色、饰品与海报（**70 路由**）
- **模块三**：[`progression_routes.rs`](../../rust/sod-core/src/server/routes/progression_routes.rs) — 抽卡（Gacha）、商店（Shop）、剧情（Episode/Comic）、任务（Mission）、持有物（Possession）、礼物箱（Inbox）与道具（Item）（**51 路由**）

---

## 协议与解码说明

1. **网络层线格式（MessagePack-CSharp Wire）**
   - 所有 `/api/*` 请求与响应在网络层默认使用 `Content-Type: application/vnd.msgpack`（MessagePack-CSharp 位置数组）。
   - 服务端 `unpack_request` 自动解压 `Ext(99)`（`LZ4Block`）与 `Ext(98)`（`LZ4BlockArray`）压缩载荷，并按 `rust/sod-core/assets/schema/keys.json` 的 `[key]` 位置索引映射字段。
   - 所有 `/api/*` 响应体为连续写入的 **5 元组 MessagePack 值**（非外层数组包裹，响应头含 `X-FM: <feature_maintenance_flags>`）：
     1. `faults`: `Fault[]`（错误列表，每项为 `[0] error_code: string?`, `[1] message: string?`, `[2] stack_trace: string?`）
     2. `result`: 接口主返回值（具体模型位置数组、布尔模型 `BooleanResult`、`ReceivedThing[]` 或 `Nil`）
     3. `present`: `DataObject[]`（本次同步下发/更新的用户存档对象，每项为 `[union_key, fields_array]`，类型编号见 `unions.json`）
     4. `deleted`: `Deleted[]`（本次需从客户端删除的对象）
     5. `notifications`: 推送通知列表
2. **文档中的 JSON 示例约定**
   - 本文档中的所有 JSON 请求体与响应体展示的是服务端 `decode_payload` / `to_wire_model` 解码映射后的逻辑字段名。
   - 每个字段后均以注释标注 `// [key] type`，其中 `[key]` 为 `keys.json` 中的 MessagePack 位置索引（部分模型索引存在跳跃，未定义索引在网络层以 `Nil` 填充）。
   - 若某模型在 `keys.json` 中无对应条目（`from_wire_model` 回退为 `mp_to_json`），或路由处理器额外读取了别名/自定义字段，文档中均会明确标出。
3. **默认请求体大小与全局中间件**
   - 下列 155 个路由均未单独覆盖 Axum `DefaultBodyLimit`（本地直连默认 2 MiB；启用上游转发时 `upstream_proxy_mw` 最大读取 16 MiB）。
   - 除 `/api/Environment`、`/api/Environment/Ping`、`/api/Home/GetNotificationsInTitleAsync`（含 `/:id`）以及重新鉴权入口（`/api/Account/Authenticate`、`/api/Account/GetTakeOverAccount`、`/api/Account/Register`、`/api/Account/Regist`）外，携带有效 JWT 的请求还会经过设备吊销校验与定向维护拦截（详细规则见 [Game API 总览](game-api.md#2-全局中间件行为upstream_proxy_mw)）。

---

## 目录

- [1. 核心、账号与主页（`core_routes.rs`，34 路由）](#1-核心账号与主页core_routesrs34-路由)
  - [1.1 环境与心跳](#11-环境与心跳)
  - [1.2 账号注册、鉴权、引继与绑定](#12-账号注册鉴权引继与绑定)
  - [1.3 登录与数据同步](#13-登录与数据同步)
  - [1.4 主页、登录奖励与公告](#14-主页登录奖励与公告)
  - [1.5 玩家配置与名片](#15-玩家配置与名片)
- [2. 演出、稽古、编队与养成（`gameplay_routes.rs`，70 路由）](#2-演出稽古编队与养成gameplay_routesrs70-路由)
  - [2.1 Live 演出与音乐课程（27 路由）](#21-live-演出与音乐课程27-路由)
  - [2.2 稽古 Lesson（6 路由）](#22-稽古-lesson6-路由)
  - [2.3 编队 Party 与 Triple Cast 编队（12 路由）](#23-编队-party-与-triple-cast-编队12-路由)
  - [2.4 角色养成与关联（14 路由）](#24-角色养成与关联14-路由)
  - [2.5 饰品（6 路由）](#25-饰品6-路由)
  - [2.6 海报（5 路由）](#26-海报5-路由)
- [3. 抽卡、商店、剧情、任务、礼物箱与道具（`progression_routes.rs`，51 路由）](#3-抽卡商店剧情任务礼物箱与道具progression_routesrs51-路由)
  - [3.1 抽卡 Gacha（11 路由）](#31-抽卡-gacha11-路由)
  - [3.2 商店与集市 Shop / Market（12 路由）](#32-商店与集市-shop--market12-路由)
  - [3.3 剧情与剧本 Scene / Episode（4 路由）](#33-剧情与剧本-scene--episode4-路由)
  - [3.4 漫画与任务 Comic / Mission / CharacterMission（11 路由）](#34-漫画与任务-comic--mission--charactermission11-路由)
  - [3.5 持有物 Possessions（4 路由）](#35-持有物-possessions4-路由)
  - [3.6 礼物箱 Inbox（5 路由）](#36-礼物箱-inbox5-路由)
  - [3.7 道具 Items（4 路由）](#37-道具-items4-路由)

---

## 1. 核心、账号与主页（`core_routes.rs`，34 路由）

### 1.1 环境与心跳

#### `POST /api/Environment`

- **Handler**：`get_environment`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`EnvQuery`）：
  - `applicationVersion`: `Option<String>` — 客户端版本号；仅当与服务端 `cfg.server_version` 精确匹配时才返回完整端点配置，否则返回空 `EnvironmentResult`。
  - `gameVersion`: `Option<i64>` — 客户端游戏版本/平台标识（服务端提取但当前未用于分支）。
- **请求体**：无请求体（handler 仅读取 `headers.get("host")` 与 `Query(q)` 判断自定义端口后缀）。
- **响应**：
  - `CommonResponse.result`：`EnvironmentResult`
  - `present`：无
  - 若处于全局维护状态且配置了 `maintenance_message`，额外返回响应头 `X-Maintenance-Message`（Base64 编码）。

```json
// EnvironmentResult
{
  "application_version": "1.14.0",                              // [0] string?
  "asset_version": "20260101",                                  // [1] string?
  "api_endpoint": "https://lb-api.wds-stellarium.com",          // [2] string?
  "maintenance_api_endpoint": null,                             // [3] string?
  "news_api_endpoint": null,                                    // [4] string?
  "is_maintenance": false,                                      // [5] bool
  "master_data_url": "https://assets-e.wds-stellarium.com/master-data/production", // [6] string?
  "static_content_url": "https://assets-e.wds-stellarium.com/production/static-assets", // [7] string?
  "asset_url": "https://assets-e.wds-stellarium.com/production", // [8] string?
  "is_app_review": false,                                       // [9] bool
  "photo_content_url": "https://assets-e.wds-stellarium.com",   // [10] string?
  "multi_real_time_server_url": "https://lb-realtime.wds-stellarium.com", // [11] string?
  "external_payment_url": "https://lb-api.wds-stellarium.com/web-shop" // [12] string?
}
```

#### `GET /api/Environment/Ping`

- **Handler**：`ping`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：无

```json
// BooleanResult
{
  "is_success": true // [0] bool
}
```

---

### 1.2 账号注册、鉴权、引继与绑定

#### `POST /api/Account/Register`

- **Handler**：`account_register`
- **鉴权**：无需鉴权（但若服务端开启 `cfg.require_web_takeover_login`，直接返回 `403 Forbidden` + `X-Maintenance: 1` + `Fault("MAINTENANCE", guide)` 引导前往玩家门户注册）。
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`RegisterPayload`）：

```json
// RegisterPayload
{
  "name": "Actor" // [0] string? — 玩家昵称（默认 "Actor"，会经过敏感词检查）
}
```

- **响应**：
  - `CommonResponse.result`：`AccountRegistResult`（`error_type` 为 `AccountRegisterErrorTypes`：`0=None_`, `1=NgWord`, `2=TooManyRegistrations`）
  - `present`：无

```json
// AccountRegistResult
{
  "token": "eyJhbGciOiJIUzI1NiIs...", // [0] string? — 3600s 短期设备 JWT（含 uid 与 did）
  "error_type": 0                     // [1] AccountRegisterErrorTypes (enum: 0=None_, 1=NgWord, 2=TooManyRegistrations)
}
```

#### `POST /api/Account/Regist`

- **Handler**：`account_register`（`/api/Account/Register` 别名）
- **鉴权**：无需鉴权（同 `/api/Account/Register`）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`RegisterPayload`）：

```json
// RegisterPayload
{
  "name": "Actor" // [0] string? — 玩家昵称（默认 "Actor"）
}
```

- **响应**：
  - `CommonResponse.result`：`AccountRegistResult`
  - `present`：无

#### `POST /api/Account/Authenticate`

- **Handler**：`account_authenticate`
- **鉴权**：无需 Bearer JWT（通过请求体中的 `login_token` 鉴权）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`AuthenticatePayload`）：

```json
// AuthenticatePayload
{
  "login_token": "eyJhbGciOiJIUzI1NiIs...", // [0] string? — 注册或引继返回的 login_token（本地 JWT 或外部凭证）
  "game_version": 1,                        // [1] GameVersions (enum: 0=Unknown, 1=AppStore, 2=GooglePlay；handler 亦兼容字符串或含 name 的对象)
  "apk_hash": null,                         // [2] string? — 客户端 APK 哈希（keys.json 字段，handler 未读取）
  "apk_application_signature": null,        // [3] string? — 客户端应用签名（keys.json 字段，handler 未读取）
  "application_version": "1.14.0"           // [4] string? — 应用版本（keys.json 字段，handler 未读取）
}
```

- **响应**：
  - `CommonResponse.result`：`AuthenticateResult`（若设备已被吊销，返回空 `token` 并附带 `Fault { error_code: "DEVICE_REVOKED", message: "该设备已被注销下线，请使用引继码重新登录" }`）
  - `present`：无

```json
// AuthenticateResult
{
  "token": "eyJhbGciOiJIUzI1NiIs...", // [0] string? — 86400s 会话 JWT（含 uid、did、platform）
  "ban_level": 0,                     // [1] BanLevels (enum: 0=Normal, 1=Warning, 2=Suspend, 3=Delete)
  "warned_until": null                // [2] DateTime? — 警告截止时间（微秒/Timestamp）
}
```

#### `POST /api/Account/UpdateBirthDate`

- **Handler**：`account_update_birth_date`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`RegisterBirthDayPayload`）：

```json
// RegisterBirthDayPayload
{
  "birth_date": "2000-01-01T00:00:00Z" // [0] DateTime — ISO-8601 字符串，写入 UserPreference.birthDate
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`（未鉴权返回 `false`，成功返回 `true`）
  - `present`：`UserPreference`

#### `POST /api/Account/GetConfirmationCode`

- **Handler**：`account_get_confirmation_code`
- **鉴权**：可选 `Authorization: Bearer <game_jwt>`（缺省回退 `uid = 0`，`hash_id(uid.max(1))`）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`TimedConfirmationCode`
  - `present`：无

```json
// TimedConfirmationCode
{
  "confirmation_code": "1234567890", // [0] string? — 10 位用户 Hash 确认码
  "remaining_seconds": 300           // [1] int — 固定返回 300
}
```

#### `POST /api/Account/RegisterTakeOverPassword`

- **Handler**：`account_register_takeover_password`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`RegisterTakeOverPasswordPayload`）：

```json
// RegisterTakeOverPasswordPayload
{
  "password": "my_takeover_password" // [0] string? — 游戏内设置的引继密码
}
```

- **响应**：
  - `CommonResponse.result`：`TakeOverCodeResult`（若账号已绑定网页门户用户，返回 `is_success: false` 并附带 `Fault { error_code: "TAKEOVER_MANAGED_BY_WEB", message: "该账号已绑定网页用户，请前往网页端查看或管理引继码" }`）
  - `present`：`ConnectWithPassword`（成功时同步）

```json
// TakeOverCodeResult
{
  "is_success": true,           // [0] bool
  "linkage_code": "1234567890"  // [1] string? — 10 位引继码
}
```

#### `POST /api/Account/GetTakeOverAccount`

- **Handler**：`account_get_takeover`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`TakeOverAccountPayload`）：

```json
// TakeOverAccountPayload
{
  "linkage_code": "1234567890", // [0] string? — 10 位引继码
  "password": "123456"          // [1] string? — 静态引继密码或门户 6/8 位动态 TOTP
}
```

- **响应**：
  - `CommonResponse.result`：`TakeOverAccountResult`
  - `present`：无

```json
// TakeOverAccountResult
{
  "is_success": true,                   // [0] bool
  "user_id": "1234567890",              // [1] string? — Hash User ID
  "name": "Actor",                      // [2] string? — 玩家昵称
  "rank": 10,                           // [3] int — 玩家 Rank
  "login_token": "eyJhbGciOiJIUzI1NiIs..." // [4] string? — 新设备短期设备 JWT（3600s）
}
```

#### `POST /api/Account/TakeOverWithAccountConnect`

- **Handler**：`account_takeover_connect`（存根实现）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体（服务端不读取 Body，直接返回空 `TakeOverAccountResult`）
- **响应**：
  - `CommonResponse.result`：`TakeOverAccountResult`（全默认/空值）
  - `present`：无

#### `POST /api/Account/ConnectAccount`

- **Handler**：`account_connect`（存根实现）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: false`）
  - `present`：无

#### `POST /api/Account/DisconnectAccount/:provider`

- **Handler**：`account_disconnect`（存根实现）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `provider`: `i64` — 外部账号平台标识
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: false`）
  - `present`：无

#### `GET /api/Account/GetCurrentUserData`

- **Handler**：`account_get_current`
- **鉴权**：可选 `Authorization: Bearer <game_jwt>`（按 `uid` 查询 `User` 对象，未鉴权 `uid=0` 返回空对象）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`UserResult`
  - `present`：无

```json
// UserResult
{
  "user": {                                   // [0] User?
    "id_": 1,                                 // [0] long
    "player_rank": 1,                         // [1] int
    "current_rank_point": 0,                  // [2] int
    "current_stamina": 100,                   // [3] int
    "max_stamina_restored_at": "2026-01-01T00:00:00+00:00", // [4] DateTime
    "paid_jewel": 0,                          // [5] int
    "free_jewel": 3000,                       // [6] int
    "coin": 10000,                            // [7] int
    "player_rank_limit": 200,                 // [8] int
    "stamina_recover_times_with_jewel": 0,    // [9] int
    "circle_usage_restrictions_end_time": "0001-01-01T00:00:00+00:00", // [10] DateTime
    "circle_id": null,                        // [11] string?
    "game_start_at": "2026-01-01T00:00:00+00:00", // [12] DateTime
    "hash_user_id": "1234567890",             // [13] string?
    "ban_level": 0,                           // [14] BanLevels
    "tutorial_status": 99,                    // [15] TutorialStatus
    "monthly_payment": 0,                     // [16] int
    "splash_last_displayed_at": "0001-01-01T00:00:00+00:00", // [17] DateTime
    "is_caped_player_rank": false,            // [18] bool
    "require_caped_player_rank_announce": false // [19] bool
  }
}
```

#### `POST /api/Account/Delete`

- **Handler**：`account_delete`（存根实现）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`AccountDeletionResult`（`[0] is_success: bool`, `[1] error: AccountDeletionErrorTypes?`）
  - `present`：无

```json
// AccountDeletionResult（服务端当前返回空对象，wire 默认值）
{
  "is_success": false, // [0] bool
  "error": null        // [1] AccountDeletionErrorTypes? (enum: 0=None_, 1=EnrolledCircle)
}
```

---

### 1.3 登录与数据同步

#### `POST /api/Login`

- **Handler**：`login_login`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`LoginResult`
  - `present`：首次登录（`last_login_at == 0`）同步 `Inbox`, `FriendInvitation`, `MissionPass`, `User`；非首次登录同步 `Inbox`, `User`。

```json
// LoginResult
{
  "invalided_star_passes": [],              // [0] StarPassTypes[]?
  "login_pass_notification": 0,             // [1] LoginPassNotificationTypes
  "is_approaching_login_pass_invalided": false, // [2] bool
  "invalided_item_master_ids": [],          // [3] long[]?
  "approaching_item_master_ids": [],        // [4] long[]?
  "story_event_point_exchange_result": [],  // [5] StoryEventPointExchangeResult[]?
  "invalided_buff_item_master_ids": []      // [6] long[]?
}
```

#### `GET /api/data/master`

- **Handler**：`data_master`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`MasterDataManifest`
  - `present`：无

```json
// MasterDataManifest
{
  "uri": "2026-09-29/mastermemory_1790650220_1790650220.db", // [0] string?
  "sas_token": "",                                          // [1] string?
  "version": "1790650220_1790650220",                       // [2] string?
  "publish_timestamp": 1790650220                           // [3] long
}
```

#### `GET /api/data/user`

- **Handler**：`data_user`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`（未鉴权返回空数组）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`DataObject[]`（全量用户存档对象数组，每项为 `[union_key, fields_array]`；同时会执行每日次数刷新、联赛基础数据初始化、自定义活动同步以及默认/全曲解锁）
  - `present`：无（全量数据直接放在 `result` 中）

---

### 1.4 主页、登录奖励与公告

#### `POST /api/Home/CheckEexternalPayment`

> 注：路由路径保留原客户端拼写 `CheckEexternalPayment`。

- **Handler**：`home_check_external_payment`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`EexternalPaymentResult`
  - `present`：无

```json
// EexternalPaymentResult
{
  "received_jewel_shop_item_master_ids": [] // [0] long[]?
}
```

#### `POST /api/Home/CheckReceiveLoginBonus`

- **Handler**：`home_login_bonus`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`（未鉴权返回空数组）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`LoginBonusResult[]`（本次可领取的登录奖励列表；按 04:00 JST 日切结算）
  - `present`：按奖励发放方式同步 `Inbox` 或直发后的各类对象（`User`、`Currency`、`Item`、`Character`、`Poster` 等）

```json
// LoginBonusResult（数组元素）
{
  "login_bonus_id": 1,                                // [0] long
  "current_login_count": 1,                           // [1] int
  "received_things": [                                // [2] ReceivedThing[]?
    {
      "type": 13,                                     // [0] ThingTypes (13=Jewel)
      "id_": 0,                                       // [1] long?
      "quantity": 300,                                // [2] int
      "original_type": null,                          // [3] ThingTypes?
      "original_id": null,                            // [4] long?
      "after_phase": null,                            // [5] int?
      "sent_inbox": false                             // [6] bool
    }
  ],
  "title": "每日登录奖励",                             // [3] string?
  "type": 1,                                          // [4] LoginBonusTypes (1=Normal, 2=Special, 3=Comeback)
  "start_date": "2026-01-01T00:00:00Z",               // [5] DateTime
  "end_date": null,                                   // [6] DateTime?
  "message_template": null,                           // [10] string?
  "background_image_path": null,                      // [11] string?
  "cardboard_image_path": null,                       // [12] string?
  "logo_image_path": null,                            // [13] string?
  "total_days": 7,                                    // [14] int
  "is_loop": true,                                    // [15] bool
  "order": 1,                                         // [16] int
  "details": [                                        // [17] LoginBonusDetail[]?
    {
      "thing_type": 13,                               // [0] ThingTypes
      "thing_id": 0,                                  // [1] long
      "thing_quantity": 300,                          // [2] int
      "login_count": 1                                // [3] int
    }
  ],
  "navigation_spine_id": null,                        // [18] string?
  "voice_asset_id": null,                             // [19] string?
  "head_motion_master_id": null,                      // [20] long?
  "facial_expression_master_id": null,                // [21] long?
  "head_direction_master_id": null,                   // [22] long?
  "body_motion_master_id": null,                      // [23] long?
  "lip_sync_master_id": null,                         // [24] long?
  "layout_type": 1,                                   // [25] LoginBonusLayoutTypes (1=Normal, 2=Special)
  "comeback_campaign_master_id": null,                // [26] long?
  "login_bonus_spine_group": null                     // [27] LoginBonusSpineGroup?
}
```

#### `POST /api/Home/GetMultiLiveRestrictionNotification`

- **Handler**：`home_multi_live_restriction`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: false`）
  - `present`：无

#### `POST /api/Home/GetNotificationsAsync`

- **Handler**：`home_notifications`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`NotificationResult[]`（当前时间窗口内启用的公告列表）
  - `present`：无

```json
// NotificationResult（数组元素）
{
  "id_": 1,                                     // [0] long
  "banner_path": "game_banner_1",               // [1] string?
  "title": "服务器公告",                         // [2] string?
  "posting_at": "2026-01-01T00:00:00Z",         // [3] DateTime
  "last_updated_at": "2026-01-01T00:00:00Z",    // [4] DateTime
  "notification_tab_category": 1,               // [5] NotificationTabCategory (1=Important, 2=UpdateInformation, 3=BugInformation)
  "notification_category": 1,                   // [6] NotificationCategory (1=Notification, 2=Update, 3=Campaign, 4=Event, 5=Gacha, 6=Bug)
  "is_confirmation": false,                     // [7] bool
  "order": 1                                    // [8] int
}
```

#### `POST /api/Home/GetNotificationsAsync/:id`

- **Handler**：`home_notification_detail`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `id`: `i64` — 公告 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`NotificationContentResult`（公告正文自动转为 `NotificationBodyContent[]` 的 JSON 字符串）
  - `present`：无

```json
// NotificationContentResult
{
  "id_": 1,                                     // [0] long
  "body": "[{\"Element\":4,\"Data\":\"正文内容\"}]", // [1] string?
  "title": "服务器公告",                         // [2] string?
  "posting_at": "2026-01-01T00:00:00Z",         // [3] DateTime
  "last_updated_at": "2026-01-01T00:00:00Z",    // [4] DateTime
  "notification_tab_category": 1,               // [5] NotificationTabCategory
  "notification_category": 1,                   // [6] NotificationCategory
  "banner_path": "game_banner_1"                // [7] string?
}
```

#### `GET /api/Home/GetNotificationsInTitleAsync`

- **Handler**：`home_notifications`（维护模式豁免）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：同 `POST /api/Home/GetNotificationsAsync`（`NotificationResult[]`）

#### `GET /api/Home/GetNotificationsInTitleAsync/:id`

- **Handler**：`home_notification_detail`（维护模式豁免）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `id`: `i64` — 公告 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：同 `POST /api/Home/GetNotificationsAsync/:id`（`NotificationContentResult`）

#### `POST /api/Home/UpdateNotificationReadTime`

- **Handler**：`home_update_notif_read`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`ReadNotificationPayload`）：

```json
// ReadNotificationPayload
{
  "tab_category": 1,                   // [0] NotificationTabCategory (1=Important, 2=UpdateInformation, 3=BugInformation)
  "read_at": "2026-01-01T00:00:00Z"    // [1] DateTime — 缺省回退为当前服务器时间
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Notification`

---

### 1.5 玩家配置与名片

#### `POST /api/Player/RecoverStaminaByJewel`

- **Handler**：`player_recover_stamina`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体（固定扣除 50 星石并恢复当前 Rank 对应的最大体力值）
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（星石不足或未鉴权返回 `false`）
  - `present`：`User`, `Currency`

#### `POST /api/Player/ReleasePlayerRankCap`

- **Handler**：`player_release_rank_cap`（存根实现）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: true`）
  - `present`：无

#### `POST /api/Player/SetHomeBGM`

- **Handler**：`player_set_home_bgm`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`SetHomeBGMPayload`）：

> 注：`SetHomeBGMPayload` 未在 `keys.json` 中定义，`from_wire_model` 回退为 `mp_to_json`。handler 依次读取 `home_bgm_master_id` 与 `m_home_bgm_id`。

```json
// SetHomeBGMPayload（mp_to_json 直接键值映射）
{
  "home_bgm_master_id": 1 // long — 或使用别名 "m_home_bgm_id"，更新 HomeDisplayPreference.mHomeBgmId
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`HomeDisplayPreference`

#### `POST /api/Player/UpdateCapedPlayerRankAnnounce`

- **Handler**：`player_update_caped_announce`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体（将 `User.requireCapedPlayerRankAnnounce` 置为 `false`）
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`User`

#### `POST /api/Player/UpdateGameHintRead`

- **Handler**：`player_update_game_hint`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`UpdateGameHintPayload`）：

```json
// UpdateGameHintPayload
{
  "categories": [1, 2] // [0] PageCategories[]? — 已读教学提示页面分类 ID 列表
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`GameHint`（按本次更新的分类 ID 同步）

#### `POST /api/Player/UpdateHomeDisplayPreference`

- **Handler**：`player_update_home_display`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`UpdateHomeDisplayPreferencePayload`）：

> 注：`keys.json` 中索引 `1` 与 `6` 未定义（Wire 数组中为 `Nil`）。

```json
// UpdateHomeDisplayPreferencePayload
{
  "home_character_base_master_id": 101,        // [0] long?
  "member_character_base_master_id": 102,      // [2] long?
  "story_character_base_master_id": 103,       // [3] long?
  "shop_character_base_master_id": 104,        // [4] long?
  "home_costume_master_id": 10101,             // [5] long?
  "member_costume_master_id": 10201,           // [7] long?
  "story_costume_master_id": 10301,            // [8] long?
  "shop_costume_master_id": 10401,             // [9] long?
  "illust_character_master_id": 110010,        // [10] long
  "display_awakening_status": false,           // [11] bool
  "home_character_display_type": 0,            // [12] HomeCharacterDisplayTypes (0=CharacterModel, 1=Illust)
  "login_bonus_character_base_master_id": 101, // [13] long?
  "login_bonus_spine_costume_master_id": 10101 // [14] long?
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`HomeDisplayPreference`

#### `POST /api/Player/UpdateSplashLastDisplayTime`

- **Handler**：`player_update_splash`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体（将 `User.splashLastDisplayedAt` 更新为当前服务器时间戳）
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`User`

#### `POST /api/Player/UpdateTutorial`

- **Handler**：`player_update_tutorial`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`UpdateTutorialPayload`）：

```json
// UpdateTutorialPayload
{
  "tutorial_status": 99 // [0] TutorialStatus (有序阶段: 0=Start, 1=TutorialDownLoad, 2=MainScenario, 3=TheaterMovie, 4=Home, 5=InGame, 6=MiniTalk, 99=Finish)
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`（仅当目标阶段不早于当前阶段时更新并返回 `true`）
  - `present`：`User`

#### `POST /api/Profiles/Edit`

- **Handler**：`profile_edit`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`EditUserProfilePayload`）：

> 注：服务端对 `name` 与 `introduction` 进行敏感词检查；若命中敏感词则返回 `BooleanResult { is_success: false }` 并下发原 `UserProfile`。

```json
// EditUserProfilePayload
{
  "name": "Actor",                     // [0] string?
  "introduction": "よろしくお願いします", // [1] string?
  "main_u_character_id": 1,            // [2] long
  "m_nameplate_id": null,              // [3] long?
  "m_name_color_id": 1,                // [4] long
  "m_trophy_id1": null,                // [5] long?
  "m_trophy_id2": null,                // [6] long?
  "m_trophy_id3": null,                // [7] long?
  "is_public_player_rate": true,       // [8] bool
  "display_awakening_status": false,   // [9] bool
  "main_character_master_id": 110010,  // [10] long
  "name_base_color_masterid": 1,       // [11] long (注意 keys.json 字段拼写为 masterid)
  "icon_frame_master_id": 0,           // [12] long
  "home_skin_master_id": 1             // [13] long
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`UserProfile`

---

## 2. 演出、稽古、编队与养成（`gameplay_routes.rs`，70 路由）

### 2.1 Live 演出与音乐课程（27 路由）

> **共用模型说明（`StartLivePayload` 与 `LiveUnit`）**：
> 以下 7 个标准/活动开始演出接口共用 handler `lives_start`，接收 `StartLivePayload` 并返回 `LiveUnit`（同时在服务端 `active_live` KV 记录本次演出参数，同步 `present: [User]`）。

#### `POST /api/Lives/Start`

- **Handler**：`lives_start`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartLivePayload`）：

```json
// StartLivePayload
{
  "party_id": 1,                         // [0] long — 出战编队 ID（默认 1）
  "live_master_id": 100101,              // [1] long — 谱面 LiveMaster ID
  "audition_master_id": null,            // [2] long? — 试镜关卡 ID（>0 时记为 audition 模式）
  "league_master_id": null,              // [3] long? — 联赛赛季 ID（>0 时记为 league 模式）
  "use_stamina": true,                   // [4] bool — 是否消耗体力（长曲 is_long_version=true 不扣体力）
  "stamina_consumption_ratio": 1,        // [5] int — 体力倍率（>=1）
  "live_setting_master_id": 1,           // [6] long — 演出设定 ID
  "is_auto_play": false,                 // [7] bool — 是否 Auto 演出（Auto 不计入 Rating/HighScore）
  "is_story_event_challenge": false,     // [8] bool — 是否剧情活动挑战关卡
  "concert_stage_master_id": null,       // [9] long? — 演唱会关卡 ID
  "bonus_live_stage_master_id": null,    // [10] long? — 奖励 Live 关卡 ID
  "music_course_detail_master_id": null, // [11] long? — 音乐课程明细 ID
  "music_course_gauge_type": 0,          // [12] MusicCourseGaugeType (0=Normal, 1=Hot)
  "ghost_live_master_id": null,          // [13] long? — 幽灵对战 ID
  "trial_party_event_stage_master_id": null // [14] long? — 试炼活动关卡 ID
}
```

- **响应**：
  - `CommonResponse.result`：`LiveUnit`
  - `present`：`User`

```json
// LiveUnit
{
  "actors": {                                   // [0] Dictionary<int, Actor>? — Key 为站位 position
    "1": {
      "id_": 101,                               // [0] long (u_character_id)
      "character_base_master_id": 101,          // [1] long
      "character_master_id": 110010,            // [2] long
      "awakening_phase": 0,                     // [3] int
      "talent_stage": 0,                        // [4] int
      "position": 1,                            // [5] int
      "sense_level": 1,                         // [6] int
      "base_status": {                          // [7] LiveStatus?
        "concentration": 500,                   // [0] int
        "expression": 500,                      // [1] int
        "vocal": 500,                           // [2] int
        "total_status": 1500                    // [3] int
      },
      "current_status": {                       // [8] LiveStatus?
        "concentration": 500,
        "expression": 500,
        "vocal": 500,
        "total_status": 1500
      },
      "display_awakening_status": false,        // [9] bool
      "secondary_character_base_master_id": null, // [10] long?
      "secondary_sense_level": 0,               // [11] int
      "selection_type": 1                       // [12] CharacterSelectionTypes
    }
  },
  "time_events": {},                            // [1] Dictionary<int, TimingEvent>?
  "possible_senses": [                          // [2] Sense[]?
    {
      "id_": 10100,                             // [0] long
      "actor_id": 101,                          // [1] long
      "cool_time": 20,                          // [3] int (注: keys.json 索引 2 未定义)
      "sense_type": 1,                          // [4] SenseTypes
      "acquirable_lights": [1],                 // [5] SenseLightTypes[]?
      "pre_sense_effect": [],                   // [6] Effect[]?
      "sense_effect": {                         // [7] SenseEffect?
        "score_factor": 100,                    // [0] int
        "principal": 0,                         // [1] int
        "branch_condition": 0,                  // [2] BranchConditionTypes
        "effect_branches": []                   // [3] EffectBranch[]?
      },
      "poster_effect": [],                      // [8] Effect[]?
      "accessory_effect": [],                   // [9] Effect[]?
      "combination_sense_id": [],               // [10] long[]?
      "sense_master_id": 1,                     // [11] long
      "original_actor_id": 101                  // [12] long
    }
  ],
  "start_effects": [],                          // [3] Effect[]?
  "star_act": {                                 // [4] StarAct?
    "score_factor": 300,                        // [0] int
    "actor_id": 101,                            // [1] long
    "branch_condition": 0,                      // [2] BranchConditionTypes
    "effect_branches": []                       // [3] EffectBranch[]?
  },
  "total_status": 3000,                         // [5] int
  "star_act_sense_light_count": 5,              // [6] int
  "max_principal": 0,                           // [7] int
  "is_first_play_olivier": false,               // [8] bool
  "base_score_percentage": 0,                   // [9] int
  "base_score_difficulty_auto_coefficient": 0.95, // [10] double
  "u_active_live_id": 123456789                 // [11] long
}
```

#### `POST /api/Lives/StartBonusLive`

- **Handler**：`lives_start`（同 `/api/Lives/Start`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartLivePayload`）：同 `/api/Lives/Start`（使用 `bonus_live_stage_master_id` [10]）：

```json
// StartLivePayload
{
  "party_id": 1,                         // [0] long
  "live_master_id": 100101,              // [1] long
  "audition_master_id": null,            // [2] long?
  "league_master_id": null,              // [3] long?
  "use_stamina": true,                   // [4] bool
  "stamina_consumption_ratio": 1,        // [5] int
  "live_setting_master_id": 1,           // [6] long
  "is_auto_play": false,                 // [7] bool
  "is_story_event_challenge": false,     // [8] bool
  "concert_stage_master_id": null,       // [9] long?
  "bonus_live_stage_master_id": 1,       // [10] long?
  "music_course_detail_master_id": null, // [11] long?
  "music_course_gauge_type": 0,          // [12] MusicCourseGaugeType
  "ghost_live_master_id": null,          // [13] long?
  "trial_party_event_stage_master_id": null // [14] long?
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: `User`

#### `POST /api/Lives/StartConcert`

- **Handler**：`lives_start`（同 `/api/Lives/Start`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartLivePayload`，使用 `concert_stage_master_id` [9]）：

```json
// StartLivePayload
{
  "party_id": 1,                         // [0] long
  "live_master_id": 100101,              // [1] long
  "audition_master_id": null,            // [2] long?
  "league_master_id": null,              // [3] long?
  "use_stamina": true,                   // [4] bool
  "stamina_consumption_ratio": 1,        // [5] int
  "live_setting_master_id": 1,           // [6] long
  "is_auto_play": false,                 // [7] bool
  "is_story_event_challenge": false,     // [8] bool
  "concert_stage_master_id": 1,          // [9] long?
  "bonus_live_stage_master_id": null,    // [10] long?
  "music_course_detail_master_id": null, // [11] long?
  "music_course_gauge_type": 0,          // [12] MusicCourseGaugeType
  "ghost_live_master_id": null,          // [13] long?
  "trial_party_event_stage_master_id": null // [14] long?
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: `User`

#### `POST /api/Lives/StartGhostLive`

- **Handler**：`lives_start`（同 `/api/Lives/Start`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartLivePayload`，使用 `ghost_live_master_id` [13]）：

```json
// StartLivePayload
{
  "party_id": 1,                         // [0] long
  "live_master_id": 100101,              // [1] long
  "audition_master_id": null,            // [2] long?
  "league_master_id": null,              // [3] long?
  "use_stamina": true,                   // [4] bool
  "stamina_consumption_ratio": 1,        // [5] int
  "live_setting_master_id": 1,           // [6] long
  "is_auto_play": false,                 // [7] bool
  "is_story_event_challenge": false,     // [8] bool
  "concert_stage_master_id": null,       // [9] long?
  "bonus_live_stage_master_id": null,    // [10] long?
  "music_course_detail_master_id": null, // [11] long?
  "music_course_gauge_type": 0,          // [12] MusicCourseGaugeType
  "ghost_live_master_id": 1,             // [13] long?
  "trial_party_event_stage_master_id": null // [14] long?
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: `User`

#### `POST /api/Lives/StartLesson`

- **Handler**：`lives_start_lesson`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartLessonPayload`）：

> 注：handler 另外读取了 `payload.get("party_id")`（缺省 `1`）。

```json
// StartLessonPayload
{
  "character_base_master_id": 101, // [0] int
  "live_master_id": 100101,        // [1] long
  "party_id": 1                    // handler 额外读取（默认 1）
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: 无

#### `POST /api/Lives/StartMultiLive`

- **Handler**：`lives_start_multi`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartMultiLivePayload`）：

```json
// StartMultiLivePayload
{
  "live_master_id": 100101,       // [0] long
  "multi_live_id": 1,             // [1] long
  "use_stamina": true,            // [2] bool
  "stamina_consumption_ratio": 1, // [3] int
  "party_id": 1                   // [4] long?
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: 无

#### `POST /api/Lives/StartMultiRoomLive`

- **Handler**：`lives_start_multi`（同 `/api/Lives/StartMultiLive`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartMultiLivePayload`）：

```json
// StartMultiLivePayload
{
  "live_master_id": 100101,       // [0] long
  "multi_live_id": 1,             // [1] long
  "use_stamina": true,            // [2] bool
  "stamina_consumption_ratio": 1, // [3] int
  "party_id": 1                   // [4] long?
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: 无

#### `POST /api/Lives/StartMusicCourseLive`

- **Handler**：`lives_start_course`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartMusicCourseLivePayload`）：

> 注：`StartMusicCourseLivePayload` 未在 `keys.json` 中定义，`from_wire_model` 回退为 `mp_to_json`。handler 读取 `party_id`（缺省 `1`）。

```json
// StartMusicCourseLivePayload（mp_to_json 回退映射）
{
  "party_id": 1 // long — handler 读取（默认 1）
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: 无

#### `POST /api/Lives/StartTournament`

- **Handler**：`lives_start`（同 `/api/Lives/Start`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartLivePayload`）：

```json
// StartLivePayload
{
  "party_id": 1,                         // [0] long
  "live_master_id": 100101,              // [1] long
  "audition_master_id": null,            // [2] long?
  "league_master_id": null,              // [3] long?
  "use_stamina": true,                   // [4] bool
  "stamina_consumption_ratio": 1,        // [5] int
  "live_setting_master_id": 1,           // [6] long
  "is_auto_play": false,                 // [7] bool
  "is_story_event_challenge": false,     // [8] bool
  "concert_stage_master_id": null,       // [9] long?
  "bonus_live_stage_master_id": null,    // [10] long?
  "music_course_detail_master_id": null, // [11] long?
  "music_course_gauge_type": 0,          // [12] MusicCourseGaugeType
  "ghost_live_master_id": null,          // [13] long?
  "trial_party_event_stage_master_id": null // [14] long?
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: `User`

#### `POST /api/Lives/StartTrialPartyEventStage`

- **Handler**：`lives_start`（同 `/api/Lives/Start`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartLivePayload`，使用 `trial_party_event_stage_master_id` [14]）：

```json
// StartLivePayload
{
  "party_id": 1,                         // [0] long
  "live_master_id": 100101,              // [1] long
  "audition_master_id": null,            // [2] long?
  "league_master_id": null,              // [3] long?
  "use_stamina": true,                   // [4] bool
  "stamina_consumption_ratio": 1,        // [5] int
  "live_setting_master_id": 1,           // [6] long
  "is_auto_play": false,                 // [7] bool
  "is_story_event_challenge": false,     // [8] bool
  "concert_stage_master_id": null,       // [9] long?
  "bonus_live_stage_master_id": null,    // [10] long?
  "music_course_detail_master_id": null, // [11] long?
  "music_course_gauge_type": 0,          // [12] MusicCourseGaugeType
  "ghost_live_master_id": null,          // [13] long?
  "trial_party_event_stage_master_id": 1 // [14] long?
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: `User`

#### `POST /api/Lives/StartTripleCastLive`

- **Handler**：`lives_start`（同 `/api/Lives/Start`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`StartLivePayload`）：

```json
// StartLivePayload
{
  "party_id": 1,                         // [0] long
  "live_master_id": 100101,              // [1] long
  "audition_master_id": null,            // [2] long?
  "league_master_id": null,              // [3] long?
  "use_stamina": true,                   // [4] bool
  "stamina_consumption_ratio": 1,        // [5] int
  "live_setting_master_id": 1,           // [6] long
  "is_auto_play": false,                 // [7] bool
  "is_story_event_challenge": false,     // [8] bool
  "concert_stage_master_id": null,       // [9] long?
  "bonus_live_stage_master_id": null,    // [10] long?
  "music_course_detail_master_id": null, // [11] long?
  "music_course_gauge_type": 0,          // [12] MusicCourseGaugeType
  "ghost_live_master_id": null,          // [13] long?
  "trial_party_event_stage_master_id": null // [14] long?
}
```

- **响应**：`CommonResponse.result`: `LiveUnit`，`present`: `User`

#### `POST /api/Lives/FinishAndValidate`

- **Handler**：`lives_finish`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`FinishLivePayload`）：

```json
// FinishLivePayload
{
  "score": 1250000,                      // [0] long
  "max_combo": 450,                      // [1] int
  "judges": [                            // [2] NoteJudgePayload[]?
    {
      "timing": 0,                       // [0] TimingTypes
      "count": 440                       // [1] int
    }
  ],
  "is_cleared": true,                    // [3] bool
  "base_score_blocks": [                 // [4] BaseScoreBlock[]?
    {
      "hash": 0,                         // [0] long — 服务端 verify_score_blocks 校验哈希链
      "score": 2500,                     // [1] long
      "life": 1000,                      // [2] int
      "note_id": 1,                      // [3] long
      "timing_type": 0,                  // [4] TimingTypes
      "combo": 1                         // [5] int
    }
  ],
  "sense_score_blocks": [                // [5] SenseScoreBlock[]?
    {
      "hash": 0,                         // [0] long
      "score": 50000,                    // [1] long
      "life": 1000,                      // [2] int
      "time_event_second": 30,           // [3] int
      "sense_id": 10100,                 // [4] long
      "combo": 120                       // [5] int
    }
  ],
  "star_act_score_blocks": [             // [6] StarActScoreBlock[]?
    {
      "hash": 0,                         // [0] long
      "score": 120000,                   // [1] long
      "life": 1000,                      // [2] int
      "time_event_second": 60,           // [3] int
      "combo": 250                       // [4] int
    }
  ],
  "multi_live_additional_score_blocks": [], // [7] MultiLiveAdditionalScoreBlock[]?
  "triple_cast_party_scores": [],        // [8] TripleCastPartyScore[]?
  "trial_party_event_stage_result": null // [9] TrialPartyEventStageResult? ({ "principal_gauge_value": int [0] })
}
```

- **响应**：
  - `CommonResponse.result`：`FinishLiveResult`（若分数块校验失败，附带 `Fault("InvalidScoreBlockHash", "")`）
  - `present`：`User`, `Currency`, `Item`（必发），按需附带 `UserProfile`, `Mission`, `AuditionClear`, `Event`, `Inbox`, `Live`, `SpRate`

```json
// FinishLiveResult（keys.json 索引 0, 4, 7, 15 未定义，Wire 数组中为 Nil）
{
  "league_rewards": [],                        // [1] ReceivedThing[]?
  "rate_result": {                             // [2] RateResult?
    "achievement_rate_result": {               // [0] RateUpdateResult?
      "best_ever": 98.5,                       // [0] double
      "this_time": 99.1234                     // [1] double
    },
    "live_rate_result": {                      // [1] RateUpdateResult?
      "best_ever": 12.1,                       // [0] double
      "this_time": 12.45                       // [1] double
    },
    "total_rate_before": 150.0,                // [2] double
    "total_rate_after": 150.35                 // [3] double
  },
  "player_rank_point_result": {                // [3] PlayerRankPointResult?
    "rank_before": 10,                         // [0] int
    "rank_after": 10,                          // [1] int
    "rank_point_before": 500,                  // [2] int
    "rank_point_after": 600,                   // [3] int
    "rank_point_acquired": 100,                // [4] int
    "stamina_before": 100                      // [5] int
  },
  "clear_lamp": 2,                             // [5] ClearLamps (0=None_, 1=Clear, 2=FullCombo, 6=AllPerfect 等)
  "rate_grade": 8,                             // [6] AchievementRateGrades (0=None_ .. 9=SSS)
  "is_high_score": true,                       // [8] bool
  "audition_before_phase": 0,                  // [9] byte
  "audition_after_phase": 0,                   // [10] byte
  "audition_rewards": [],                      // [11] ReceivedThing[]?
  "story_event_rewards": [],                   // [12] ReceivedThing[]?
  "achievement_rate_average": 0.0,             // [13] double
  "audition_master_id": null,                  // [14] long?
  "sp_rate_update_result": {                   // [16] SpRateUpdateResult? (Olivier 难度通关时填充)
    "best_ever": 0,                            // [0] int
    "this_time": 15,                           // [1] int
    "best_ever_total": 100,                    // [2] int
    "this_time_total": 115                     // [3] int
  },
  "tournament_result": null,                   // [17] TournamentResult?
  "celling_max_count": null,                   // [18] int?
  "celling_user_count": null,                  // [19] int?
  "before_clear_lamp": 1,                      // [20] ClearLamps
  "poster_drop_up_percent": 0,                 // [21] int
  "event_result": null,                        // [22] EventResult?
  "live_drop_things": [],                      // [23] LiveDropThing[]?
  "lesson_result": null,                       // [24] LessonResult?
  "league_result": null,                       // [25] LeagueResult?
  "concert_result": null,                      // [26] ConcertResult?
  "bonus_live_result": null,                   // [27] BonusLiveResult?
  "ghost_live_result": null,                   // [28] GhostLiveResult?
  "trial_party_event_result": null,            // [29] TrialPartyEventResult?
  "accessory_auto_sell_convert_things": []     // [30] AccessoryAutoSellConvertThing[]?
}
```

#### `POST /api/Lives/FinishAnotherNotationLive`

- **Handler**：`lives_finish`（同 `/api/Lives/FinishAndValidate`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`FinishLivePayload`）：

```json
// FinishLivePayload
{
  "score": 1250000,                      // [0] long
  "max_combo": 450,                      // [1] int
  "judges": [                            // [2] NoteJudgePayload[]?
    { "timing": 0, "count": 440 }
  ],
  "is_cleared": true,                    // [3] bool
  "base_score_blocks": [                 // [4] BaseScoreBlock[]?
    { "hash": 0, "score": 2500, "life": 1000, "note_id": 1, "timing_type": 0, "combo": 1 }
  ],
  "sense_score_blocks": [],              // [5] SenseScoreBlock[]?
  "star_act_score_blocks": [],           // [6] StarActScoreBlock[]?
  "multi_live_additional_score_blocks": [], // [7] MultiLiveAdditionalScoreBlock[]?
  "triple_cast_party_scores": [],        // [8] TripleCastPartyScore[]?
  "trial_party_event_stage_result": null // [9] TrialPartyEventStageResult?
}
```

- **响应**：同 `/api/Lives/FinishAndValidate`（`FinishLiveResult`，`present`: `User`, `Currency`, `Item`, `Live`, `SpRate` 等）

#### `POST /api/Lives/Retire`

- **Handler**：`lives_retire`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`（清除 `active_live` KV）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: true`）
  - `present`：无

#### `POST /api/Lives/Music/EditBookmark`

- **Handler**：`lives_edit_bookmark`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`EditBookmarkPayload`）：

> 注：handler 除 `bookmark_flag` 外，亦兼容 `music_bookmark_flag` 与布尔字段 `is_bookmark`（`true→1, false→0`）。

```json
// EditBookmarkPayload
{
  "music_master_id": 1001, // [0] long
  "bookmark_flag": 1       // [1] MusicBookmarkFlags (0=None_, 1=Bookmark1, 2=Bookmark2, 4=Bookmark3；handler 亦兼容 music_bookmark_flag)
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`MusicBookmark`

#### `POST /api/Lives/CalculateTimingEvents`

- **Handler**：`lives_calc_timing`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`CalculateTimeEventPayload`）：

```json
// CalculateTimeEventPayload
{
  "music_master_id": 1001,          // [0] long
  "sense_notation_master_id": null, // [1] long?
  "party_id": 1,                    // [2] long
  "vocal_version": 0,               // [3] int
  "is_story_event_challenge": false // [4] bool
}
```

- **响应**：
  - `CommonResponse.result`：`LiveTimeEvent`
  - `present`：无

```json
// LiveTimeEvent
{
  "timings": [],   // [0] SenseTimingEvent[]?
  "cool_times": [] // [1] SenseCoolTime[]?
}
```

#### `POST /api/Lives/CalculateLessonTimingEvents`

- **Handler**：`lives_calc_lesson_timing`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`CalculateLessonTimeEventPayload`）：

```json
// CalculateLessonTimeEventPayload
{
  "music_master_id": 1001,         // [0] long
  "character_base_master_id": 101  // [1] long
}
```

- **响应**：
  - `CommonResponse.result`：`LiveTimeEvent`（`{ "timings": [], "cool_times": [] }`）
  - `present`：无

#### `POST /api/Lives/CalculateLessonTimeEvents`

- **Handler**：`lives_calc_lesson_timing`（`/api/Lives/CalculateLessonTimingEvents` 别名）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`CalculateLessonTimeEventPayload`）：

```json
// CalculateLessonTimeEventPayload
{
  "music_master_id": 1001,         // [0] long
  "character_base_master_id": 101  // [1] long
}
```

- **响应**：
  - `CommonResponse.result`：`LiveTimeEvent`
  - `present`：无

#### `POST /api/Lives/UpdateClearLamps/:multi_live_id`

- **Handler**：`lives_update_clear_lamp`
- **鉴权**：可选 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `multi_live_id`: `i64` — 对应 `Live.liveMasterId`
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`UpdateClearLampResult`
  - `present`：无

```json
// UpdateClearLampResult
{
  "clear_lamp": 1 // [0] ClearLamps (0=None_, 1=Clear, 2=FullCombo, 6=AllPerfect 等)
}
```

#### `POST /api/Lives/ReceiveTeamChallengeRewards`

- **Handler**：`lives_receive_team_challenge`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`（发放 1000 Coin 与 2 个 `item_master_id=10001` 道具）
  - `present`：`Currency`, `Item`

```json
// ReceivedThing[]
[
  {
    "type": 12,          // [0] ThingTypes (12=Coin)
    "id_": 0,            // [1] long?
    "quantity": 1000,    // [2] int
    "original_type": null, // [3] ThingTypes?
    "original_id": null,   // [4] long?
    "after_phase": null,   // [5] int?
    "sent_inbox": false    // [6] bool
  }
]
```

#### `POST /api/Lives/MatchingGhostLive`

- **Handler**：`lives_matching_ghost`
- **鉴权**：可选 `Authorization: Bearer <game_jwt>`（未鉴权默认 `uid=1`）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`MatchingGhostLiveResult`
  - `present`：无

```json
// MatchingGhostLiveResult
{
  "ghost_live_master_id": 1,               // [0] long
  "ghost_user_profile": {                  // [1] UserProfileDetail?
    "user_id": "1234567890",               // [0] string?
    "user_name": "Ghost Actor",            // [1] string?
    "trophy_master_id1": null,             // [2] long?
    "trophy_master_id2": null,             // [3] long?
    "trophy_master_id3": null,             // [4] long?
    "main_m_character_id": 110010,         // [5] long
    "main_character_level": 1,             // [6] int
    "character_display_awakening_status": false, // [7] bool
    "icon_frame_master_id": 0,             // [8] long
    "name_color_master_id": 1,             // [9] long
    "name_base_color_master_id": 1,        // [10] long
    "nameplate_master_id": null,           // [11] long?
    "nameplate_detail_master_id": null     // [12] long?
  },
  "ghost_live_info": {                     // [2] GhostLiveInfo?
    "leader_position": 1,                  // [0] int
    "party_slot": []                       // [1] PartySlotDetail[]?
  }
}
```

#### `POST /api/Lives/SelectMusicCourseRandomMusic`

- **Handler**：`lives_select_course_random`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`SelectMusicCourseRandomMusicPayload`）：

```json
// SelectMusicCourseRandomMusicPayload
{
  "music_course_master_id": 1, // [0] long
  "music_course_gauge_type": 0 // [1] MusicCourseGaugeType (0=Normal, 1=Hot)
}
```

- **响应**：
  - `CommonResponse.result`：`MusicCourseRandomSelectResult`
  - `present`：无

```json
// MusicCourseRandomSelectResult
{
  "details": [                     // [0] MusicCourseRandomSelectResultDetail[]?
    {
      "set_list_number": 1,        // [0] int
      "live_master_id": 100101     // [1] long
    }
  ]
}
```

#### `POST /api/Lives/GetCourseTopRanking/:course_id`

- **Handler**：`lives_course_ranking`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `course_id`: `i64` — 音乐课程 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`[]`（空数组）
  - `present`：无

#### `POST /api/Lives/GetCourseNearRanking/:course_id`

- **Handler**：`lives_course_ranking`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `course_id`: `i64` — 音乐课程 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：`CommonResponse.result`: `[]`，`present`: 无

#### `POST /api/Lives/GetCourseFriendRanking/:course_id`

- **Handler**：`lives_course_ranking`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `course_id`: `i64` — 音乐课程 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：`CommonResponse.result`: `[]`，`present`: 无

#### `POST /api/Lives/GetCourseCircleRanking/:course_id`

- **Handler**：`lives_course_ranking`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `course_id`: `i64` — 音乐课程 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：`CommonResponse.result`: `[]`，`present`: 无

#### `GET /api/Lives/GetMultiLiveInformation/:multi_live_id`

- **Handler**：`lives_multi_info`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `multi_live_id`: `i64` — 多人 Live ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`MultiLiveInformation`
  - `present`：无

```json
// MultiLiveInformation
{
  "scores": null // [0] dict?
}
```

---

### 2.2 稽古 Lesson（6 路由）

#### `POST /api/Lessons/`

- **Handler**：`lessons_root_stub`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: true`）
  - `present`：无

#### `POST /api/Lessons/:base_id/CreateParty`

- **Handler**：`lessons_create_party`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `base_id`: `i64` — 角色基础 ID（`CharacterBaseMasterId`）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`CharacterLesson`

#### `POST /api/Lessons/:base_id/SetParty`

- **Handler**：`lessons_set_party`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `base_id`: `i64` — 角色基础 ID
- **Query 参数**：无
- **请求体**（`SetLessonPartyPayload`）：

```json
// SetLessonPartyPayload
{
  "slots": [                  // [0] SetLessonPartySlotPayload[]?
    {
      "order": 1,             // [0] int
      "character_id": 101     // [1] long (u_character_id)
    }
  ]
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`CharacterLesson`

#### `POST /api/Lessons/:base_id/SetPartyLeader/:pos`

- **Handler**：`lessons_set_party_leader`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `base_id`: `i64` — 角色基础 ID
  - `pos`: `i64` — 队长站位
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`CharacterLesson`

#### `POST /api/Lessons/:base_id/Start/:live_id`

- **Handler**：`lessons_start`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`（未鉴权仍返回 `true` 但不写入 `active_lesson`）
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `base_id`: `i64` — 角色基础 ID
  - `live_id`: `i64` — LiveMaster ID
- **Query 参数**：无
- **请求体**（`StartLessonPayload`）：

```json
// StartLessonPayload
{
  "character_base_master_id": 101, // [0] int
  "live_master_id": 100101         // [1] long
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: true`）
  - `present`：无

#### `POST /api/Lessons/Finish`

- **Handler**：`lessons_finish`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`FinishLessonPayload`）：

```json
// FinishLessonPayload
{
  "score": 500000,   // [0] long
  "max_combo": 200,  // [1] int
  "judges": [        // [2] NoteJudgePayload[]?
    {
      "timing": 0,   // [0] TimingTypes
      "count": 200   // [1] int
    }
  ]
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`CharacterLesson`, `CharacterBase`, `User`, `DailyLimit`

---

### 2.3 编队 Party 与 Triple Cast 编队（12 路由）

#### `POST /api/Parties/:party_id/ChangeName`

- **Handler**：`party_change_name`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `party_id`: `i64` — 编队 ID
- **Query 参数**：无
- **请求体**（`ChangeNamePayload`）：

> 注：经 `check_sensitive_text` 敏感词检查，命中时返回 `is_success: false` 与原 `Party`。

```json
// ChangeNamePayload
{
  "name": "主力队伍" // [0] string?
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Party`（按 `party_id` 同步）

#### `POST /api/Parties/:src/CopyTo/:dest`

- **Handler**：`party_copy`
- **鉴权**：可选 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `src`: `i64` — 源编队 ID
  - `dest`: `i64` — 目标编队 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Party`, `PartySlot`

#### `POST /api/Parties/:party_id/EditParty`

- **Handler**：`party_edit`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `party_id`: `i64` — 编队 ID
- **Query 参数**：无
- **请求体**（`EditPartyPayload`）：

> 注：handler 读取 `party_slots`（兼容别名 `slots`）与 `leader_position`。

```json
// EditPartyPayload
{
  "party_slots": [                    // [0] EditPartySlotPayload[]?
    {
      "u_party_slot_id": 1,           // [0] long
      "u_character_id": 101,          // [1] long
      "u_accessory_id": null,         // [2] long?
      "u_poster_id": 201,             // [3] long?
      "bonus_ability_enable_flags": 31 // [4] BonusAbilityEnableFlags (0=None_, 1=First, 2=Second, 4=Third, 8=Fourth, 16=Fifth, 31=All)
    }
  ],
  "sense_notation_master_id": null,   // [1] long?
  "music_master_id": null,            // [2] long?
  "vocal_version": null,              // [3] int?
  "is_high_score_challenge": false,   // [4] bool
  "leader_position": 1                // [5] int?
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Party`（按 `party_id`）, `PartySlot`

#### `POST /api/Parties/:party_id/EditPartyWithRecommended`

- **Handler**：`party_edit`（同 `/api/Parties/:party_id/EditParty`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `party_id`: `i64` — 编队 ID
- **Query 参数**：无
- **请求体**（`EditPartyPayload`）：

```json
// EditPartyPayload
{
  "party_slots": [                    // [0] EditPartySlotPayload[]?
    {
      "u_party_slot_id": 1,           // [0] long
      "u_character_id": 101,          // [1] long
      "u_accessory_id": null,         // [2] long?
      "u_poster_id": 201,             // [3] long?
      "bonus_ability_enable_flags": 31 // [4] BonusAbilityEnableFlags
    }
  ],
  "sense_notation_master_id": null,   // [1] long?
  "music_master_id": null,            // [2] long?
  "vocal_version": null,              // [3] int?
  "is_high_score_challenge": false,   // [4] bool
  "leader_position": 1                // [5] int?
}
```

- **响应**：`CommonResponse.result`: `BooleanResult`，`present`: `Party`, `PartySlot`

#### `POST /api/Parties/:party_id/EditPosition`

- **Handler**：`party_edit_position`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `party_id`: `i64` — 编队 ID
- **Query 参数**：无
- **请求体**（`EditPositionPayload`）：

```json
// EditPositionPayload
{
  "slots": [                   // [0] EditPositionSlotPayload[]?
    {
      "u_party_slot_id": 1,    // [0] long
      "position": 1            // [1] int
    }
  ]
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Party`（按 `party_id`）, `PartySlot`

#### `POST /api/Parties/:party_id/SetLeader/:pos`

- **Handler**：`party_set_leader`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `party_id`: `i64` — 编队 ID
  - `pos`: `i64` — 队长站位
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Party`（按 `party_id`）

#### `POST /api/Parties/:party_id/SetMultiParty`

- **Handler**：`party_set_multi`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `party_id`: `i64` — 设为多人 Live 专用编队的 Party ID（写入 `UserPreference.multiPartyId`）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`UserPreference`

#### `POST /api/Parties/ChangeTripleCastPartyName`

- **Handler**：`party_tc_change_name`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`TripleCastQuery`）：
  - `partyOrder`: `Option<i64>` — 编队序号（默认 `1`）
  - `newName`: `Option<String>` — 新编队名称（经敏感词校验）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`TripleCastParty`

#### `POST /api/Parties/EditTripleCastBasic`

- **Handler**：`party_tc_edit_basic`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`TripleCastQuery`）：
  - `tripleCastGroupOrder`: `Option<i64>` — 组序号 `1`/`2`/`3`（对应 `partyOrder1`/`2`/`3`）
  - `partyOrder`: `Option<i64>` — 绑定的编队序号（默认 `1`）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`TripleCastBasic`

#### `POST /api/Parties/EditTripleCastParty`

- **Handler**：`party_tc_edit_party`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`TripleCastQuery`）：
  - `partyOrder`: `Option<i64>` — Triple Cast 编队序号（默认 `1`）
- **请求体**（`EditPartyPayload`）：

```json
// EditPartyPayload
{
  "party_slots": [                    // [0] EditPartySlotPayload[]?
    {
      "u_party_slot_id": 11,          // [0] long
      "u_character_id": 101,          // [1] long
      "u_accessory_id": null,         // [2] long?
      "u_poster_id": 201,             // [3] long?
      "bonus_ability_enable_flags": 31 // [4] BonusAbilityEnableFlags
    }
  ],
  "sense_notation_master_id": null,   // [1] long?
  "music_master_id": null,            // [2] long?
  "vocal_version": null,              // [3] int?
  "is_high_score_challenge": false,   // [4] bool
  "leader_position": 1                // [5] int?
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`TripleCastParty`, `TripleCastPartySlot`

#### `POST /api/Parties/EditTripleCastPartySlotPosition`

- **Handler**：`party_tc_edit_position`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`TripleCastQuery`）：解析但未使用
- **请求体**（`EditPositionPayload`）：

```json
// EditPositionPayload
{
  "slots": [                   // [0] EditPositionSlotPayload[]?
    {
      "u_party_slot_id": 11,   // [0] long
      "position": 2            // [1] int
    }
  ]
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`TripleCastPartySlot`

#### `POST /api/Parties/SetTripleCastPartyLeaderPosition`

- **Handler**：`party_tc_set_leader`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`TripleCastQuery`）：
  - `partyOrder`: `Option<i64>` — Triple Cast 编队序号（默认 `1`）
  - `leaderPosition`: `Option<i64>` — 队长站位（默认 `1`）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`TripleCastParty`

---

### 2.4 角色养成与关联（14 路由）

#### `POST /api/Characters/:char_id/AddExperience`

- **Handler**：`char_add_exp`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `char_id`: `i64` — 用户角色实例 ID（`u_character_id`）
- **Query 参数**：无
- **请求体**（`UseExperienceItemsPayload`）：

> 注：`keys.json` 中 `UseExperienceItemsPayload` 定义为 `[0] item_master_id: long`, `[1] quantity: int`；handler 实际从解码结果中读取 `payload.get("items")` 数组（每项含 `item_master_id` 与 `quantity`）。

```json
// UseExperienceItemsPayload（keys.json 字段与 handler 读取的 items 数组）
{
  "item_master_id": 10001, // [0] long (keys.json 单项字段)
  "quantity": 5,           // [1] int  (keys.json 单项字段)
  "items": [               // handler 实际遍历字段
    {
      "item_master_id": 10001,
      "quantity": 5
    }
  ]
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按 `char_id`）, `Item`

#### `POST /api/Characters/BulkLevelUp`

- **Handler**：`char_bulk_level_up`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`BulkLevelUpPayload[]`）：

> 注：handler 通过 `unpack_request` 解出数组后逐项调用 `from_wire_model("BulkLevelUpPayload", &entry, ...)`。`keys.json` 中 `BulkLevelUpPayload` 的位置键为 `[0] character_id: long`, `[1] order: int`，而 handler 读取了 `u_character_id` 与 `level_to`。

```json
// BulkLevelUpPayload[]
[
  {
    "character_id": 101,   // [0] long (keys.json)
    "order": 1,            // [1] int  (keys.json)
    "u_character_id": 101, // handler 实际读取的角色 ID
    "level_to": 50         // handler 实际读取的目标等级
  }
]
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按更新的 IDs）, `Item`

#### `POST /api/Characters/:char_id/Awaken`

- **Handler**：`char_awaken`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `char_id`: `i64` — 用户角色实例 ID（觉醒阶段 +1，上限 `2`）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按 `char_id`）

#### `POST /api/Characters/:char_id/BloomTalent/:stage_to`

- **Handler**：`char_bloom`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `char_id`: `i64` — 用户角色实例 ID
  - `stage_to`: `i64` — 目标才能开花阶段
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按 `char_id`）

#### `POST /api/Characters/:char_id/EnhanceSenseLevel/:level_to`

- **Handler**：`char_sense_up`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `char_id`: `i64` — 用户角色实例 ID
  - `level_to`: `i64` — 目标 Sense 等级
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按 `char_id`）

#### `POST /api/Characters/:char_master_id/ReleaseSideStory`

- **Handler**：`char_release_side_story`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `char_master_id`: `i64` — 角色 `CharacterMasterId`（`releasedEpisodeOrder` +1，上限 `2`）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按匹配实例 ID）

#### `POST /api/Characters/:char_id/SwitchCharacterDisplayAwakeningStatusAsync`

- **Handler**：`char_switch_awakening`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `char_id`: `i64` — 用户角色实例 ID（切换 `displayAwakeningStatus` 布尔值）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按 `char_id`）

#### `POST /api/Characters/SetFavorite`

- **Handler**：`char_set_favorite`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`CharacterFavoritePayload`）：

> 注：`keys.json` 中字段名为 `character_id` 与 `set_favorite`；handler 实际读取 `u_character_id` 与 `is_favorite`。

```json
// CharacterFavoritePayload
{
  "character_id": 101,   // [0] long (keys.json)
  "set_favorite": true,  // [1] bool (keys.json)
  "u_character_id": 101, // handler 读取字段
  "is_favorite": true    // handler 读取字段
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按 `u_character_id`）

#### `POST /api/Characters/Portal/SetCharacter`

- **Handler**：`char_set_portal`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`ActorPortalCharacterPayload`）：

> 注：`keys.json` 定义 `[0] character_base_id`, `[1] character_id`, `[2] is_awakening`；handler 读取 `u_character_id` 写入 `UserProfile.mainUCharacterId`。

```json
// ActorPortalCharacterPayload
{
  "character_base_id": 101, // [0] long
  "character_id": 101,      // [1] long
  "is_awakening": false,    // [2] bool
  "u_character_id": 101     // handler 读取字段
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`UserProfile`

#### `POST /api/Characters/:char_id/UpdateSelectionType`

- **Handler**：`char_update_sel`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `char_id`: `i64` — 用户角色实例 ID
- **Query 参数**（`CharSelQuery`）：
  - `selectionType`: `Option<i64>` — 选择类型（默认 `1`）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`（按 `char_id`）

#### `POST /api/Characters/UpdateSelectionType`

- **Handler**：`char_update_sel_body`（存根实现）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: true`）
  - `present`：无

#### `POST /api/Characters/LinkCharacter`

- **Handler**：`char_link`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`LinkCharQuery`）：
  - `mCharacterBaseId`: `Option<i64>` — 主角色基础 ID（默认 `1`）
  - `linkedMCharacterBaseId`: `Option<i64>` — 关联角色基础 ID（默认 `0`）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`[]`（空数组）
  - `present`：`LinkCharacter`

#### `POST /api/Characters/ReceiveLinkCharacterReward`

- **Handler**：`char_link_reward`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`LinkCharQuery`）：
  - `mCharacterBaseId`: `Option<i64>` — 角色基础 ID（默认 `1`）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`（发放 50 星石，`thing_type=13`）
  - `present`：`LinkCharacter`, `Currency`

#### `POST /api/CharacterBases/:base_id/SetCostume/:costume_id`

- **Handler**：`char_set_costume`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `base_id`: `i64` — `CharacterBaseMasterId`
  - `costume_id`: `i64` — `CostumeMasterId`
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`CharacterBase`（按匹配的实例 ID）

---

### 2.5 饰品（6 路由）

#### `POST /api/Accessories/:acc_id/LevelUp/:level_to`

- **Handler**：`acc_level_up`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `acc_id`: `i64` — 饰品实例 ID
  - `level_to`: `i64` — 目标等级（固定扣 100 Coin）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Accessory`（按 `acc_id`）, `Currency`

#### `POST /api/Accessories/:acc_id/SwitchLock`

- **Handler**：`acc_switch_lock`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `acc_id`: `i64` — 饰品实例 ID（切换 `isLocked`）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Accessory`（按 `acc_id`）

#### `POST /api/Accessories/Sell`

- **Handler**：`acc_sell`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`SellAccessoryPayload`）：

```json
// SellAccessoryPayload
{
  "u_accessory_ids": [1, 2, 3] // [0] long[]? — 未锁定的饰品每个返还 500 Coin
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Currency`, `User`

#### `POST /api/Accessories/SetFavorite`

- **Handler**：`acc_set_favorite`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`AccessoryFavoritePayload`）：

```json
// AccessoryFavoritePayload
{
  "accessory_id": 1,   // [0] long
  "set_favorite": true // [1] bool
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Accessory`（按 `accessory_id`）

#### `POST /api/Accessories/IncreaseAcquirableAccessoryLimit`

- **Handler**：`acc_increase_limit`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`AccQuery`）：
  - `toPhase`: `Option<i64>` — 目标扩展阶段（默认 `1`，每阶段 +50 上限，扣 50 星石）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Limit`, `Currency`

#### `POST /api/Accessories/SetAccessoryAutoSell`

- **Handler**：`acc_set_auto_sell`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`AccQuery`）：
  - `rarityFlag`: `Option<i64>` — `PossessionRarityFlag` 位掩码（`0=None_, 2=R, 4=SR, 8=SSR`）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`AccessoryAutoSell`

---

### 2.6 海报（5 路由）

#### `POST /api/Posters/:poster_id/LevelUp/:level_to`

- **Handler**：`poster_level_up`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `poster_id`: `i64` — 海报实例 ID
  - `level_to`: `i64` — 目标等级
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Poster`（按 `poster_id`）

#### `POST /api/Posters/:poster_id/Breakthrough/:phase_to`

- **Handler**：`poster_breakthrough`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `poster_id`: `i64` — 海报实例 ID
  - `phase_to`: `i64` — 目标限界突破阶段
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Poster`（按 `poster_id`）

#### `POST /api/Posters/:poster_id/UpdateReleasedPosterStory/:ep_type`

- **Handler**：`poster_release_story`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `poster_id`: `i64` — 海报实例 ID
  - `ep_type`: `i64` — 已解锁的海报剧情类型标记
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Poster`（按 `poster_id`）

#### `POST /api/Posters/ChangePosterAlternativeImage`

- **Handler**：`poster_alt_image`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`PosterAlternativeImagePayload`）：

```json
// PosterAlternativeImagePayload
{
  "poster_id": 201, // [0] long
  "pattern": 1      // [1] int — 非 0 时置 useAlternativeImage=true，0 为 false
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Poster`（按 `poster_id`）

#### `POST /api/Posters/SetFavorite`

- **Handler**：`poster_favorite`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`PosterFavoritePayload`）：

```json
// PosterFavoritePayload
{
  "poster_id": 201,   // [0] long
  "set_favorite": true // [1] bool
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Poster`（按 `poster_id`）

---

## 3. 抽卡、商店、剧情、任务、礼物箱与道具（`progression_routes.rs`，51 路由）

### 3.1 抽卡 Gacha（11 路由）

#### `GET /api/Gachas`

- **Handler**：`gachas_available`
- **鉴权**：可选 `Authorization: Bearer <game_jwt>`（携带时按用户已抽次数计算 `roll_left`）
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`GachaInfoResult[]`（当前时间窗口内开放的卡池列表）
  - `present`：无

```json
// GachaInfoResult（数组元素）
{
  "id_": 1,                          // [0] long — gacha_master_id
  "roll_limits": [                   // [1] GachaRollLimit[]?
    {
      "gacha_detail_master_id": 101, // [0] long
      "roll_left": 10                // [1] int
    }
  ],
  "normal_emission_flags": 7,        // [2] GachaEmissionFlags (位掩码: 1=Rare2, 2=Rare3, 4=Rare4；固定 7)
  "fixed_emission_flags": 6          // [3] GachaEmissionFlags (固定 6 = Rare3 | Rare4)
}
```

#### `POST /api/Gachas/Roll/:detail_id`

- **Handler**：`gachas_roll`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `detail_id`: `i64` — `GachaDetailMaster` ID（决定抽卡次数 `prize_count`/`roll_count` 与消耗券/星石）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`GachaRollResult`（重复角色自动转换为 10 个对应碎片，且 `original_type=2`, `original_id=<characterMasterId>`）
  - `present`：`Character`, `CharacterBase`, `Poster`, `Item`, `Currency`, `User`

```json
// GachaRollResult
{
  "m_gacha_master_id": 1,                      // [0] long
  "received_things": [                         // [1] GachaThingResult[]?
    {
      "received_things": [                     // [0] ReceivedThing[]?
        {
          "type": 2,                           // [0] ThingTypes (2=Character, 3=Poster, 1=Item)
          "id_": 110010,                       // [1] long?
          "quantity": 1,                       // [2] int
          "original_type": null,               // [3] ThingTypes? (重复角色转为碎片时为 2)
          "original_id": null,                 // [4] long? (重复角色转为碎片时为原角色 ID)
          "after_phase": null,                 // [5] int?
          "sent_inbox": false                  // [6] bool
        }
      ],
      "additional_received_things": [],        // [1] ReceivedThing[]?
      "movie_costume_master_id": 0             // [2] long?
    }
  ],
  "received_bonus_things": [],                 // [2] ReceivedThing[]?
  "received_detail_bonus_things": [],          // [3] ReceivedThing[]?
  "received_roll_bonus_things": []             // [4] ReceivedThing[]?
}
```

#### `POST /api/Gachas/ReRoll`

- **Handler**：`gachas_reroll`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`GachaQuery`）：
  - `gachaDetailMasterId`: `Option<i64>` — 卡池明细 ID（默认 `1`）
- **请求体**：无请求体（重抽结果暂存于 `reroll_results_json`，尚未发放到背包）
- **响应**：
  - `CommonResponse.result`：`GachaRollResult`
  - `present`：无

#### `POST /api/Gachas/ReRollGacha`

- **Handler**：`gachas_reroll`（`/api/Gachas/ReRoll` 别名）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`GachaQuery`）：
  - `gachaDetailMasterId`: `Option<i64>` — 卡池明细 ID（默认 `1`）
- **请求体**：无请求体
- **响应**：`CommonResponse.result`: `GachaRollResult`，`present`: 无

#### `POST /api/Gachas/GetReRollGachaResults`

- **Handler**：`gachas_reroll_results`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`GachaQuery`）：
  - `gachaDetailMasterId`: `Option<i64>` — 卡池明细 ID（默认 `1`）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`GachaRollResult`（读取上次重抽暂存结果）
  - `present`：无

#### `POST /api/Gachas/DecideReRollGacha`

- **Handler**：`gachas_decide_reroll`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`GachaQuery`）：
  - `gachaDetailMasterId`: `Option<i64>` — 卡池明细 ID（默认 `1`）
- **请求体**：无请求体（确认领取暂存结果并写入抽卡历史）
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Character`, `CharacterBase`, `Poster`, `GachaReRoll`

#### `POST /api/Gachas/GetGachaHistories`

- **Handler**：`gachas_histories`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`（未鉴权返回空数组）
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`GachaQuery`）：
  - `cardType`: `Option<i64>` — 过滤卡片类型（`1=Character`, `2=Poster`；不传返回全部，最多 100 条）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`GachaHistoryResult[]`
  - `present`：无

```json
// GachaHistoryResult（数组元素）
{
  "master_id": 110010,                     // [0] long — 抽到的角色/海报 Master ID
  "created_at": "2026-01-01T00:00:00+00:00" // [1] DateTime
}
```

#### `GET /api/Gachas/CharacterLineup/:gacha_id`

- **Handler**：`gachas_char_lineup`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `gacha_id`: `i64` — 卡池 `GachaMaster` ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`CharacterLineupResult`
  - `present`：无

```json
// CharacterLineupResult
{
  "normal_probabilities": [             // [0] CharacterRarityProbability[]?
    { "rarity": 4, "probability": 3.0 }, // [0] CharacterRarities, [1] double
    { "rarity": 3, "probability": 12.0 },
    { "rarity": 2, "probability": 85.0 }
  ],
  "fixed_probabilities": [              // [1] CharacterRarityProbability[]?
    { "rarity": 4, "probability": 3.0 },
    { "rarity": 3, "probability": 97.0 }
  ],
  "normal_lineup_items": [              // [2] GachaLineupItemProbability[]?
    {
      "id_": 110010,                    // [0] long
      "probability": 0.5                // [2] double (注: keys.json 索引 1 未定义)
    }
  ],
  "fixed_lineup_items": [               // [3] GachaLineupItemProbability[]?
    {
      "id_": 110010,                    // [0] long
      "probability": 1.0                // [2] double
    }
  ]
}
```

#### `GET /api/Gachas/PosterLineup/:gacha_id`

- **Handler**：`gachas_poster_lineup`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `gacha_id`: `i64` — 卡池 `GachaMaster` ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`PosterLineupResult`
  - `present`：无

```json
// PosterLineupResult
{
  "normal_probabilities": [             // [0] PosterRarityProbability[]? (PossessionRarities: 1=R, 2=SR, 3=SSR)
    { "rarity": 3, "probability": 3.0 }, // [0] PossessionRarities, [1] double
    { "rarity": 2, "probability": 12.0 },
    { "rarity": 1, "probability": 85.0 }
  ],
  "fixed_probabilities": [              // [1] PosterRarityProbability[]?
    { "rarity": 3, "probability": 3.0 },
    { "rarity": 2, "probability": 97.0 }
  ],
  "normal_lineup_items": [              // [2] GachaLineupItemProbability[]?
    { "id_": 200101, "probability": 0.5 }
  ],
  "fixed_lineup_items": [               // [3] GachaLineupItemProbability[]?
    { "id_": 200101, "probability": 1.0 }
  ]
}
```

#### `GET /api/Gachas/:gacha_id/SelectedThings`

- **Handler**：`gachas_selected_things`
- **鉴权**：可选 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `gacha_id`: `i64` — 卡池 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`GachaSelectedThingsResult`
  - `present`：无

```json
// GachaSelectedThingsResult
{
  "selected_gacha_thing_ids": [110010, 110020] // [0] long[]?
}
```

#### `POST /api/Gachas/:gacha_id/SetSelectedThings`

- **Handler**：`gachas_set_selected_things`
- **鉴权**：可选 `Authorization: Bearer <game_jwt>`（携带时保存至数据库与 `GachaSelectedThing`）
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `gacha_id`: `i64` — 卡池 ID
- **Query 参数**：无
- **请求体**（`SetSelectedThingsPayload`）：

```json
// SetSelectedThingsPayload
{
  "gacha_thing_ids": [110010, 110020] // [0] long[]?
}
```

- **响应**：
  - `CommonResponse.result`：`GachaSelectedThingsResult`
  - `present`：无

---

### 3.2 商店与集市 Shop / Market（12 路由）

#### `POST /api/Shops/ExchangeMusic/:music_id`

- **Handler**：`shops_exchange_music`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `music_id`: `i64` — 乐曲 `MusicMaster` ID（扣除 1 个 `item_master_id=130001` 曲目券）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing`（`type=14`, `id_=music_id`, `quantity=1`；未鉴权返回 `BooleanResult(false)`）
  - `present`：`Music`, `Item`

#### `POST /api/Shops/ExchangeMusicScore/:live_id`

- **Handler**：`shops_exchange_music_score`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `live_id`: `i64` — 谱面 `LiveMaster` ID（解锁对应乐曲的 `olivierReleaseStatus = 3`）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Music`

#### `POST /api/Shops/ExchangeShopThing/:thing_id/:qty`

- **Handler**：`shops_exchange_thing`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `thing_id`: `i64` — `ExchangeShopThingMaster` ID
  - `qty`: `i64` — 兑换数量（最小 `1`）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`Item` 及本次新增/更新的资源类型（如 `Character`, `Poster`, `Currency` 等）

#### `POST /api/Shops/ExchangeShopThings`

- **Handler**：`shops_exchange_things`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`ExchangeShopThingPayload[]`，通过 `unpack_request` 解出数组后逐项以 `from_wire_model("ExchangeShopThingPayload", ...)` 解码）：

```json
// ExchangeShopThingPayload[]
[
  {
    "m_exchange_shop_thing_id": 1001, // [0] long
    "quantity": 2                     // [1] int
  }
]
```

- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`Item` 及更新的资源类型

#### `POST /api/Shops/ExchangePermanentMarketThing/:id`

- **Handler**：`shops_exchange_perm`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `id`: `i64` — `PermanentMarketThingMaster` ID
- **Query 参数**（`PermMarketQuery`）：
  - `permanentMarketThingMasterId`: `Option<i64>` — 覆盖 Path `id`
  - `quantity`: `Option<i64>` — 兑换数量（默认 `1`）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`PermanentMarketThing`, `Currency`, `Item` 及获得物对应类型

#### `POST /api/Shops/ExchangeMarketThing/:num`

- **Handler**：`shops_exchange_market`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `num`: `i64` — 每日集市槽位号 `frame_number`（1–6）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`Currency`, `Item` 及获得物对应类型

#### `POST /api/Shops/ExchangeMarketThings`

- **Handler**：`shops_exchange_market_multi`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`long[]`，通过 `unpack_request` 解出槽位编号数组）：

```json
// 槽位编号数组 (long[])
[1, 2, 3]
```

- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`Currency`, `Item` 及获得物对应类型

#### `POST /api/Shops/GetOrRefreshMarket`

- **Handler**：`shops_get_market`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`MarketResult`（若跨 04:00 JST 日切或为空，自动刷新 6 个槽位）
  - `present`：`Market`

```json
// MarketResult
{
  "things": [                         // [0] MarketThing[]?
    {
      "frame_number": 1,              // [0] long
      "market_frame_thing_master_id": 10, // [1] long (注: keys.json 索引 2, 3 未定义)
      "has_purchased": false,         // [4] bool
      "discount_percent": 0           // [5] int?
    }
  ],
  "required_jewel_for_refresh": 50    // [1] int?
}
```

#### `POST /api/Shops/RefreshMarketWithJewel`

- **Handler**：`shops_refresh_market`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体（扣 50 星石强制刷新集市槽位）
- **响应**：
  - `CommonResponse.result`：`MarketResult`
  - `present`：`Market`, `Currency`, `User`

#### `POST /api/Shops/Purchase`

- **Handler**：`shops_purchase`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`PurchaseItemPayload`）：

```json
// PurchaseItemPayload
{
  "m_jewel_shop_item_id": 1001 // [0] long — JewelShopItemMaster ID
}
```

- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`JewelShop`, `Currency` 及礼包发放内容类型

#### `POST /api/Shops/UpdateLastViewedAt`

- **Handler**：`shops_viewed`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`UpdateLastViewedAtPayload`）：

> 注：`keys.json` 中 `[0] viewed_shop_category_types` 类型标注为枚举 `ViewedShopCategoryTypes`，但 handler 实际将其当作数组（`.as_array()`）遍历更新各分类的 `ViewedShop`。

```json
// UpdateLastViewedAtPayload
{
  "viewed_shop_category_types": [0, 4], // [0] ViewedShopCategoryTypes (0=ExchangeShop, 1=Music, 2=Live, 3=Gacha, 4=Market；handler 按数组遍历)
  "exchange_shop_master_id": null       // [1] long?
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`ViewedShop`

#### `POST /api/Shops/ViewPage`

- **Handler**：`shops_view_page`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ViewShopResult`
  - `present`：无

```json
// ViewShopResult
{
  "converted_things": [] // [0] ConvertedThingResult[]? ({ [0] exchange_shop_master_id: long, [1] original_quantity: int, [2] received_thing: ReceivedThing? })
}
```

---

### 3.3 剧情与剧本 Scene / Episode（4 路由）

#### `GET /master-data/production/scenes/:filename`

- **Handler**：`episodes_scene_bin`
- **鉴权**：无需鉴权（且路径不以 `/api/` 开头，不走 `CommonResponse` 5 元组包装）
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `filename`: `String` — 形如 `<episode_id>_<hash>.bin`，需校验 `episode_bin_hashes.json`
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `Content-Type: application/octet-stream`
  - 直接返回由 `EpisodeDetailResult[]` 打包的 MessagePack 字节流（或源 `.bin` 原文）。`EpisodeDetailResult` 模型字段（`keys.json`）：
    - `[0] id_: long`, `[1] episode_master_id: long`, `[2] order: int`, `[3] group_order: int`, `[4] effect: string?`, `[5] speaker_name: string?`, `[6] font_size: FontSizes`, `[7] phrase: string?`, `[8] title: string?`, `[9] background_image_file_name: string?`, `[10] background_character_image_file_name: string?`, `[11] background_image_file_fade_type: FadeTypes?`, `[12] bgm_file_name: string?`, `[13] se_file_name: string?`, `[14] still_photo_file_name: string?`, `[15] movie_file_name: string?`, `[16] window_effect: WindowEffects?`, `[17] scene_camera_master_id: long?`, `[18] voice_file_name: string?`, `[19] character_motions: EpisodeDetailCharacterMotionResult[]?`, `[20] speaker_icon_id: string?`, `[21] fade_value1: float?`, `[22] fade_value2: float?`, `[23] fade_value3: float?`。

#### `POST /api/Episodes/:eid/Read`

- **Handler**：`episodes_read`（调用 `handle_episode_read(..., false)`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `eid`: `i64` — `EpisodeMaster` ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`（发放 50 星石，`thing_type=13`）
  - `present`：`Episode`（按 `eid`）, `Currency`

#### `POST /api/Episodes/:eid/ReadAll`

- **Handler**：`episodes_read_all`（调用 `handle_episode_read(..., true)`，设置 `hasReadAll: true`）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `eid`: `i64` — `EpisodeMaster` ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`（发放 50 星石，`thing_type=13`）
  - `present`：`Episode`（按 `eid`）, `Currency`

#### `POST /api/Episodes/:eid/GetDetails`

- **Handler**：`episodes_details`
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `eid`: `i64` — `EpisodeMaster` ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`EpisodeResult`
  - `present`：无
  - 注：`keys.json` 中 `EpisodeResult` 的位置键为 `[0] episode_title: string?`, `[1] story_type: StoryTypes`, `[2] episode_order: int`, `[3] episode_detail_asset_source: string?`；handler 当前构造了 `{ "episode_master_id": eid, "episode_details_uri": uri, "episode_details": [] }` 传入 `resp_model(..., "EpisodeResult", ...)`（未匹配位置键时以默认值编码）。

```json
// EpisodeResult (keys.json 结构)
{
  "episode_title": null,              // [0] string?
  "story_type": 0,                    // [1] StoryTypes
  "episode_order": 0,                 // [2] int
  "episode_detail_asset_source": null // [3] string?
}
```

---

### 3.4 漫画与任务 Comic / Mission / CharacterMission（11 路由）

#### `POST /api/Comics/Read/:comic_ep_id`

- **Handler**：`comics_read`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `comic_ep_id`: `i64` — 四格漫画 `ComicEpisodeMaster` ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`（发放 10 星石，`thing_type=13`）
  - `present`：`Comic`（按 `comic_ep_id`）, `Currency`

#### `POST /api/Missions/receiveRewards`

- **Handler**：`missions_receive`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`MissionQuery`）：
  - `missionCategory`: `Option<i64>` — 仅领取指定分类任务（不传或 `<=0` 领取全部已达成任务）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`Mission` 及奖励对应的对象类型（`Currency`, `Item` 等）

#### `POST /api/Missions/:mission_id/receiveCurrentRewards`

- **Handler**：`missions_receive_one`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `mission_id`: `i64` — 任务实例 ID 或 `missionMasterId`
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`Mission` 及奖励对应的对象类型

#### `POST /api/Missions/ExchangeMissionPoint`

- **Handler**：`missions_exchange_point`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：无
- **Query 参数**（`MissionQuery`）：
  - `unit`: `Option<i64>` — 兑换份数（默认 `1`，每份扣 100 任务点并获得 50 星石）
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Currency`, `User`

#### `POST /api/Missions/MissionPassReceiveRewards/:id`

- **Handler**：`missions_pass_receive`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `id`: `i64` — `MissionPass` ID 或 `missionPassMasterId`
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`MissionPassRewardsResult`
  - `present`：`MissionPass` 及奖励对应的对象类型

```json
// MissionPassRewardsResult
{
  "mission_pass_rewards": [ // [0] ReceivedThing[]?
    {
      "type": 13,
      "id_": 0,
      "quantity": 50,
      "original_type": null,
      "original_id": null,
      "after_phase": null,
      "sent_inbox": false
    }
  ],
  "reward_result": 0        // [1] MissionPassRewardStatus (1=NotReceived, 2=Received, 3=NotPaidSpItem, 4=NotReachedPoint, 5=ReceiveSuccess)
}
```

#### `POST /api/Missions/PickupActor/receiveRewards/:pickup_id/:detail_id`

- **Handler**：`missions_pickup_receive`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `pickup_id`: `i64` — `PickupCharacterMissionMaster` ID
  - `detail_id`: `i64` — `PickupCharacterMissionDetailMaster` ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`PickupCharacterMission` 及奖励对应的对象类型

#### `POST /api/Missions/PickupActor/bulkReceiveRewards/:pickup_id`

- **Handler**：`missions_pickup_bulk_receive`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `pickup_id`: `i64` — `PickupCharacterMissionMaster` ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`ReceivedThing[]`
  - `present`：`PickupCharacterMission` 及奖励对应的对象类型

#### `POST /api/CharacterMissions/checkInitializeMissions`

- **Handler**：`char_missions_init`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`CharacterMission`

#### `POST /api/CharacterMissions/:base_id/receiveAllMission`

- **Handler**：`char_missions_receive_all`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `base_id`: `i64` — `CharacterBaseMasterId`
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`StarPointResult`
  - `present`：`CharacterBase`, `CharacterMission`

```json
// StarPointResult
{
  "rank_before": 1,         // [0] int
  "rank_after": 2,          // [1] int
  "star_point_before": 75,  // [2] int
  "star_point_after": 125,  // [3] int
  "star_point_acquired": 50,// [4] int
  "received_reward": []     // [5] ReceivedThing[]?
}
```

#### `POST /api/CharacterMissions/:base_id/receiveKeyMission`

- **Handler**：`char_missions_receive_key`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `base_id`: `i64` — `CharacterBaseMasterId`
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`StarPointResult`
  - `present`：`CharacterBase`

#### `POST /api/CharacterMissions/BulkReceiveAllMission`

- **Handler**：`char_missions_bulk`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`long[]`，通过 `unpack_request` 解出 `character_base_master_id` 数组）：

```json
// character_base_master_id 数组 (long[])
[101, 102, 103]
```

- **响应**：
  - `CommonResponse.result`：`CharacterBaseStarPointResult[]`
  - `present`：`CharacterBase`, `CharacterMission`

```json
// CharacterBaseStarPointResult（数组元素）
{
  "character_base_master_id": 101,     // [0] long
  "star_point_result": {               // [1] StarPointResult?
    "rank_before": 1,                  // [0] int
    "rank_after": 2,                   // [1] int
    "star_point_before": 75,           // [2] int
    "star_point_after": 125,           // [3] int
    "star_point_acquired": 50,         // [4] int
    "received_reward": []              // [5] ReceivedThing[]?
  },
  "link_character_received_reward": [] // [2] ReceivedThing[]?
}
```

---

### 3.5 持有物 Possessions（4 路由）

#### `POST /api/Possessions/SetFavorite`

- **Handler**：`possessions_set_favorite`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`CostumeFavoritePayload`）：

```json
// CostumeFavoritePayload
{
  "costume_master_id": 10101,      // [0] long
  "character_base_master_id": 101, // [1] long
  "set_favorite": true             // [2] bool
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Costume`

#### `POST /api/Possessions/AddFavoriteStamp/:stamp_id`

- **Handler**：`possessions_add_fav_stamp`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `stamp_id`: `i64` — 表情贴图 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Stamp`

#### `POST /api/Possessions/RemoveFavoriteStamp/:stamp_id`

- **Handler**：`possessions_remove_fav_stamp`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `stamp_id`: `i64` — 表情贴图 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Stamp`

#### `POST /api/Possessions/SortFavoriteStamps`

- **Handler**：`possessions_sort_fav_stamps`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`FavoriteStampOrderPayload`）：

```json
// FavoriteStampOrderPayload
{
  "stamp_master_ids": [1001, 1002, 1003] // [0] long[]? — 按目标顺序排列的贴图 ID 列表
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Stamp`

---

### 3.6 礼物箱 Inbox（5 路由）

#### `POST /api/Inboxes/BulkReceive`

- **Handler**：`inboxes_bulk_receive`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`BulkReceivePayload`）：

```json
// BulkReceivePayload
{
  "inbox_ids": [1, 2, 3] // [0] long[]? — 要批量领取的礼物箱条目 ID 列表
}
```

- **响应**：
  - `CommonResponse.result`：`InboxReceiveResult`
  - `present`：`Inbox`（按已领取 ID）及发放物品对应类型（包含 `Currency` 时同步 `User`）

```json
// InboxReceiveResult
{
  "received_things": [         // [0] ReceivedThing[]?
    {
      "type": 13,              // [0] ThingTypes
      "id_": 0,                // [1] long?
      "quantity": 300,         // [2] int
      "original_type": null,   // [3] ThingTypes?
      "original_id": null,     // [4] long?
      "after_phase": null,     // [5] int?
      "sent_inbox": false      // [6] bool
    }
  ],
  "has_not_receive_things": false // [1] bool — 是否存在因过期未能领取的物品
}
```

#### `POST /api/Inboxes/CheckPackagesAsync`

- **Handler**：`inboxes_check_packages`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`（固定 `is_success: true`）
  - `present`：`Inbox`（所有尚未领取且未标记 `checked` 的邮件，并置 `checked: true`）

#### `POST /api/Inboxes/:inbox_id/Receive`

- **Handler**：`inboxes_receive_one`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `inbox_id`: `i64` — 礼物箱条目 ID
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`InboxReceiveResult`
  - `present`：`Inbox` 及发放物品对应类型

#### `POST /api/Inbox/Receive`

- **Handler**：`inbox_receive`（旧版单条领取接口）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`ReceiveInboxPayload`）：

> 注：`ReceiveInboxPayload` 未在 `keys.json` 中定义，`from_wire_model` 回退为 `mp_to_json`。handler 读取 `inbox_id`。

```json
// ReceiveInboxPayload（mp_to_json 回退映射）
{
  "inbox_id": 1 // long — 礼物箱条目 ID
}
```

- **响应**：
  - `CommonResponse.result`：`InboxReceiveResult`
  - `present`：`Inbox` 及发放物品对应类型

#### `POST /api/Inbox/ReceiveAll`

- **Handler**：`inbox_receive_all`（旧版全领接口）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**：无请求体（领取所有未领取的 `Inbox` 记录）
- **响应**：
  - `CommonResponse.result`：`InboxReceiveResult`
  - `present`：`Inbox` 及发放物品对应类型

---

### 3.7 道具 Items（4 路由）

#### `POST /api/Items/UseStaminaRecoveryItems`

- **Handler**：`items_use_stamina`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`UseStaminaRecoveryItemsPayload`）：

```json
// UseStaminaRecoveryItemsPayload
{
  "items": [                  // [0] UseStaminaRecoveryItem[]?
    {
      "item_master_id": 20001, // [0] long
      "quantity": 2            // [1] int
    }
  ]
}
```

- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`User`, `Item`

#### `POST /api/Items/UseStaminaRecoveryItem`

- **Handler**：`items_use_stamina`（`/api/Items/UseStaminaRecoveryItems` 别名）
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`UseStaminaRecoveryItemsPayload`）：

```json
// UseStaminaRecoveryItemsPayload
{
  "items": [                  // [0] UseStaminaRecoveryItem[]?
    {
      "item_master_id": 20001, // [0] long
      "quantity": 1            // [1] int
    }
  ]
}
```

- **响应**：`CommonResponse.result`: `BooleanResult`，`present`: `User`, `Item`

#### `POST /api/Items/ExchangeCharacterPiece`

- **Handler**：`items_exchange_char_piece`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path / Query 参数**：无
- **请求体**（`long[]`，通过 `unpack_request` 解出要全部兑换的角色碎片 `item_master_id` 数组）：

```json
// item_master_id 数组 (long[])
[110001, 110002]
```

- **响应**：
  - `CommonResponse.result`：`ReceivedThing`（转换为通用碎片道具 `item_master_id=120001`）
  - `present`：`Item`

#### `POST /api/Items/UseBuffItem/:item_id`

- **Handler**：`items_use_buff`
- **鉴权**：需要 `Authorization: Bearer <game_jwt>`
- **Body Limit**：Axum 默认（2 MiB）
- **Path 参数**：
  - `item_id`: `i64` — 增益道具 `ItemMaster` ID（消耗 1 个，增加 `UserBonus.experienceBonus + 0.5`）
- **Query 参数**：无
- **请求体**：无请求体
- **响应**：
  - `CommonResponse.result`：`BooleanResult`
  - `present`：`Item`, `UserBonus`
