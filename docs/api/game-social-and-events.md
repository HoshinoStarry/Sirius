# Game Social & Events API（`/api/*` 社交、写真、活动与联赛）

> 返回 [API 总览](../API.md) | [Game API 总览](game-api.md)

本文档完整记录 Sirius（`server-of-dreams-mobile`）后端中 **社交、写真相册、试镜、活动、内购、联赛及多人房间** 相关的全部游戏客户端接口，覆盖 `rust/sod-core/src/server/routes/` 下的 **5 个路由模块**，共计 **157 条 `.route()` 路由定义（158 个 HTTP 方法端点，因 `/api/Circles` 同时注册了 `GET` 与 `POST`）**。

---

## 目录

- [0. 协议编码、鉴权与通用响应规范](#0-协议编码鉴权与通用响应规范)
- [1. 好友与邀请系统（`friends_routes.rs`，21 路由）](#1-好友与邀请系统friends_routesrs21-路由)
- [2. 剧团（Circle）系统（`circles_routes.rs`，36 路由定义 / 37 端点）](#2-剧团circle系统circles_routesrs36-路由定义--37-端点)
- [3. 写真与相册系统（`photo_routes.rs`，20 路由）](#3-写真与相册系统photo_routesrs20-路由)
- [4. 试镜、活动、轮盘、闪购、内购与联赛（`events_leagues_routes.rs`，68 路由）](#4-试镜活动轮盘闪购内购与联赛events_leagues_routesrs68-路由)
- [5. 多人房间管理与通用兜底（`social_and_extra_routes.rs`，12 路由）](#5-多人房间管理与通用兜底social_and_extra_routesrs12-路由)
- [6. 附录：相关枚举（`enums.json`）与同步对象 Union ID（`unions.json`）](#6-附录相关枚举enumsjson与同步对象-union-idunionsjson)

---

## 0. 协议编码、鉴权与通用响应规范

### 0.1 MessagePack-CSharp 线格式与文档 JSON 约定

- **传输编码**：所有 `/api/*` 请求体与响应体均采用 **MessagePack-CSharp 位置数组**（`Content-Type: application/vnd.msgpack`）。
  - 请求体支持 `Ext(99)`（`LZ4Block`）或 `Ext(98)`（`LZ4BlockArray`）压缩，服务端通过 `unpack_request` 自动解压，再依据 `rust/sod-core/assets/schema/keys.json` 的键索引映射为对应模型字段（`decode_payload(body, "<ModelName>")`）。
  - **JSON 示例说明**：下文所有请求体与响应体 ```json 代码块均展示 **经 `keys.json` 解码后的模型字段视图**，并在每行注释中标明原始 MessagePack 位置索引与 C# Schema 类型（格式：`// [key] type`）。
  - 对于位置索引存在跳号的模型（如 `FriendResult` 跳过 `[1]`/`[14]`、`UserProfile` 跳过 `[10]`、`CircleInformationResult` 跳过 `[8]` 等），线上位置数组以 `Nil` 填充空位。
- **请求体大小限制（`DefaultBodyLimit`）**：上述 5 个路由模块均未单独覆盖 Axum 默认限制，沿用 Axum 默认 `DefaultBodyLimit`（**2 MiB**）；仅兜底转发路由 `ANY /api/*rest` 在读取请求体转发至上游时显式设置 `16 * 1024 * 1024`（**16 MiB**）读取上限。

### 0.2 鉴权与全局中间件

- **全局中间件（`upstream_proxy_mw`）**：所有 `/api/*` 请求先经过 JWT 隔离检查（拒绝 `aud = "sirius-web-portal"` 的 Web JWT，返回 `401`）、设备吊销检查（已吊销设备返回 `401`）、单账号维护推送（`403` + `X-Maintenance: 1`）、全局维护模式拦截（`403`）及上游转发（开启 `remote_forward` / `upstream_api_url` 时）。
- **端点鉴权**：各处理函数通过 `current_user_id(&headers, &cfg.jwt_secret)` 从 `Authorization: Bearer <game_jwt>` 提取 `uid`。下文按各处理器源码实际行为标注为：
  - **必需（Bearer Game JWT）**：未携带或无效时提前返回空/错误状态模型或 `is_success: false`。
  - **可选（Bearer Game JWT）**：优先解析 `uid`（未携带时按匿名 `uid = 0` 或仅基于查询/路径参数返回公开榜单/详情）。
  - **公开 / 无需鉴权**：处理器不读取 `Authorization` 头。

### 0.3 通用响应结构（`CommonResponse`）

除 `ANY /api/*rest` 在上游转发时透传上游响应外，所有 `/api/*` 接口均返回 HTTP `200 OK`、`Content-Type: application/vnd.msgpack` 与响应头 `X-FM: <feature_maintenance_flags>`，响应体为连续序列化的 **5 个 MessagePack 值**：

1. `faults`: `Fault[]`（错误列表，每项为 `[code, message, stack_trace]`；正常业务下为空数组 `[]`）
2. `result`: 主返回值（`resp_model` 序列化后的位置数组、`BooleanResult`（`[is_success]`）、数组 `MpValue::Array(...)` 或 `Nil`）
3. `present`: `DataObject[]`（增量同步的用户对象列表，每项为 `[union_key, fields_array]`，由 `build_present` 生成）
4. `deleted`: `Deleted[]`（需从客户端本地移除的对象列表，当前这 5 个模块均返回 `[]`）
5. `notifications`: 推送通知列表（当前这 5 个模块均返回 `[]`）

> 下文响应示例默认展示 `CommonResponse.result` 的解码结构，并单独列明 `present` 中同步下发的 `DataObject` 类型及 `union_key`。

---

## 1. 好友与邀请系统（`friends_routes.rs`，21 路由）

定义于 `rust/sod-core/src/server/routes/friends_routes.rs`，状态持久化在 `user_kv("friends_state")`（JSON 包含 `friends`, `favorites`, `incoming`, `outgoing`, `blocked`）以及 `UserBlock`、`FriendInvitation`、`FriendInvitationMission`、`Currency` 等 `user_objects` 中。

Query 结构 `FriendQuery` 字段：`targetUserId?: string`、`fromUserId?: string`、`invitationCode?: string`（用户 ID 均支持哈希 ID 或数字 `user_id`）。

### 1.1 `GET /api/Friends`

- **处理器**：`friends_list`
- **鉴权**：必需（Bearer Game JWT；未鉴权返回空列表与 `current_friend_count: 0`）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendListResult`；`present` = `[]`

```json
{
  "results": [                               // [0] FriendResult[] (nullable)
    {
      "user_id": "ABC123XYZ",                // [0] string (nullable)
      "player_rank": 45,                     // [2] int
      "trophy_master_id1": 1001,             // [3] long (nullable)
      "trophy_master_id2": null,             // [4] long (nullable)
      "trophy_master_id3": null,             // [5] long (nullable)
      "introduction": "Hello!",              // [6] string (nullable)
      "last_logged_in_at": 1734249600000000, // [7] DateTime (微秒时间戳)
      "name": "Actor",                       // [8] string (nullable)
      "player_rate": 12.5,                   // [9] double
      "is_public_player_rate": true,         // [10] bool
      "league_class": 1,                     // [11] LeagueClassTypes (enum)
      "character_ranks": [],                 // [12] CharacterRank[] (nullable)
      "is_public_album_main_page": true,     // [13] bool
      "main_character_master_id": 110010,    // [15] long
      "display_awakening_status": false,     // [16] bool
      "icon_frame_master_id": 0,             // [17] long
      "is_favorite": true                    // [18] bool
    }
  ],
  "current_friend_count": 1                  // [1] int
}
```

### 1.2 `POST /api/Friends/Search`

- **处理器**：`friends_search`
- **鉴权**：必需（Bearer Game JWT；未鉴权或未找到用户返回 `result_status: 3`）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`（目标用户哈希 ID 或数字 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendSearchResult`（`result_status`：`1=Friend`, `2=Request(已发出)`, `3=None`, `4=User(本人)`, `5=ReceivedRequest`）；`present` = `[]`

```json
{
  "friend_result": {                         // [0] FriendResult (nullable)
    "user_id": "TARGET_HASH",                // [0] string
    "player_rank": 30,                       // [2] int
    "trophy_master_id1": null,               // [3] long (nullable)
    "trophy_master_id2": null,               // [4] long (nullable)
    "trophy_master_id3": null,               // [5] long (nullable)
    "introduction": "",                      // [6] string
    "last_logged_in_at": 1734249600000000,   // [7] DateTime
    "name": "Actor",                         // [8] string
    "player_rate": 0.0,                      // [9] double
    "is_public_player_rate": true,           // [10] bool
    "league_class": 1,                       // [11] LeagueClassTypes
    "character_ranks": [],                   // [12] CharacterRank[]
    "is_public_album_main_page": true,       // [13] bool
    "main_character_master_id": 110010,      // [15] long
    "display_awakening_status": false,       // [16] bool
    "icon_frame_master_id": 0,               // [17] long
    "is_favorite": false                     // [18] bool
  },
  "result_status": 3                         // [1] FriendSearchResultStatus (enum)
}
```

### 1.3 `POST /api/Friends/SendRequest`

- **处理器**：`friends_send_request`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`（目标用户 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendRequestResult`（`result_status`：`1=RequestSuccess`, `2=IsFriends`, `3=IsApplying`, `4=IsMySelf`, `5=DataNotFound`）；`present` = `[]`

```json
{
  "result_status": 1                         // [0] FriendRequestResultStatus (enum)
}
```

### 1.4 `POST /api/Friends/Request`

- **处理器**：`friends_send_request`（`/api/Friends/SendRequest` 别名）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendRequestResult`；`present` = `[]`

### 1.5 `POST /api/Friends/AcceptRequest`

- **处理器**：`friends_accept_request`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`fromUserId?: string`（优先）或 `targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendAcceptResult`（`result_status`：`1=AcceptSuccess`, `4=Canceled/未找到`）；`present` = `[]`

```json
{
  "result_status": 1                         // [0] FriendAcceptResultStatus (enum)
}
```

### 1.6 `POST /api/Friends/Approve`

- **处理器**：`friends_accept_request`（`/api/Friends/AcceptRequest` 别名）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`fromUserId?: string`（优先）或 `targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendAcceptResult`；`present` = `[]`

### 1.7 `POST /api/Friends/DenyRequest`

- **处理器**：`friends_deny_request`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`fromUserId?: string`（优先）或 `targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 1.8 `POST /api/Friends/Reject`

- **处理器**：`friends_deny_request`（`/api/Friends/DenyRequest` 别名）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`fromUserId?: string`（优先）或 `targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 1.9 `POST /api/Friends/CancelRequest`

- **处理器**：`friends_cancel_request`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 1.10 `POST /api/Friends/RemoveFriend`

- **处理器**：`friends_remove`（双向移除好友及双方特别关注标记）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 1.11 `POST /api/Friends/Delete`

- **处理器**：`friends_remove`（`/api/Friends/RemoveFriend` 别名）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 1.12 `POST /api/Friends/SetFavorite`

- **处理器**：`friends_set_favorite`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `FriendFavoritePayload`）：

```json
{
  "target_user_id": "TARGET_HASH",           // [0] string (nullable, 哈希 ID 或数字 ID)
  "set_favorite": true                       // [1] bool (处理器默认 true)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 1.13 `POST /api/Friends/BlockUser`

- **处理器**：`friends_block_user`（拉黑目标用户，同时解除好友/关注/收发请求，并写入 `UserBlock`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `["UserBlock"]`（目标存在时同步全部 `UserBlock`）

### 1.14 `GET /api/Friends/BlockUsers`

- **处理器**：`friends_block_users`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BlockListResult`；`present` = `[]`

```json
{
  "results": [                               // [0] FriendResult[] (nullable)
    {
      "user_id": "BLOCKED_HASH",             // [0] string
      "player_rank": 12,                     // [2] int
      "name": "Actor",                       // [8] string
      "is_favorite": false                   // [18] bool (其余字段同 FriendResult)
    }
  ]
}
```

### 1.15 `POST /api/Friends/RemoveBlockUser`

- **处理器**：`friends_remove_block_user`（移除黑名单并删除对应 `UserBlock` 记录）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `["UserBlock"]`

### 1.16 `POST /api/ReceivedRequest`

- **处理器**：`friends_received_requests`（获取收到的好友申请列表）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendListResult`（`current_friend_count` 为当前已添加好友数）；`present` = `[]`

### 1.17 `GET /api/SendingRequest`

- **处理器**：`friends_sending_requests`（获取已发出的好友申请列表）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendListResult`（`current_friend_count` 为当前已添加好友数）；`present` = `[]`

### 1.18 `GET /api/FriendInvitation/Check`

- **处理器**：`friend_inv_check`（校验好友邀请码并返回邀请者信息）
- **鉴权**：可选（Bearer Game JWT；用于判断是否为本人邀请码 `result_status: 2`）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`invitationCode?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FriendInvitationUserInfoResult`（`result_status`：`0=Success`, `1=InvalidInvitationCode`, `2=OwnInvitationCode`）；`present` = `[]`

```json
{
  "hashed_user_id": "INVITER_HASH",          // [0] string (nullable)
  "name": "Actor",                           // [1] string (nullable)
  "player_rank": 25,                         // [2] long
  "result_status": 0                         // [3] InvitationCodeResultStatuses (enum)
}
```

### 1.19 `POST /api/FriendInvitation/Input`

- **处理器**：`friend_inv_input`（输入好友邀请码，双方各获 500 免费星石，更新 `hasInputOtherInvitationCode` 与邀请计数）
- **鉴权**：必需（Bearer Game JWT；未鉴权/无效码/本人码/已输入过均返回 `false`）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`invitationCode?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["FriendInvitation", "Currency"]`（成功时）

### 1.20 `POST /api/FriendInvitation/Receive`

- **处理器**：`friend_inv_receive`（领取好友邀请任务奖励，每条未领取任务发放 300 免费星石）
- **鉴权**：必需（Bearer Game JWT；未鉴权返回空数组 `[]`）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `FriendInvitationMissionPayload`）：

```json
{
  "friend_invitation_mission_master_ids": [1, 2] // [0] long[] (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `ReceivedThing[]`（直接序列化数组）；`present` = `["FriendInvitationMission", "Currency"]`

```json
[
  {
    "type": 13,                              // [0] ThingTypes (enum, 13=Jewel)
    "id_": 0,                                // [1] long (nullable)
    "quantity": 300,                         // [2] int
    "original_type": null,                   // [3] ThingTypes (nullable enum)
    "original_id": null,                     // [4] long (nullable)
    "after_phase": null,                     // [5] int (nullable)
    "sent_inbox": false                      // [6] bool
  }
]
```

### 1.21 `POST /api/FriendInvitation/Update`

- **处理器**：`friend_inv_update`（根据 `invited_count` 与 `FriendInvitationMissionMaster` 刷新全部 `FriendInvitationMission` 进度）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["FriendInvitationMission"]`

---

## 2. 剧团（Circle）系统（`circles_routes.rs`，36 路由定义 / 37 端点）

定义于 `rust/sod-core/src/server/routes/circles_routes.rs`，数据存储于全局 `kv`（`circles_registry`、`circle:<circle_id>`）及数据库表（邀请、申请、活动日志）。

Query 结构 `CircleQuery` 字段：
`circleId?: string`、`circleName?: string`、`targetUserId?: string`、`expulsionUserId?: string`、`inviteId?: i64`、`requestId?: i64`、`requstId?: i64`（兼容客户端拼写）、`company?: i64`、`IsPublishRanking?: bool`、`isPublicActivityLog?: bool`。

> **源码常量提示**：`circles_routes.rs` 顶部定义了私有常量 `CR_*` 用于填充 `CircleResultStatus` 字段：`CR_ALREADY_JOIN=4`, `CR_INVITE_SUCCESS=12`, `CR_PRE_REQUEST_SUCCESS=13`, `CR_REQUEST_SUCCESS=14`, `CR_APPROVE_SUCCESS=15`, `CR_JOIN_SUCCESS=16`, `CR_EDIT_SUCCESS=17`, `CR_CREATE_SUCCESS=18`, `CR_EXPULSION_SUCCESS=19`, `CR_RESIGNATION_SUCCESS=20`, `CR_RELEASE_SUCCESS=21`, `CR_NG_WORD=23`, `CR_DATA_NOT_FOUND=23`, `CR_SEARCH_SUCCESS=24`, `CR_CANCEL_SUCCESS=25`, `CR_REJECT_SUCCESS=26`（与 `enums.json` 中的枚举编号存在局部偏移，文档按源码实际返回与 Schema 类型双注）。

### 2.1 `GET /api/Circles`

- **处理器**：`circles_list`（列出所有已注册剧团）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleInformationResult[]`（数组）；`present` = `[]`

### 2.2 `POST /api/Circles`

- **处理器**：`circles_get_one`（按 `circleId` 查询单个剧团详情）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleInformationResult`；`present` = `[]`

```json
{
  "u_circle_hashed_id": "C1234567890",       // [0] string (nullable)
  "name": "Sirius Troupe",                   // [1] string (nullable)
  "comment": "Welcome!",                     // [2] string (nullable)
  "play_time_start_type": 1,                 // [3] PlayTimeTypes (enum)
  "play_time_end_type": 1,                   // [4] PlayTimeTypes (enum)
  "entry_type": 1,                           // [5] EntryTypes (enum: 1=Free, 2=Approval)
  "member_count": 3,                         // [6] int
  "invite_id": 0,                            // [7] long
  "result_status": 24,                       // [9] CircleResultStatus (enum, 源码 CR_SEARCH_SUCCESS=24 / 未找到=23)
  "circle_banner": {                         // [10] CircleBanner (nullable)
    "poster_master_id": 1,                   // [0] long
    "x1": 0.0,                               // [1] float
    "y1": 0.0,                               // [2] float
    "x2": 1.0,                               // [3] float
    "y2": 1.0,                               // [4] float
    "rotation_angle": 0,                     // [5] int
    "display_poster_string": true,           // [6] bool
    "banner_ratio": 1.0                      // [7] float
  },
  "main_character_master_id": 110010,        // [11] long
  "display_awakening_status": false,         // [12] bool
  "company_master_id": 1,                    // [13] long (nullable)
  "character_base_master_id": 1,             // [14] long (nullable)
  "icon_fame_master_id": 0                   // [15] long
}
```

### 2.3 `POST /api/Circles/Create`

- **处理器**：`circles_create`（创建剧团，含名称/简介敏感词过滤；创建者设为团长 `authority=3`，并更新 `User.circleId`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `CirclePayload`）：

```json
{
  "hashed_id": null,                         // [0] string (nullable, Create 时忽略，服务端生成 C+10位数字)
  "name": "Sirius Troupe",                   // [1] string (nullable, 默认 "Sirius Troupe")
  "comment": "Welcome!",                     // [2] string (nullable, 默认 "")
  "play_time_start_type": 1,                 // [3] PlayTimeTypes (enum, 默认 1)
  "play_time_end_type": 1,                   // [4] PlayTimeTypes (enum, 默认 1)
  "entry_type": 1,                           // [5] EntryTypes (enum, 默认 1)
  "member_type": 0,                          // [6] SearchCircleMemberConditionTypes (enum, Create 时未使用)
  "company_master_id": 1,                    // [7] long (nullable, 默认 1)
  "character_base_master_id": 1              // [8] long (nullable, 默认 1)
}
```

- **响应模型**：`CommonResponse.result` = `CreateCircleResult`；`present` = `["User"]`（成功时）

```json
{
  "result_status": 18,                       // [0] CircleResultStatus (enum, CR_CREATE_SUCCESS=18 / 已加入=4 / 敏感词=23)
  "circle_hashed_id": "C1234567890"          // [1] string (nullable)
}
```

### 2.4 `POST /api/Circles/Edit`

- **处理器**：`circles_edit`（编辑剧团名称、简介、活动时段、加入方式、代表剧团/角色，含敏感词检查）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `CirclePayload`）：

```json
{
  "hashed_id": "C1234567890",                // [0] string (nullable, 为空时取当前用户所属 circle_id)
  "name": "New Name",                        // [1] string (nullable, 可选更新)
  "comment": "New Comment",                  // [2] string (nullable, 可选更新)
  "play_time_start_type": 10,                // [3] PlayTimeTypes (enum)
  "play_time_end_type": 22,                  // [4] PlayTimeTypes (enum)
  "entry_type": 2,                           // [5] EntryTypes (enum)
  "member_type": 0,                          // [6] SearchCircleMemberConditionTypes (enum, Edit 时未使用)
  "company_master_id": 1,                    // [7] long (nullable)
  "character_base_master_id": 101            // [8] long (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_EDIT_SUCCESS=17` / `CR_NG_WORD=23` / `CR_DATA_NOT_FOUND=23`）；`present` = `[]`

### 2.5 `POST /api/Circles/EditCircleBanner`

- **处理器**：`circles_edit_banner`（修改剧团横幅海报与裁剪参数）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `BannerPayload`）：

```json
{
  "circle_hashed_id": "C1234567890",         // [0] string (nullable, 为空时取当前用户 circle_id)
  "poster_master_id": 1001,                  // [1] long
  "x1": 0.0,                                 // [2] float
  "y1": 0.0,                                 // [3] float
  "x2": 1.0,                                 // [4] float
  "y2": 1.0,                                 // [5] float
  "rotation_angle": 0,                       // [6] int
  "display_poster_string": true,             // [7] bool
  "banner_ratio": 1.0                        // [8] float
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 2.6 `GET /api/Circles/Search`

- **处理器**：`circles_search_name`（按名称大小写不敏感子串搜索剧团）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleName?: string`（空则返回全部）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleInformationResult[]`；`present` = `[]`

### 2.7 `POST /api/Circles/Condition`

- **处理器**：`circles_search_condition`（按条件筛选剧团；处理器当前过滤 `entry_type`）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `CirclePayload`）：

```json
{
  "hashed_id": null,                         // [0] string (nullable)
  "name": null,                              // [1] string (nullable)
  "comment": null,                           // [2] string (nullable)
  "play_time_start_type": -1,                // [3] PlayTimeTypes (enum)
  "play_time_end_type": -1,                  // [4] PlayTimeTypes (enum)
  "entry_type": 1,                           // [5] EntryTypes (enum, 0=不限)
  "member_type": 0,                          // [6] SearchCircleMemberConditionTypes (enum)
  "company_master_id": null,                 // [7] long (nullable)
  "character_base_master_id": null           // [8] long (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `CircleInformationResult[]`；`present` = `[]`

### 2.8 `POST /api/Circles/MyCircleInfo`

- **处理器**：`circles_my_info`（获取当前玩家所属剧团详情及应援等级信息）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `MyCircleInformationResult`；`present` = `[]`

```json
{
  "u_circle_hashed_id": "C1234567890",       // [0] string (nullable)
  "name": "Sirius Troupe",                   // [1] string (nullable)
  "comment": "Welcome!",                     // [2] string (nullable)
  "play_time_start_type": 1,                 // [3] PlayTimeTypes (enum)
  "play_time_end_type": 1,                   // [4] PlayTimeTypes (enum)
  "entry_type": 1,                           // [5] EntryTypes (enum)
  "member_count": 3,                         // [6] int
  "my_authority": 3,                         // [7] CircleAuthorities (enum: 1=Member, 2=DeputyLeader, 3=Leader)
  "result_status": 24,                       // [8] CircleResultStatus (enum)
  "circle_banner": {                         // [9] CircleBanner (nullable)
    "poster_master_id": 1, "x1": 0.0, "y1": 0.0, "x2": 1.0, "y2": 1.0,
    "rotation_angle": 0, "display_poster_string": true, "banner_ratio": 1.0
  },
  "company_master_id": 1,                    // [10] long (nullable)
  "character_base_master_id": 1,             // [11] long (nullable)
  "support_company_information": {           // [12] SupportCompanyInformation (nullable)
    "sirius": {                              // [0] SupportCompanyLevelStatus
      "level": 1,                            // [0] int
      "current_support_point": 0,            // [1] int
      "last_level_upped_at": 1734249600000000, // [2] DateTime
      "level_limit": 0,                      // [3] int
      "level_limit_status": {                // [4] SupportCompanyLevelLimitStatus
        "current_coin_quantity": 0,          // [0] long
        "details": []                        // [1] SupportCompanyLevelLimitStatusDetail[]
      }
    },
    "eden": { "level": 1, "current_support_point": 0, "last_level_upped_at": 1734249600000000, "level_limit": 0, "level_limit_status": { "current_coin_quantity": 0, "details": [] } }, // [1]
    "gingaza": { "level": 1, "current_support_point": 0, "last_level_upped_at": 1734249600000000, "level_limit": 0, "level_limit_status": { "current_coin_quantity": 0, "details": [] } }, // [2]
    "denki": { "level": 1, "current_support_point": 0, "last_level_upped_at": 1734249600000000, "level_limit": 0, "level_limit_status": { "current_coin_quantity": 0, "details": [] } } // [3]
  },
  "support_company": 1,                      // [13] Companies (enum)
  "daily_added_support_point": 0,            // [14] int
  "is_publish_ranking": true,                // [15] bool
  "stamina_last_received_at": 0,             // [16] DateTime
  "circle_authority_update_type": 0          // [17] CircleAuthorityUpdateTypes (enum)
}
```

### 2.9 `GET /api/Circles/MemberInfo`

- **处理器**：`circles_member_info`（获取指定或当前剧团的成员信息列表）
- **鉴权**：可选（Bearer Game JWT；当未传 `circleId` 时需 JWT 定位所属剧团）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleMemberInfoResult`；`present` = `[]`

```json
{
  "parameters": [                            // [0] CircleMemberInfoParameters[] (nullable)
    {
      "user_id": "MEMBER_HASH",              // [0] string
      "user_name": "Actor",                  // [1] string
      "player_rank": 35,                     // [2] int
      "last_login_at": 1734249600000000,     // [3] DateTime
      "authority": 3,                        // [4] CircleAuthorities (enum)
      "main_u_character": {                  // [5] MainCharacter
        "character_master_id": 110010,       // [0] long
        "awakening_phase": 0,                // [1] int
        "talent_stage": 0,                   // [2] int
        "level": 1,                          // [3] int
        "display_awakening_status": false    // [4] bool
      },
      "invite_id": 0,                        // [6] long
      "request_id": 0,                       // [7] long
      "trophy_master_id1": null,             // [8] long (nullable)
      "trophy_master_id2": null,             // [9] long (nullable)
      "trophy_master_id3": null,             // [10] long (nullable)
      "main_character_master_id": 110010,    // [11] long
      "display_awakening_status": false,     // [12] bool
      "player_rate": "0",                    // [13] Decimal (string)
      "is_public_player_rate": true,         // [14] bool
      "league_class": 1,                     // [15] LeagueClassTypes (enum)
      "icon_fame_master_id": 0               // [16] long
    }
  ],
  "result_status": 24,                       // [1] CircleResultStatus (enum)
  "circle_banner": {                         // [2] CircleBanner (nullable)
    "poster_master_id": 1, "x1": 0.0, "y1": 0.0, "x2": 1.0, "y2": 1.0,
    "rotation_angle": 0, "display_poster_string": true, "banner_ratio": 1.0
  }
}
```

### 2.10 `GET /api/Circles/GetSupportAndTheaterLevelInformation`

- **处理器**：`circles_support_info`
- **鉴权**：可选（Bearer Game JWT；未加入剧团或未鉴权时返回默认 1 级结构）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `SupportCompanyInformation`；`present` = `[]`

### 2.11 `POST /api/Circles/DonateSupportCompany`

- **处理器**：`circles_donate_support`（向指定应援剧团捐赠金币并增加应援点数）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `DonateSupportLevelLimitPayload`）：

```json
{
  "company": 1,                              // [0] Companies (enum: 1=Sirius, 2=Eden, 3=Gingaza, 4=Denki)
  "next_level_limit": 10,                    // [1] int
  "coin_quantity": 10000,                    // [2] int (扣除金币并换算为 coin_quantity/100 + 10 应援点)
  "details": [                               // [3] DonateSupportLevelLimitDetail[] (nullable)
    {
      "order": 1,                            // [0] int
      "quantity": 10000                      // [1] int
    }
  ]
}
```

- **响应模型**：`CommonResponse.result` = `DonateSupportCompanyResult`（`result_status`：`0=Success`, `99=Error`）；`present` = `["Currency", "User"]`

```json
{
  "my_circle_information": { "...": "MyCircleInformationResult" }, // [0] MyCircleInformationResult (nullable)
  "result_status": 0                         // [1] CircleDonateSupportCompanyResult (enum)
}
```

### 2.12 `POST /api/Circles/SetSupportCompany/:company`

- **处理器**：`circles_set_support_company`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:company`（`i64`，`Companies` 枚举值）
- **查询参数**：`company?: i64`（若提供则覆盖路径参数）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_EDIT_SUCCESS=17` / `CR_DATA_NOT_FOUND=23`）；`present` = `[]`

### 2.13 `POST /api/Circles/ReceiveTheaterStamina`

- **处理器**：`circles_receive_stamina`（领取每日剧团体力 +50，按每日重置时间去重）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["User"]`（已鉴权时）

### 2.14 `POST /api/Circles/SetIsPublishRanking/:flag`

- **处理器**：`circles_set_publish_ranking`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:flag`（`bool`）
- **查询参数**：`IsPublishRanking?: bool`（若提供则覆盖路径参数）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_EDIT_SUCCESS=17` / `CR_DATA_NOT_FOUND=23`）；`present` = `[]`

### 2.15 `POST /api/Circles/SetVisibleActivityLog`

- **处理器**：`circles_set_visible_log`（更新 `UserProfile.isPublicActivityLog`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`isPublicActivityLog?: bool`（默认 `true`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `["UserProfile"]`

### 2.16 `POST /api/Circles/Join`

- **处理器**：`circles_join`（直接加入自由加入型剧团）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_JOIN_SUCCESS=16` / `CR_ALREADY_JOIN=4` / `CR_DATA_NOT_FOUND=23`）；`present` = `["User"]`（加入成功时）

### 2.17 `POST /api/Circles/JoinRequest`

- **处理器**：`circles_join_request`（向审批制剧团发送加入申请）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_REQUEST_SUCCESS=14` / `CR_DATA_NOT_FOUND=23`）；`present` = `[]`

### 2.18 `POST /api/Circles/JoinPreRequest`

- **处理器**：`circles_join_pre_request`（发送预申请）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_PRE_REQUEST_SUCCESS=13` / `CR_DATA_NOT_FOUND=23`）；`present` = `[]`

### 2.19 `GET /api/Circles/Invited`

- **处理器**：`circles_invited`（查询当前用户收到的剧团邀请列表）
- **鉴权**：必需（Bearer Game JWT；未鉴权按 `uid=0` 返回空数组）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleInformationResult[]`；`present` = `[]`

### 2.20 `POST /api/Circles/SendInvite`

- **处理器**：`circles_send_invite`（向目标玩家发送剧团邀请）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleInviteResult`（`CR_INVITE_SUCCESS=12` / `CR_DATA_NOT_FOUND=23`）；`present` = `[]`

```json
{
  "result_status": 12,                       // [0] CircleResultStatus (enum)
  "invite_id": 1002                          // [1] long (nullable, 目标数字 user_id)
}
```

### 2.21 `POST /api/Circles/ApproveInvite/:id`

- **处理器**：`circles_approve_invite`（同意剧团邀请并加入剧团）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:id`（`i64`）
- **查询参数**：`inviteId?: i64`（若提供则优先于 `:id`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_APPROVE_SUCCESS=15` / `CR_DATA_NOT_FOUND=23`）；`present` = `["User"]`（成功时）

### 2.22 `POST /api/Circles/RejectInvite/:id`

- **处理器**：`circles_reject_invite`
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:id`（`i64`）
- **查询参数**：`inviteId?: i64`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_REJECT_SUCCESS=26`）；`present` = `[]`

### 2.23 `POST /api/Circles/CancelInvite/:id`

- **处理器**：`circles_cancel_invite`（团方取消已发出的邀请）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:id`（`i64`）
- **查询参数**：`inviteId?: i64`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_CANCEL_SUCCESS=25`）；`present` = `[]`

### 2.24 `POST /api/Circles/ApproveRequest/:id`

- **处理器**：`circles_approve_request`（审批通过入团申请）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:id`（`i64`）
- **查询参数**：`requestId?: i64`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_APPROVE_SUCCESS=15` / `CR_DATA_NOT_FOUND=23`）；`present` = `[]`

### 2.25 `POST /api/Circles/RejectRequest/:id`

- **处理器**：`circles_reject_request`（拒绝入团申请）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:id`（`i64`）
- **查询参数**：`requstId?: i64`（客户端原拼写）或 `requestId?: i64`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_REJECT_SUCCESS=26`）；`present` = `[]`

### 2.26 `POST /api/Circles/Expulsion`

- **处理器**：`circles_expulsion`（将指定成员移出剧团）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`（默认当前剧团）、`expulsionUserId?: string`（被踢用户 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_EXPULSION_SUCCESS=19` / `CR_DATA_NOT_FOUND=23`）；`present` = `[]`

### 2.27 `POST /api/Circles/Resignation`

- **处理器**：`circles_resignation`（当前成员主动退出剧团；若成员清空则删除剧团）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`（默认当前剧团）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_RESIGNATION_SUCCESS=20` / `CR_DATA_NOT_FOUND=23`）；`present` = `["User"]`（已鉴权时）

### 2.28 `POST /api/Circles/Release`

- **处理器**：`circles_release`（解散剧团，清空所有成员 `circle_id` 并删除剧团文档）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`（默认当前剧团）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleResult`（`CR_RELEASE_SUCCESS=21` / `CR_DATA_NOT_FOUND=23`）；`present` = `["User"]`（已鉴权时）

### 2.29 `POST /api/Circles/AuthorityChange`

- **处理器**：`circles_authority_change`（调整成员权限：普通团员/副团长/团长移交）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `CircleAuthorityChangePayload`）：

```json
{
  "circle_hashed_id": "C1234567890",         // [0] string (nullable, 为空时取当前用户 circle_id)
  "user_id": "TARGET_HASH",                  // [1] string (nullable)
  "authority": 2                             // [2] CircleAuthorities (enum: 1=Member, 2=DeputyLeader, 3=Leader)
}
```

- **响应模型**：`CommonResponse.result` = `CircleAuthorityResult`（`3=ChangeSuccess`, `4=LeaderChangeSuccess`（当 `authority==3`）, `5=DataNotFound`）；`present` = `[]`

```json
{
  "result_status": 3                         // [0] CircleAuthorityResultStatus (enum)
}
```

### 2.30 `POST /api/Circles/RecommendUsers`

- **处理器**：`circles_recommend_users`（获取未加入剧团的推荐玩家列表，最多 20 名）
- **鉴权**：可选（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleSearchResult`；`present` = `[]`

```json
{
  "parameters": [                            // [0] CircleMemberParameters[] (nullable, 字段结构同 CircleMemberInfoParameters, 无 [13]~[15])
    {
      "user_id": "USER_HASH",                // [0] string
      "user_name": "Actor",                  // [1] string
      "player_rank": 10,                     // [2] int
      "last_login_at": 1734249600000000,     // [3] DateTime
      "authority": 0,                        // [4] CircleAuthorities (enum)
      "main_u_character": { "character_master_id": 110010, "awakening_phase": 0, "talent_stage": 0, "level": 1, "display_awakening_status": false }, // [5] MainCharacter
      "invite_id": 0,                        // [6] long
      "request_id": 0,                       // [7] long
      "trophy_master_id1": null,             // [8] long (nullable)
      "trophy_master_id2": null,             // [9] long (nullable)
      "trophy_master_id3": null,             // [10] long (nullable)
      "main_character_master_id": 110010,    // [11] long
      "display_awakening_status": false,     // [12] bool
      "icon_fame_master_id": 0               // [16] long
    }
  ],
  "result_status": 24,                       // [1] CircleResultStatus (enum)
  "circle_banner": { "poster_master_id": 1, "x1": 0.0, "y1": 0.0, "x2": 1.0, "y2": 1.0, "rotation_angle": 0, "display_poster_string": true, "banner_ratio": 1.0 } // [2] CircleBanner
}
```

### 2.31 `POST /api/Circles/Search/Friend`

- **处理器**：`circles_search_friend`（检索可邀请的好友列表）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleSearchResult`；`present` = `[]`

### 2.32 `POST /api/Circles/Search/Inviting`

- **处理器**：`circles_search_inviting`（查询剧团当前发出中的邀请列表，当前返回空 `parameters: []`）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleSearchResult`；`present` = `[]`

### 2.33 `POST /api/Circles/Search/Request`

- **处理器**：`circles_search_request`（查询剧团收到的入团申请列表）
- **鉴权**：可选（Bearer Game JWT；未传 `circleId` 时取当前玩家剧团）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`circleId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleSearchResult`；`present` = `[]`

### 2.34 `POST /api/Circles/SearchUser`

- **处理器**：`circles_search_user`（按用户 ID 精确检索单个玩家用于邀请）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleSearchIdResult`（`parameters` 为 `CircleMemberParameters` 或 `null`）；`present` = `[]`

```json
{
  "parameters": {                            // [0] CircleMemberParameters (nullable)
    "user_id": "USER_HASH",                  // [0] string
    "user_name": "Actor",                    // [1] string
    "player_rank": 10,                       // [2] int
    "last_login_at": 1734249600000000,       // [3] DateTime
    "authority": 0,                          // [4] CircleAuthorities
    "main_u_character": { "character_master_id": 110010, "awakening_phase": 0, "talent_stage": 0, "level": 1, "display_awakening_status": false }, // [5] MainCharacter
    "invite_id": 0,                          // [6] long
    "request_id": 0,                         // [7] long
    "trophy_master_id1": null,               // [8] long (nullable)
    "trophy_master_id2": null,               // [9] long (nullable)
    "trophy_master_id3": null,               // [10] long (nullable)
    "main_character_master_id": 110010,      // [11] long
    "display_awakening_status": false,       // [12] bool
    "icon_fame_master_id": 0                 // [16] long
  },
  "result_status": 24                        // [1] CircleResultStatus (enum)
}
```

### 2.35 `GET /api/Circles/Ranking/Daily`

- **处理器**：`circles_ranking`（按 `daily_added_support_point` 降序返回公开排行榜的剧团排名）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`（`user_id` 字段填入 `circle_id`，`user_profiles: []`）；`present` = `[]`

### 2.36 `GET /api/Circles/Ranking/Weekly`

- **处理器**：`circles_ranking`（周榜，处理逻辑同 `/api/Circles/Ranking/Daily`）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

### 2.37 `GET /api/Circles/Ranking/Monthly`

- **处理器**：`circles_ranking`（月榜，处理逻辑同 `/api/Circles/Ranking/Daily`）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`


---

## 3. 写真与相册系统（`photo_routes.rs`，20 路由）

定义于 `rust/sod-core/src/server/routes/photo_routes.rs`，管理写真拍摄生成（同步写入本地 `photos/` 与 UGC 存储及 `Photo` 对象）、升级、锁定、出售、相册编排与预设、技能词条调整，以及 MV / 剧场故事观看记录。

Query 结构 `PhotoQuery` 字段：`uPhotoId?: i64`、`targetUserId?: string`、`isAllReset?: bool`、`presetOrder?: i64`、`toPhase?: i64`、`mMusicVideoId?: i64`、`mTheaterStoryId?: i64`。

### 3.1 `POST /api/Photos/GeneratePhoto`

- **处理器**：`photos_generate`（生成单张写真，消耗 1 个 `item_master_id`，保存 PNG 与缩略图并创建 `Photo` 对象）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `GeneratePhotoPayload`）：

```json
{
  "character_base_master_id": 101,           // [0] long (nullable)
  "item_master_id": 50001,                   // [1] long (大于 0 时消耗 1 个道具)
  "image_data": [137, 80, 78, 71],           // [2] byte[] (nullable, PNG 原始字节序列)
  "thumbnail_image_data": [137, 80, 78, 71], // [3] byte[] (nullable, 缩略图 PNG 字节序列)
  "appeared_characters": [                   // [4] PhotoAppearedCharacter[] (nullable)
    {
      "character_base_master_id": 101,       // [0] long
      "is_main_character": true              // [1] bool
    }
  ]
}
```

- **响应模型**：`CommonResponse.result` = `GeneratePhotoResult`；`present` = `["Photo", "Item"]`

```json
{
  "photo_id": 1,                             // [0] long
  "file_name": "u1_p1.png",                  // [1] string (nullable)
  "sas_token": "",                           // [2] string (nullable)
  "rarity": 2,                               // [3] PhotoRarities (enum: 1~5, 源码随机 1/2/3)
  "sign_master_id": 0,                       // [4] long (nullable)
  "photo_effect_master_id": 1                // [5] long (nullable)
}
```

### 3.2 `POST /api/Photos/GeneratePhotos`

- **处理器**：`photos_generate_many`（批量生成多张写真）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `GeneratePhotosPayload`）：

```json
{
  "payloads": [                              // [0] GeneratePhotoPayload[] (nullable)
    {
      "character_base_master_id": 101,       // [0] long (nullable)
      "item_master_id": 50001,               // [1] long
      "image_data": [137, 80, 78, 71],       // [2] byte[] (nullable)
      "thumbnail_image_data": [137, 80, 78, 71], // [3] byte[] (nullable)
      "appeared_characters": [               // [4] PhotoAppearedCharacter[] (nullable)
        {
          "character_base_master_id": 101,   // [0] long
          "is_main_character": true          // [1] bool
        }
      ]
    }
  ]
}
```

- **响应模型**：`CommonResponse.result` = `GeneratePhotoResult[]`（数组）；`present` = `["Photo", "Item"]`

### 3.3 `POST /api/Photos/FinishGeneratePhoto`

- **处理器**：`photos_finish_generate`（确认生成写真流程完成并同步全量 `Photo` 对象）
- **鉴权**：可选（Bearer Game JWT；用于下发 `present`）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `["Photo"]`（已鉴权时）

### 3.4 `POST /api/Photos/RegeneratePhoto`

- **处理器**：`photos_regenerate`（重新生成写真并覆盖指定 `uPhotoId`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`uPhotoId?: i64`（待覆盖的 `photo_id`）
- **请求体**（解码模型 `GeneratePhotoPayload`）：

```json
{
  "character_base_master_id": 101,           // [0] long (nullable)
  "item_master_id": 50001,                   // [1] long
  "image_data": [137, 80, 78, 71],           // [2] byte[] (nullable)
  "thumbnail_image_data": [137, 80, 78, 71], // [3] byte[] (nullable)
  "appeared_characters": [                   // [4] PhotoAppearedCharacter[] (nullable)
    {
      "character_base_master_id": 101,       // [0] long
      "is_main_character": true              // [1] bool
    }
  ]
}
```

- **响应模型**：`CommonResponse.result` = `GeneratePhotoResult`；`present` = `["Photo"]`

### 3.5 `POST /api/Photos/PhotoLevelUp`

- **处理器**：`photos_level_up`（提升指定写真等级）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `LevelUpPhotoPayload`）：

```json
{
  "photo_id": 1,                             // [0] long
  "after_level": 5                           // [1] int
}
```

- **响应模型**：`CommonResponse.result` = `LevelUpPhotoResult`；`present` = `["Photo"]`（仅同步目标 `photo_id`）

```json
{
  "photo_id": 1,                             // [0] long
  "before_level": 1,                         // [1] int
  "after_level": 5                           // [2] int
}
```

### 3.6 `POST /api/Photos/Sell`

- **处理器**：`photos_sell`（批量出售未锁定的写真，每张发放 500 金币 `ThingTypes::Coin(12)`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（通过 `unpack_request(&body)` 直接解包为原始 `long[]` 数组，非包装模型）：

```json
[1, 2, 3]                                    // MessagePack 顶层数组: long[] (待出售的 photo_id 列表)
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Currency", "User"]`（已鉴权时）

### 3.7 `POST /api/Photos/:photo_id/SwitchLock`

- **处理器**：`photos_switch_lock`（切换指定写真 `lock` 布尔状态）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:photo_id`（`i64`）
- **查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Photo"]`（仅同步目标 `photo_id`）

### 3.8 `POST /api/Photo/GetAlbumMainPage`

- **处理器**：`album_main_page`（获取本人或 `targetUserId` 的相册主展示页）
- **鉴权**：可选（Bearer Game JWT；未传 `targetUserId` 时取当前登录用户）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`targetUserId?: string`（目标用户哈希 ID 或数字 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `AlbumPageSearchResult`；`present` = `[]`

```json
{
  "album_page_result": {                     // [0] AlbumPageResult (nullable)
    "album_page_id": 1,                      // [0] long
    "album_id": 1,                           // [1] long
    "level": 1,                              // [2] int
    "page": 1,                               // [3] int
    "edit_type": 1,                          // [4] EditTypes (enum: 1=SimpleEdit, 2=DetailEdit)
    "publishing": true,                      // [5] bool
    "items": [],                             // [6] byte[] (nullable, 布局二进制/JSON数据)
    "album_theme_master_id": 1               // [7] long
  },
  "is_success": true                         // [1] bool
}
```

### 3.9 `POST /api/Photo/AlbumSimpleArranging`

- **处理器**：`album_simple_arranging`（以 `editType = 1 (SimpleEdit)` 保存相册页面布局）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `AlbumArrangingPayload`）：

```json
{
  "publishing": true,                        // [0] bool
  "page": 1,                                 // [1] int (最小钳位为 1)
  "items": [129, 0],                         // [2] byte[] (nullable, 相册布置字节数据)
  "m_album_theme_id": 1                      // [3] long (nullable, 默认 1)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["AlbumPage"]`（已鉴权时）

### 3.10 `POST /api/Photo/AlbumDetailArranging`

- **处理器**：`album_detail_arranging`（以 `editType = 2 (DetailEdit)` 保存相册精细布置）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `AlbumArrangingPayload`，字段同 `3.9`）：

```json
{
  "publishing": true,                        // [0] bool
  "page": 1,                                 // [1] int
  "items": [129, 0],                         // [2] byte[] (nullable)
  "m_album_theme_id": 1                      // [3] long (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["AlbumPage"]`（已鉴权时）

### 3.11 `POST /api/Photo/AlbumReset/:flag`

- **处理器**：`album_reset`（重置第 1 页或全部相册页的 `items`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:flag`（`bool`，是否全部重置）
- **查询参数**：`isAllReset?: bool`（若提供则覆盖 `:flag`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["AlbumPage"]`（已鉴权时）

### 3.12 `POST /api/Photo/SetAlbumPublishing`

- **处理器**：`album_set_publishing`（设置相册公开状态与主展示页编号，同步更新 `Album` 与 `UserProfile.isPublicAlbumMainPage`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `SetAlbumPublishingPayload`）：

```json
{
  "publishing": true,                        // [0] bool (默认 true)
  "publish_page_number": 1                   // [1] int (默认 1)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Album", "UserProfile"]`（已鉴权时）

### 3.13 `POST /api/Photo/SetCharacterBaseTags`

- **处理器**：`photo_set_tags`（为指定写真设置出场角色基础标签 `taggedCharacterBaseMasterIds`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `SetPhotoTagPayload`）：

```json
{
  "photo_id": 1,                             // [0] long
  "character_base_ids": [101, 102]           // [1] long[] (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Photo"]`（仅同步目标 `photo_id`）

### 3.14 `POST /api/Photo/Preset/Change/:order`

- **处理器**：`album_preset_change`（切换当前生效的相册预设序号 `Album.currentPresetOrder`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:order`（`i64`）
- **查询参数**：`presetOrder?: i64`（若提供则覆盖 `:order`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Album"]`（已鉴权时）

### 3.15 `POST /api/Photo/Preset/SetName/:order`

- **处理器**：`album_preset_set_name`（设置指定序号相册预设的名称，含敏感词校验）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:order`（`i64`）
- **查询参数**：`presetOrder?: i64`（若提供则覆盖 `:order`）
- **请求体**（通过 `unpack_request(&body)` 直接解包为原始 `string`，非包装模型）：

```json
"My Favorite Preset"                         // MessagePack 顶层字符串: string (若非字符串则默认 "Preset {order}")
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`（敏感词触发返回 `is_success: false`）；`present` = `["AlbumPreset"]`

### 3.16 `POST /api/Photo/AbilityVarietyUp`

- **处理器**：`photo_ability_variety_up`（消耗 1 个指定道具提升写真能力槽位/种类）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `AbilityVarietyUpPayload`）：

```json
{
  "photo_id": 1,                             // [0] long
  "variety_to": 2,                           // [1] int
  "item_master_id": 50010                    // [2] long (大于 0 时消耗 1 个道具)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Photo", "Item"]`

### 3.17 `POST /api/Photo/ChangePhotoAbility`

- **处理器**：`photo_change_ability`（消耗 1 个道具并更新 `Photo.photoEffectMasterId`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `ChangePhotoAbilityPayload`）：

```json
{
  "photo_id": 1,                             // [0] long
  "item_master_id": 50011,                   // [1] long (大于 0 时消耗 1 个道具)
  "photo_effect_type_group_master_id": 10    // [2] long (默认 1)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Photo", "Item"]`

### 3.18 `POST /api/Photo/IncreaseAcquirablePhotoLimit`

- **处理器**：`photo_increase_limit`（花费 50 星石扩充写真持有上限，每阶段增加 50 格）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`toPhase?: i64`（目标扩充阶段，默认 `1`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Limit", "Currency"]`

### 3.19 `POST /api/Photo/WatchMusicVideo`

- **处理器**：`photo_watch_mv`（记录已观看 MV，写入 `MusicVideo` 用户对象）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`mMusicVideoId?: i64`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["MusicVideo"]`（提供 `mMusicVideoId` 且已鉴权时）

### 3.20 `POST /api/Photo/WatchTheaterStory`

- **处理器**：`photo_watch_theater`（记录已观看剧场故事，写入 `TheaterStory` 用户对象）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`mTheaterStoryId?: i64`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["TheaterStory"]`（提供 `mTheaterStoryId` 且已鉴权时）


---

## 4. 试镜、活动、轮盘、闪购、内购与联赛（`events_leagues_routes.rs`，68 路由）

定义于 `rust/sod-core/src/server/routes/events_leagues_routes.rs`，覆盖 **试镜（3）**、**活动与小游戏（51）**、**轮盘/闪购/内购（5）** 与 **联赛/TripleCast（9）**。

Query 结构 `EventQuery` 字段：`mEventId?: i64`、`mStoryEventId?: i64`、`mTotalPointEventId?: i64`、`eventMasterId?: i64`、`campType?: i64`、`mRouletteId?: i64`、`rollCount?: i64`。

### 4.1 试镜 Auditions（3 路由）

#### 4.1.1 `GET /api/Auditions/:id`
- **处理器**：`audition_info`（查询指定试镜关卡的通关编队记录，最多 20 条）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:id`（`i64`，`audition_id`）
- **查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `AuditionClearedInformationResult`；`present` = `[]`

```json
{
  "parties_phases": [                        // [0] AuditionClearedInformationParties[] (nullable)
    {
      "parties": [                           // [0] AuditionClearParty[] (nullable)
        {
          "id_": 1,                          // [0] long
          "score": 1250000,                  // [1] long
          "difficulty": 4,                   // [2] MusicDifficulties (enum)
          "slots": [],                       // [3] AuditionClearPartySlot[] (nullable)
          "user_name": "Actor",              // [4] string (nullable)
          "rate_grade": 9,                   // [5] AchievementRateGrades (enum)
          "player_rank": "50",               // [9] string (nullable)
          "leader_position": 1               // [10] int
        }
      ],
      "cleared_phase": 1                     // [1] byte
    }
  ]
}
```

#### 4.1.2 `GET /api/Auditions/:id/HighScoreParty`
- **处理器**：`audition_high_score_party`（获取试镜关卡最高分通关编队）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:id`（`i64`，`audition_id`）
- **查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `AuditionClearParty`（无记录时返回 `slots: []`）；`present` = `[]`

#### 4.1.3 `POST /api/Auditions/:id/CopyTo/:pid`
- **处理器**：`audition_copy_to`（将最高分编队的 `leader_position` 复制到指定队伍 `:pid`）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径参数**：`:id`（`i64`，`audition_id`）、`:pid`（`i64`，`party_id`）
- **查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Party", "PartySlot"]`（`Party` 仅同步 `:pid`）

---

### 4.2 活动与小游戏 Events（51 路由）

#### 4.2.1 `GET /api/Events/GetAvailableEvents`
- **处理器**：`available_events`（返回当前处于开放时间窗口内的自定义/开放活动 `EventMaster` 列表）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `EventMaster[]`（数组）；`present` = `[]`

```json
[
  {
    "id_": 1001,                             // [0] long
    "event_type": 20,                        // [1] EventTypes (enum: 20=StoryEvent 等)
    "start_date": 1734249600000000,          // [2] DateTime (微秒)
    "end_date": 1734854400000000,            // [3] DateTime
    "force_end_date": 1734854400000000,      // [4] DateTime
    "name": "Custom Story Event",            // [5] string (nullable)
    "is_aside_live_button": false,           // [6] bool
    "event_point_item_master_id": 0,         // [7] long (nullable)
    "bonus_attribute": 1,                    // [8] Attributes (nullable enum)
    "bonus_category_master_id10": 0,         // [9] long (nullable)
    "bonus_category_master_id20": 0,         // [10] long (nullable)
    "bonuses": [],                           // [11] EventBonusMaster[] (nullable)
    "point_rewards": [],                     // [12] EventPointRewardMaster[] (nullable)
    "ranking_rewards": [],                   // [13] EventRankingRewardMaster[] (nullable)
    "exchange_shop_master_id": 0,            // [14] long (nullable)
    "aside_live_button_type": 0,             // [15] AsideLiveButtonTypes (enum)
    "secondary_bonus_attribute": 0           // [16] Attributes (nullable enum)
  }
]
```

#### 4.2.2 `POST /api/Events/GetEventTopRanking`
- **处理器**：`event_raw_ranking`（通用活动总榜，最多前 50 名）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`mEventId?: i64` / `mStoryEventId?: i64` / `eventMasterId?: i64`（按顺序取首个非空，默认 `1`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

```json
{
  "raw_ranking": [                           // [0] RawRanking[] (nullable)
    {
      "rank": 1,                             // [0] int
      "point": 50000,                        // [1] int
      "user_id": "USER_HASH",                // [2] string (nullable)
      "group_value": 0                       // [3] int
    }
  ],
  "user_profiles": [                         // [1] UserProfile[] (nullable)
    {
      "id_": 1,                              // [0] long
      "name": "Actor",                       // [1] string (nullable)
      "introduction": "",                    // [2] string (nullable)
      "main_u_character_id": 0,              // [3] long
      "m_nameplate_id": null,                // [4] long (nullable)
      "m_name_color_id": 1,                  // [5] long
      "m_trophy_id1": null,                  // [6] long (nullable)
      "m_trophy_id2": null,                  // [7] long (nullable)
      "m_trophy_id3": null,                  // [8] long (nullable)
      "player_rate": 0.0,                    // [9] double
      "is_public_player_rate": true,         // [11] bool
      "league_class": 1,                     // [12] LeagueClassTypes (enum)
      "total_sp_count": 0,                   // [13] int
      "is_public_album_main_page": true,     // [14] bool
      "m_nameplate_detail_id": null,         // [15] long (nullable)
      "main_character_master_id": 110010,    // [16] long
      "display_awakening_status": false,     // [17] bool
      "is_public_activity_log": true,        // [18] bool
      "name_base_color_master_id": 1,        // [19] long
      "icon_frame_master_id": 0,             // [20] long
      "home_skin_master_id": 1               // [21] long
    }
  ]
}
```

#### 4.2.3 `POST /api/Events/GetEventNearRanking`
- **处理器**：`event_raw_ranking`（通用活动附近排名，逻辑同 `4.2.2`）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mEventId?`, `mStoryEventId?`, `eventMasterId?`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.4 `POST /api/Events/GetEventBorderRanking`
- **处理器**：`event_raw_ranking`（通用活动档线排名，逻辑同 `4.2.2`）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mEventId?`, `mStoryEventId?`, `eventMasterId?`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.5 `POST /api/Events/GetEventFriendRanking`
- **处理器**：`event_raw_ranking`（通用活动好友排名，逻辑同 `4.2.2`）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mEventId?`, `mStoryEventId?`, `eventMasterId?`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.6 `POST /api/Events/GetEventCircleRanking`
- **处理器**：`event_raw_ranking`（通用活动剧团排名，逻辑同 `4.2.2`）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mEventId?`, `mStoryEventId?`, `eventMasterId?`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.7 `POST /api/Events/GetEventMyRanking`
- **处理器**：`event_my_ranking`（查询本人活动积分与排名）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **查询参数**：`mEventId?: i64` / `mStoryEventId?: i64`（默认 `1`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRanking`；`present` = `[]`

```json
{
  "rank": 1,                                 // [0] int
  "point": 50000,                            // [1] int
  "user_id": "USER_HASH",                    // [2] string (nullable)
  "group_value": 0                           // [3] int
}
```

#### 4.2.8 `POST /api/Events/GetStoryEventTopRanking/:id`
- **处理器**：`event_raw_ranking_path`（剧情活动总榜）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，活动 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.9 `POST /api/Events/GetStoryEventNearRanking/:id`
- **处理器**：`event_raw_ranking_path`（剧情活动附近排名）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.10 `POST /api/Events/GetStoryEventBorderRanking/:id`
- **处理器**：`event_raw_ranking_path`（剧情活动档线排名）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.11 `POST /api/Events/GetStoryEventFriendRanking`
- **处理器**：`event_raw_ranking`（剧情活动好友排名）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mEventId?`, `mStoryEventId?`, `eventMasterId?`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.12 `POST /api/Events/GetStoryEventCircleRanking`
- **处理器**：`event_raw_ranking`（剧情活动剧团排名）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mEventId?`, `mStoryEventId?`, `eventMasterId?`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.13 `POST /api/Events/GetStoryEventMyRanking/:id`
- **处理器**：`event_my_ranking_path`（剧情活动个人排名）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRanking`；`present` = `[]`

#### 4.2.14 `POST /api/Events/GetStoryEventHighScoreTopRanking/:id`
- **处理器**：`event_highscore_ranking`（剧情活动高分榜）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawHighScoreRankingResult`（字段 `[0] raw_ranking`, `[1] high_score_parties`, `[2] high_score_buffs`, `[3] user_profiles`，当前返回空数组）；`present` = `[]`

#### 4.2.15 `POST /api/Events/GetStoryEventCircleMissionProgresses/:id`
- **处理器**：`event_story_circle_progress`（剧情活动剧团合作任务进度）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `StoryEventMissionCircleProgressResult`（`{ "is_success": true, "progresses": [] }`）；`present` = `[]`

#### 4.2.16 `POST /api/Events/ReceiveStoryEventCircleMissionAllRewards/:id`
- **处理器**：`event_receive_empty_things_path`（一键领取剧情活动剧团任务奖励）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `ReceivedThing[]`（空数组 `[]`）；`present` = `[]`

#### 4.2.17 `POST /api/Events/ReceiveStoryEventCircleMissionReward/:id/:rid`
- **处理器**：`event_receive_single_thing`（领取单个剧情活动剧团任务奖励）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`）、`:rid`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `ReceivedThing`（空对象序列化）；`present` = `[]`

#### 4.2.18 `POST /api/Events/GetTotalPointEventInformation`
- **处理器**：`event_total_point_info`（查询累积积分活动当前累计积分）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **查询参数**：`mTotalPointEventId?: i64`（默认 `1`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `TotalPointEventInformationResult`（`{ "current_total_point": 0 }`）；`present` = `[]`

#### 4.2.19 `POST /api/Events/GetTotalPointEventTopRanking`
- **处理器**：`event_total_point_ranking`（累积积分活动总榜）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mTotalPointEventId?: i64`（默认 `1`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `TotalPointEventRankingResult`（`[0] raw_ranking: RawRankingWithLongPoint[]`, `[1] user_profiles: UserProfile[]`）；`present` = `[]`

#### 4.2.20 `POST /api/Events/GetTotalPointEventNearRanking`
- **处理器**：`event_total_point_ranking` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mTotalPointEventId?: i64` | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `TotalPointEventRankingResult`；`present` = `[]`

#### 4.2.21 `POST /api/Events/GetTotalPointEventFriendRanking`
- **处理器**：`event_total_point_ranking` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mTotalPointEventId?: i64` | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `TotalPointEventRankingResult`；`present` = `[]`

#### 4.2.22 `POST /api/Events/GetTotalPointEventCircleRanking`
- **处理器**：`event_total_point_ranking` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **查询参数**：`mTotalPointEventId?: i64` | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `TotalPointEventRankingResult`；`present` = `[]`

#### 4.2.23 `POST /api/Events/ReceiveTotalPointEventReward`
- **处理器**：`event_receive_total_point`（结算并下发累积积分活动未领奖励至礼物箱 `Inbox`）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **查询参数**：`mTotalPointEventId?: i64`（默认 `1`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `ReceivedThing[]`（`[]`）；`present` = `["Inbox"]`（已鉴权时）

#### 4.2.24 `GET /api/Events/CharacterPoint/GetInformation/:id`
- **处理器**：`event_char_point_info`（角色应援积分活动详情）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，活动 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CharacterPointEventInformationResult`；`present` = `[]`

```json
{
  "current_total_point": 12000,              // [0] long
  "overall_rank": 1,                         // [1] int (nullable)
  "character_rank": 1                        // [2] int (nullable)
}
```

#### 4.2.25 `GET /api/Events/CharacterPoint/GetOverallTopRanking/:id`
- **处理器**：`event_char_point_ranking` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CharacterPointEventRankingResult`（`[0] raw_ranking: RawRankingWithLongPoint[]`, `[1] user_profiles: UserProfile[]`）；`present` = `[]`

#### 4.2.26 `GET /api/Events/CharacterPoint/GetCharacterTopRanking/:id`
- **处理器**：`event_char_point_ranking` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CharacterPointEventRankingResult`；`present` = `[]`

#### 4.2.27 `GET /api/Events/CharacterPoint/GetCharacterNearRanking/:id`
- **处理器**：`event_char_point_ranking` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CharacterPointEventRankingResult`；`present` = `[]`

#### 4.2.28 `GET /api/Events/CharacterPoint/GetCharacterBorderRanking/:id`
- **处理器**：`event_char_point_ranking` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CharacterPointEventRankingResult`；`present` = `[]`

#### 4.2.29 `POST /api/Events/CharacterPoint/SetCharacter/:eid/:bid`
- **处理器**：`event_char_point_set_char`（选择当前应援角色基础 ID `:bid`）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:eid`（`i64`，活动 ID）、`:bid`（`i64`，`characterBaseMasterId`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["CharacterPointEvent"]`（已鉴权时）

#### 4.2.30 `POST /api/Events/CharacterPoint/ReadTips/:id`
- **处理器**：`event_read_tips`（标记活动提示已读）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，活动 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Event"]`（已鉴权时）

#### 4.2.31 `GET /api/Events/CircleEvent/Information/:id`
- **处理器**：`event_circle_info`（查询剧团活动详情）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，活动 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleEventInformationResult`；`present` = `[]`

```json
{
  "circle_point": 15000,                     // [0] long (nullable)
  "user_point": 15000,                       // [1] long
  "last_received_circle_point": 0,           // [2] long
  "mission_refresh_count": 0,                // [3] int
  "progresses": []                           // [4] CircleEventCircleMissionProgress[] (nullable)
}
```

#### 4.2.32 `GET /api/Events/CircleEvent/Raking/Border/:id`
- **处理器**：`event_circle_ranking`（剧团活动档线榜；路径保留客户端原始拼写 `Raking`）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleEventRanking`（`[0] circle_raw_rankings: CircleRawRanking[]`, `[1] circle_profiles: CircleProfile[]`）；`present` = `[]`

#### 4.2.33 `GET /api/Events/CircleEvent/Raking/Circle/:id`
- **处理器**：`event_circle_ranking`（剧团活动剧团榜；保留 `Raking` 拼写）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleEventRanking`；`present` = `[]`

#### 4.2.34 `GET /api/Events/CircleEvent/Raking/Near/:id`
- **处理器**：`event_circle_ranking`（剧团活动附近榜；保留 `Raking` 拼写）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `CircleEventRanking`；`present` = `[]`

#### 4.2.35 `POST /api/Events/CircleEvent/ReceiveCirclePointReward/:id`
- **处理器**：`event_receive_empty_things_path`（领取剧团活动积分奖励）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `ReceivedThing[]`（`[]`）；`present` = `[]`

#### 4.2.36 `POST /api/Events/CircleEvent/ResetMissionCount/:id`
- **处理器**：`bool_ok_path`（重置剧团活动任务刷新次数）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

#### 4.2.37 `POST /api/Events/GetEventCampTopRanking/:id`
- **处理器**：`event_raw_ranking_path` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.38 `POST /api/Events/GetEventCampNearRanking/:id`
- **处理器**：`event_raw_ranking_path` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.39 `POST /api/Events/GetEventCampBorderRanking/:id`
- **处理器**：`event_raw_ranking_path` | **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RawRankingResult`；`present` = `[]`

#### 4.2.40 `GET /api/Events/GetEventCampMyRanking/:id`
- **处理器**：`event_camp_my_ranking`（阵营活动个人排名与阵营总分）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `StoryEventCampInfo`；`present` = `[]`

```json
{
  "raw_ranking": {                           // [0] RawRanking (nullable)
    "rank": 1,                               // [0] int
    "point": 5000,                           // [1] int
    "user_id": "USER_HASH",                  // [2] string (nullable)
    "group_value": 0                         // [3] int
  },
  "camp1_total_point": 5000,                 // [1] long
  "camp2_total_point": 0                     // [2] long
}
```

#### 4.2.41 `POST /api/Events/Camp/Select`
- **处理器**：`event_camp_select`（选择阵营活动所属阵营）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **查询参数**：`eventMasterId?: i64`（默认 `1`）、`campType?: i64`（默认 `1`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["EventCamp"]`（已鉴权时）

#### 4.2.42 `POST /api/Events/BoxGacha/Roll/:detail_id`
- **处理器**：`event_box_gacha_roll`（抽取活动箱池，扣除 `EventBoxGachaMaster` 所需道具并发放奖励）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:detail_id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `EventBoxGachaRollResult`；`present` = `["Currency", "Item"]`

```json
{
  "received_things": [                       // [0] ReceivedThing[] (nullable)
    {
      "type": 12,                            // [0] ThingTypes (enum)
      "id_": 0,                              // [1] long (nullable)
      "quantity": 500,                       // [2] int
      "original_type": null,                 // [3] ThingTypes (nullable)
      "original_id": null,                   // [4] long (nullable)
      "after_phase": null,                   // [5] int (nullable)
      "sent_inbox": false                    // [6] bool
    }
  ],
  "has_reset": false,                        // [1] bool
  "drawn_event_box_gacha_box_thing_master_ids": [101] // [2] long[] (nullable)
}
```

#### 4.2.43 `POST /api/Events/BoxGacha/Reset/:box_id`
- **处理器**：`event_box_gacha_reset`（重置活动箱池并递增 `EventBoxGacha.currentBoxCount`）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:box_id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["EventBoxGacha"]`

#### 4.2.44 `POST /api/Events/DugongRun/:course_id/Clear/:clear_type`
- **处理器**：`event_dugong_clear`（结算 DugongRun 活动关卡并发放 50 免费星石）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:course_id`（`i64`）、`:clear_type`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `ReceivedThing[]`（数组）；`present` = `["DugongRun", "Currency"]`

#### 4.2.45 `GET /api/Events/Concours`
- **处理器**：`event_concours`（查询竞赛活动状态与累计点数）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `ConcoursInfomationResult`（`[0] details: ConcoursDetailInformationResult[]`, `[1] current_point: int`）；`present` = `[]`

#### 4.2.46 `POST /api/Events/TournamentQualifying/Information/:id`
- **处理器**：`event_tournament_info`（获取锦标赛预选赛参赛码 `TQ-{uid}`）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `TournamentQualifyingInformationResult`（`[0] entry_code: string`）；`present` = `[]`

#### 4.2.47 `POST /api/Events/TrialPartyEvent/EditParty`
- **处理器**：`event_trial_edit_party`（编辑试炼活动关卡编队）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径 / 查询参数**：无
- **请求体**（解码模型 `EditTrialPartyEventStagePartyPayload`）：

```json
{
  "trial_party_event_stage_master_id": 1001, // [0] long (默认 1)
  "slots": [                                 // [1] EditTrialPartyEventStagePartyPayloadSlot[] (nullable)
    {
      "position": 1,                         // [0] int
      "trial_party_character_master_id": 110010, // [1] long
      "trial_party_poster_master_id": 210010,    // [2] long (nullable)
      "trial_party_accessory_master_id": 310010  // [3] long (nullable)
    }
  ],
  "leader_position": 1                       // [2] int (默认 1)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["TrialPartyEventStageParty"]`

#### 4.2.48 `POST /api/Events/GrowStoryEventHighScoreBuffSetting/:eid/:bid/:lv`
- **处理器**：`event_grow_buff`（设置育成剧情活动高分 Buff 等级）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:eid`（`i64`）、`:bid`（`i64`，Buff Setting Master ID）、`:lv`（`i64`，等级）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["StoryEventHighScoreBuffSetting"]`

#### 4.2.49 `POST /api/Events/ReadTips/:id`
- **处理器**：`event_read_tips`（标记 `Event.readTips = true`）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，活动 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Event"]`

#### 4.2.50 `POST /api/Events/ReadSpecialEventTips`
- **处理器**：`event_read_special_tips`（标记特殊活动提示已读）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径 / 查询参数**：无 | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

#### 4.2.51 `POST /api/NoneStoryEvents/ReadTips/:id`
- **处理器**：`event_read_tips`（标记非剧情活动提示已读，逻辑同 `4.2.49`）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`） | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `["Event"]`

---

### 4.3 轮盘、闪购与内购（5 路由）

#### 4.3.1 `POST /api/Roulettes/Roll`
- **处理器**：`roulette_roll`（转动幸运轮盘 `rollCount` 次，每次发放 50 免费星石）
- **鉴权**：可选（Bearer Game JWT；已登录时写入星石奖励）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`mRouletteId?: i64`（默认 `1`）、`rollCount?: i64`（默认 `1`，钳位 `1..=10`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `RouletteRollResult`；`present` = `[]`

```json
{
  "roll_results": [                          // [0] RollResult[] (nullable)
    {
      "roll_order": 1,                       // [0] int
      "selected_slot": 4,                    // [1] int (1..=6 随机)
      "roulette_prize_master_id": 1          // [2] long
    }
  ]
}
```

#### 4.3.2 `POST /api/FlashSale/Check`
- **处理器**：`flash_sale_check`（检查限时特惠弹窗阶段，当前返回空数组）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径 / 查询参数**：无 | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `FlashSaleStage[]`（`[]`）；`present` = `[]`

#### 4.3.3 `POST /api/FlashSale/ReadFlashSaleStage`
- **处理器**：`flash_sale_read_stage`（批量将指定 `FlashSaleStage` 标记为 `isRead: true`）
- **鉴权**：必需（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径 / 查询参数**：无
- **请求体**（解码模型 `FlashSaleReadStagePayload`）：

```json
{
  "read_flash_sale_stage_ids": [1, 2]        // [0] long[] (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

#### 4.3.4 `POST /api/Payments/process/appstore`
- **处理器**：`payment_process_appstore`（App Store 内购票据处理，私服模拟发放 100 星石并返回成功）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径 / 查询参数**：无
- **请求体**（解码模型 `RegisterAppStorePaymentPayload`）：

```json
{
  "receipt_base64": "MII..."                 // [0] string (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `ProcessPaymentResult`（`1=Success`）；`present` = `[]`

```json
{
  "result": 1                                // [0] ProcessPaymentTransactionResult (enum)
}
```

#### 4.3.5 `POST /api/Payments/process/googleplay`
- **处理器**：`payment_process_googleplay`（Google Play 内购凭据处理，私服模拟发放 100 星石并返回成功）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径 / 查询参数**：无
- **请求体**（解码模型 `RegisterGooglePlayPaymentPayload`）：

```json
{
  "json_": "{\"orderId\":\"GPA.1234\"}"      // [0] string (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `ProcessPaymentResult`（`result: 1`）；`present` = `[]`

---

### 4.4 联赛与 TripleCast（9 路由）

#### 4.4.1 `GET /api/Leagues`
- **处理器**：`leagues_receive_rewards`（领取联赛赛季结算奖励）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径 / 查询参数**：无 | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `LeagueReceiveResults`；`present` = `[]`

```json
{
  "class_reward_received_things": [],        // [0] ReceivedThing[] (nullable)
  "class_reward_type": 0,                    // [1] LeagueClassChangeTypes (enum: 0=None, 1=Up, 2=Keep, 3=Down)
  "first_achieve_received_things": [],       // [2] ReceivedThing[] (nullable)
  "group_rank_received_things": [],          // [3] ReceivedThing[] (nullable)
  "is_first_time_enrolled_class": false,     // [4] bool
  "all_class_global_rank_received_things": [] // [5] ReceivedThing[] (nullable)
}
```

#### 4.4.2 `GET /api/Leagues/GetLeagueInfo`
- **处理器**：`leagues_top_menu`（获取当前激活联赛信息并确保用户 `LeagueBasic` 存在）
- **鉴权**：可选（Bearer Game JWT；已登录时同步 `LeagueBasic`） | **Body Limit**：2 MiB
- **路径 / 查询参数**：无 | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `LeagueTopMenuInformationResult`；`present` = `["LeagueBasic"]`（已鉴权时）

```json
{
  "display_start_at": 1734163200000000,      // [0] DateTime
  "counting_start_at": 1734768000000000,     // [1] DateTime
  "display_end_at": 1734854400000000,        // [2] DateTime
  "music_master_id": 10068,                  // [3] long
  "league_group_ranking": 1,                 // [6] int
  "up_class_border_score": 100000,           // [8] long (nullable)
  "up_class_border_ranking": 5,              // [9] int (nullable)
  "keep_class_border_score": 50000,          // [10] long (nullable)
  "keep_class_border_ranking": 10,           // [11] int (nullable)
  "group_lowest_rank": 20,                   // [12] int (nullable)
  "is_participated": true,                   // [13] bool
  "enrolled_group_number": 1                 // [14] int (nullable)
}
```

#### 4.4.3 `POST /api/Leagues/TopMenuInformation`
- **处理器**：`leagues_top_menu`（`GET /api/Leagues/GetLeagueInfo` 对应的 `POST` 入口）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径 / 查询参数**：无 | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `LeagueTopMenuInformationResult`；`present` = `["LeagueBasic"]`（已鉴权时）

#### 4.4.4 `POST /api/Leagues/GlobalRanking/:id`
- **处理器**：`leagues_global_ranking`（查询指定赛季 `:id` 的联赛全球排行榜，最多 50 名）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，`season_id`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `LeaguePartyAndRankingResult[]`（数组）；`present` = `[]`

```json
[
  {
    "rank": 1,                               // [0] int (nullable)
    "user_id": "USER_HASH",                  // [1] string (nullable)
    "best_score": 1500000,                   // [2] long
    "league_master_id": 1,                   // [3] long
    "class_type": 1,                         // [4] LeagueClassTypes (enum)
    "user_name": "Actor",                    // [5] string (nullable)
    "acting_ability": 10000,                 // [6] int
    "slots": [],                             // [7] LeaguePartySlotResult[] (nullable)
    "difficulty": 4                          // [8] MusicDifficulties (enum: 4=Stella)
  }
]
```

#### 4.4.5 `POST /api/Leagues/GroupRanking/:id/:gid`
- **处理器**：`leagues_group_ranking`（查询联赛分组榜，内部复用 `leagues_global_ranking`）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，`season_id`）、`:gid`（`i64`，分组 ID）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `LeaguePartyAndRankingResult[]`；`present` = `[]`

#### 4.4.6 `GET /api/TripleCast`
- **处理器**：`leagues_receive_rewards`（领取 TripleCast 结算奖励，复用 `LeagueReceiveResults`）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径 / 查询参数**：无 | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `LeagueReceiveResults`；`present` = `[]`

#### 4.4.7 `POST /api/TripleCast/TopMenuInformation`
- **处理器**：`triple_cast_top_menu`（获取 TripleCast 主菜单信息并同步 `TripleCastBasic`）
- **鉴权**：可选（Bearer Game JWT） | **Body Limit**：2 MiB
- **路径 / 查询参数**：无 | **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `LeagueTopMenuInformationResult`；`present` = `["TripleCastBasic"]`（已鉴权时）

#### 4.4.8 `POST /api/TripleCast/GlobalRanking/:id`
- **处理器**：`tc_ranking`（查询 TripleCast `:id` 全球排行榜，最多 50 名）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，`tc_id`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `TripleCastPartyAndRankingResult[]`（数组）；`present` = `[]`

```json
[
  {
    "rank": 1,                               // [0] int (nullable)
    "user_id": "USER_HASH",                  // [1] string (nullable)
    "best_score": 3200000,                   // [2] long
    "triple_cast_master_id": 1,              // [3] long
    "class_type": 1,                         // [4] LeagueClassTypes (enum)
    "difficulty": 4,                         // [5] MusicDifficulties (enum)
    "user_name": "Actor",                    // [6] string (nullable)
    "parties": []                            // [7] TripleCastPartyResult[] (nullable)
  }
]
```

#### 4.4.9 `POST /api/TripleCast/GroupRanking/:id`
- **处理器**：`tc_ranking`（查询 TripleCast 分组排行榜，逻辑同 `4.4.8`）
- **鉴权**：无需鉴权 | **Body Limit**：2 MiB
- **路径参数**：`:id`（`i64`，`tc_id`）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `TripleCastPartyAndRankingResult[]`；`present` = `[]`


---

## 5. 多人房间管理与通用兜底（`social_and_extra_routes.rs`，12 路由）

定义于 `rust/sod-core/src/server/routes/social_and_extra_routes.rs`，管理多人协力房间（MultiRooms）的创建、搜索、加入、邀请、退出、解散，以及所有未匹配 `/api/*` 路径的通用兜底与上游转发。

Query 结构 `MultiRoomQuery` 字段：`hashedMultiRoomId?: string`、`HashedRoomId?: string`、`LiveMasterId?: i64`。

### 5.1 `GET /api/MultiRooms`

- **处理器**：`multi_rooms_list`（列出所有未结束的多人房间）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `MultiRoomInformationResult[]`（数组）；`present` = `[]`

```json
[
  {
    "hashed_multi_room_id": "MR12345678",    // [0] string (nullable)
    "room_name": "Multi Room",               // [1] string (nullable)
    "play_mode": 1,                          // [2] MultiRoomPlayModes (enum: 0=AchievementRate, 1=Score)
    "joined_member_count": 1,                // [3] int
    "can_join_max_member": 4,                // [4] int
    "start_date": 1734249600000000,          // [5] DateTime (微秒时间戳)
    "end_date": 1734854400000000,            // [6] DateTime
    "live_master_id1": 1001,                 // [7] long
    "live_master_id2": 0,                    // [8] long (nullable)
    "live_master_id3": 0,                    // [9] long (nullable)
    "has_password": false                    // [10] bool
  }
]
```

### 5.2 `GET /api/MultiRooms/Search`

- **处理器**：`multi_rooms_search`（按房间哈希 ID 或曲目 `LiveMasterId` 筛选公开多人房间）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`HashedRoomId?: string`（精确匹配 `room_id`）、`LiveMasterId?: i64`（匹配 `live_master_id1..3` 任一）
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `MultiRoomInformationResult[]`；`present` = `[]`

### 5.3 `GET /api/MultiRoom/GetSearchMultiRooms`

- **处理器**：`multi_rooms_search`（`/api/MultiRooms/Search` 别名，注意路径单数 `MultiRoom`）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`HashedRoomId?: string`、`LiveMasterId?: i64`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `MultiRoomInformationResult[]`；`present` = `[]`

### 5.4 `POST /api/MultiRooms/Create`

- **处理器**：`multi_rooms_create`（创建多人房间并将创建者设为 1 号成员）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `CreateMultiRoomPayload`）：

```json
{
  "room_name": "Multi Room",                 // [0] string (nullable, 默认 "Multi Room")
  "password": "",                            // [1] string (nullable, 默认 "")
  "can_join_max_member": 4,                  // [2] int (默认 4)
  "start_date": 1734249600000000,            // [3] DateTime (默认当前时间)
  "end_date": 1734854400000000,              // [4] DateTime (默认当前时间 + 7 天)
  "play_mode": 1,                            // [5] MultiRoomPlayModes (enum, 默认 1=Score)
  "live_master_id1": 1001,                   // [6] long (默认 0)
  "live_master_id2": 0,                      // [7] long (nullable, 默认 0)
  "live_master_id3": 0                       // [8] long (nullable, 默认 0)
}
```

- **响应模型**：`CommonResponse.result` = `MultiRoomCreateResult`；`present` = `[]`

```json
{
  "hashed_multi_room_id": "MR12345678",      // [0] string (nullable)
  "room_detail": {                           // [1] MultiRoomDetailResult (nullable)
    "multi_room_information_result": {       // [0] MultiRoomInformationResult
      "hashed_multi_room_id": "MR12345678",  // [0] string
      "room_name": "Multi Room",             // [1] string
      "play_mode": 1,                        // [2] MultiRoomPlayModes
      "joined_member_count": 1,              // [3] int
      "can_join_max_member": 4,              // [4] int
      "start_date": 1734249600000000,        // [5] DateTime
      "end_date": 1734854400000000,          // [6] DateTime
      "live_master_id1": 1001,               // [7] long
      "live_master_id2": 0,                  // [8] long (nullable)
      "live_master_id3": 0,                  // [9] long (nullable)
      "has_password": false                  // [10] bool
    },
    "multi_room_rankings": [],               // [1] MultiRoomRanking[] (nullable)
    "is_finished": false,                    // [2] bool
    "password": ""                           // [3] string (nullable)
  }
}
```

### 5.5 `POST /api/MultiRooms/Detail`

- **处理器**：`multi_rooms_detail`（查询指定多人房间详情）
- **鉴权**：无需鉴权
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`hashedMultiRoomId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `MultiRoomDetailResult`；`present` = `[]`

### 5.6 `POST /api/MultiRooms/Join`

- **处理器**：`multi_rooms_join`（校验房间密码并加入房间成员列表）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**（解码模型 `JoinMultiRoomPayload`）：

```json
{
  "hashed_room_id": "MR12345678",            // [0] string (nullable)
  "password": ""                             // [1] string (nullable)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`；`present` = `[]`

### 5.7 `POST /api/MultiRooms/Invited`

- **处理器**：`multi_rooms_invited`（查询当前玩家收到的多人房间邀请列表）
- **鉴权**：必需（Bearer Game JWT；未鉴权按 `uid=0` 返回空数组）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `MultiRoomInvitedResult[]`（数组）；`present` = `[]`

```json
[
  {
    "owner_user_name": "Actor",              // [0] string (nullable)
    "multi_room_information_result": {       // [1] MultiRoomInformationResult (nullable)
      "hashed_multi_room_id": "MR12345678",
      "room_name": "Multi Room",
      "play_mode": 1,
      "joined_member_count": 1,
      "can_join_max_member": 4,
      "start_date": 1734249600000000,
      "end_date": 1734854400000000,
      "live_master_id1": 1001,
      "live_master_id2": 0,
      "live_master_id3": 0,
      "has_password": false
    }
  }
]
```

### 5.8 `POST /api/MultiRooms/Joined`

- **处理器**：`multi_rooms_joined`（查询当前玩家已加入的所有多人房间及本人战绩）
- **鉴权**：必需（Bearer Game JWT；未鉴权按 `uid=0` 返回空数组）
- **Body Limit**：Axum 默认（2 MiB）
- **路径 / 查询参数**：无
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `MultiRoomJoinnedResult[]`（数组，保留客户端原拼写 `Joinned`）；`present` = `[]`

```json
[
  {
    "my_rank": 1,                            // [0] int
    "my_score": 0,                           // [1] long (nullable)
    "my_total_achievement_rate_percent_record": "0", // [2] Decimal (nullable, string)
    "multi_room_information_result": {       // [3] MultiRoomInformationResult (nullable)
      "hashed_multi_room_id": "MR12345678",
      "room_name": "Multi Room",
      "play_mode": 1,
      "joined_member_count": 1,
      "can_join_max_member": 4,
      "start_date": 1734249600000000,
      "end_date": 1734854400000000,
      "live_master_id1": 1001,
      "live_master_id2": 0,
      "live_master_id3": 0,
      "has_password": false
    }
  }
]
```

### 5.9 `POST /api/MultiRooms/Send/Invite`

- **处理器**：`multi_rooms_send_invite`（向目标玩家发送多人房间邀请）
- **鉴权**：必需（Bearer Game JWT；未传 `hashedMultiRoomId` 时匹配 `host_user_id == uid` 的房间）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`hashedMultiRoomId?: string`（可选）
- **请求体**（解码模型 `InviteMultiRoomPayload`）：

```json
{
  "hashed_user_ids": ["FRIEND_HASH_1", "FRIEND_HASH_2"] // [0] string[] (nullable, 哈希 ID 或数字 ID)
}
```

- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 5.10 `POST /api/MultiRooms/Resignation`

- **处理器**：`multi_rooms_resign`（退出指定多人房间）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`hashedMultiRoomId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 5.11 `POST /api/MultiRooms/Release`

- **处理器**：`multi_rooms_release`（解散并删除指定多人房间）
- **鉴权**：必需（Bearer Game JWT）
- **Body Limit**：Axum 默认（2 MiB）
- **查询参数**：`hashedMultiRoomId?: string`
- **请求体**：无请求体
- **响应模型**：`CommonResponse.result` = `BooleanResult`（`{ "is_success": true }`）；`present` = `[]`

### 5.12 `ANY /api/*rest`

- **处理器**：`api_fallback`（所有未匹配的 `/api/*` 路径通用兜底路由）
- **鉴权**：经全局中间件校验后放行（上游转发时透传除 `host` 外的全部请求头）
- **Body Limit**：上游转发模式读取上限 **`16 * 1024 * 1024`（16 MiB）**（`axum::body::to_bytes`）
- **路径参数**：`*rest`（任意剩余路径）
- **请求体**：接受任意原始请求体（上游转发启用时透传原始二进制 `body`；本地兜底时不解析请求体）
- **响应模型**：
  - 若开启 `config.remote_forward.enabled` 或配置了 `config.upstream_api_url`：透明代理至上游 API 并原样透传状态码、响应头与响应体（转发失败返回 `502 Bad Gateway`）。
  - 否则记录警告日志 `Fallback 兜底处理: {method} {path}`，并返回空 `CommonResponse`（`result = Nil`、`faults = []`、`present = []`、`deleted = []`、`notifications = []`）。

---

## 6. 附录：相关枚举（`enums.json`）与同步对象 Union ID（`unions.json`）

### 6.1 关键枚举值速查（`rust/sod-core/assets/schema/enums.json`）

| 枚举名 | 值映射 |
| --- | --- |
| `FriendSearchResultStatus` | `1=Friend`, `2=Request`, `3=None`, `4=User`, `5=ReceivedRequest` |
| `FriendRequestResultStatus` | `1=RequestSuccess`, `2=IsFriends`, `3=IsApplying`, `4=IsMySelf`, `5=DataNotFound`, `6=IsFriendCountLimit` |
| `FriendAcceptResultStatus` | `1=AcceptSuccess`, `2=RequestUserFriendsLimitOver`, `3=AcceptUserFriendsLimitOver`, `4=Canceled` |
| `InvitationCodeResultStatuses` | `0=Success`, `1=InvalidInvitationCode`, `2=OwnInvitationCode`, `3=InviteUserNotFound` |
| `CircleAuthorities` | `0=None_`, `1=Member`, `2=DeputyLeader`, `3=Leader` |
| `CircleAuthorityResultStatus` | `1=PermissionDenied`, `2=DeputyLeaderFullJoin`, `3=ChangeSuccess`, `4=LeaderChangeSuccess`, `5=DataNotFound` |
| `CircleDonateSupportCompanyResult` | `0=Success`, `1=ExceededQuantityReturned`, `99=Error` |
| `CircleResultStatus`（Schema） | `1=RequestIllegal`, `2=LessThanNecessaryRank`, `3=CanJoinCircle`, `4=AlreadyJoinAnyCircle`, `5=AlreadyInvite`, `6=FreeEntry`, `7=AlreadyRequest`, `8=InviteSuccess`, `9=PreRequestSuccess`, `10=RequestSuccess`, `11=ApproveSuccess`, `12=JoinSuccess`, `13=EditSuccess`, `14=CreateSuccess`, `15=ExpulsionSuccess`, `16=ResignationSuccess`, `17=ReleaseSuccess`, `18=Error`, `19=DataNotFound`, `20=SearchSuccess`, `21=CancelSuccess`, `22=RejectSuccess`, `23=NgWord`, `24=MemberAmountUpperLimit`, `25=InvalidParameter`, `26=ReleaseFailureByEvent` |
| `Companies` | `0=None_`, `1=Sirius`, `2=Eden`, `3=Gingaza`, `4=Denki`, `900=LoveLiveSunshine` |
| `EntryTypes` | `0=None_`, `1=Free`, `2=Approval` |
| `SearchCircleMemberConditionTypes` | `0=None_`, `1=OneToFive`, `2=SixToNine` |
| `EditTypes` | `1=SimpleEdit`, `2=DetailEdit` |
| `PhotoRarities` | `1=Rare1`, `2=Rare2`, `3=Rare3`, `4=Rare4`, `5=Rare5` |
| `EventTypes` | `20=StoryEvent`, `21=SpecialEvent`, `22=CharacterBasePoint`, `23=AnotherNotation`, `24=CircleEvent`, `25=RouletteEvent`, `26=CampEvent`, `30=Concert`, `31=CourseMode`, `32=DugongRun`, `33=Trial`, `34=Concours` |
| `Attributes` | `1=Cute`, `2=Cool`, `3=Colorful`, `4=Cheerful` |
| `MusicDifficulties` | `0=None_`, `1=Normal`, `2=Hard`, `3=Extra`, `4=Stella`, `5=Olivier` |
| `LeagueClassTypes` | `0=None_`, `1=Rookie`, `2=Hope`, `3=Cast`, `4=Elite`, `5=Veteran`, `6=Star`, `7=DaiStar` |
| `LeagueClassChangeTypes` | `0=None_`, `1=Up`, `2=Keep`, `3=Down` |
| `ProcessPaymentTransactionResult` | `1=Success`, `2=TemporaryIssuesTryAgain`, `3=Failed`, `4=CouldNotConfirm`, `5=CouldNotAcknowledge`, `6=Pending` |
| `MultiRoomPlayModes` | `0=AchievementRate`, `1=Score` |
| `ThingTypes` | `1=Item`, `2=Character`, `3=Poster`, `4=Accessory`, `5=Costume`, `6=Trophy`, `7=Stamp`, `8=Nameplate`, `9=NameColor`, `10=Bomb`, `11=Note`, `12=Coin`, `13=Jewel`, `14=Music`, `15=Stamina`, `16=Decoration`, `17=AlbumTheme`, `18=NameBaseColor`, `19=IconFrame`, `20=HomeSkin` |

### 6.2 本文档涉及的 `present` 同步对象 Union Key（`rust/sod-core/assets/schema/unions.json`）

| 模型名称 | Union Key | 模型名称 | Union Key |
| --- | --- | --- | --- |
| `User` | `0` | `UserProfile` | `1` |
| `Party` | `6` | `PartySlot` | `7` |
| `Item` | `27` | `Inbox` | `41` |
| `LeagueBasic` | `100` | `StoryEventHighScoreBuffSetting` | `116` |
| `Photo` | `123` | `Album` | `124` |
| `AlbumPage` | `125` | `Currency` | `128` |
| `MusicVideo` | `131` | `TheaterStory` | `132` |
| `Limit` | `138` | `EventBoxGacha` | `141` |
| `CharacterPointEvent` | `144` | `Event` | `156` |
| `TripleCastBasic` | `168` | `AlbumPreset` | `174` |
| `DugongRun` | `177` | `FriendInvitation` | `179` |
| `FriendInvitationMission` | `180` | `TrialPartyEventStageParty` | `186` |
| `UserBlock` | `188` | `EventCamp` | `194` |
