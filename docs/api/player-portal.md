# Player Portal API (`/_player/*`)

> 返回 [API 总览](../API.md)

Player Portal API 服务于统一玩家门户前端（`/`）及玩家自助管理操作，定义于 `rust/sod-core/src/server/player_portal.rs`，共包含 **75 条路由路径**（对应 **77 个 HTTP 操作**，其中 `/_player/me/privacy` 注册了 `GET`/`POST`，`/_player/me/charts/:chart_id/push` 注册了 `POST`/`DELETE`）。

---

## 目录

- [1. 全局中间件、鉴权与错误规范](#1-全局中间件鉴权与错误规范)
- [2. 公开信息与社区展示（Public，15 路由）](#2-公开信息与社区展示public15-路由)
- [3. 游戏图像与 AssetBundle 资源（Assets，5 路由）](#3-游戏图像与-assetbundle-资源assets5-路由)
- [4. 账号认证、邮箱验证、Passkey 与引继登录（Auth & Passkey，15 路由）](#4-账号认证邮箱验证passkey-与引继登录auth--passkey15-路由)
- [5. 游戏账号绑定与引继管理（Bindings，8 路由）](#5-游戏账号绑定与引继管理bindings8-路由)
- [6. 个人中心与玩家自助（Me，18 路由 / 20 操作）](#6-个人中心与玩家自助me18-路由--20-操作)
- [7. 好友与黑名单管理（Friends，10 路由）](#7-好友与黑名单管理friends10-路由)
- [8. 开发者自助平台（Developer，4 路由）](#8-开发者自助平台developer4-路由)

---

## 1. 全局中间件、鉴权与错误规范

### 1.1 `portal_cors_and_gate` 中间件

所有 `/_player/*` 路由均挂载 `portal_cors_and_gate` 中间件：

- **CORS 响应头**（所有响应及 `OPTIONS` 预检请求均附加）：
  - `Access-Control-Allow-Origin: *`
  - `Access-Control-Allow-Methods: GET, POST, PATCH, DELETE, OPTIONS`
  - `Access-Control-Allow-Headers: Content-Type, Authorization`
  - `Access-Control-Expose-Headers: Content-Disposition, Content-Length`
  - `OPTIONS` 请求直接返回 `204 No Content`。
- **门户开关拦截**：
  - 当 `config.player_portal.enabled == false` 时，除 **`/_player/public/info`** 与 **`/_player/assets/*`** 外，所有 `/_player/*` 请求均直接拦截并返回 `503 Service Unavailable`：
    ```json
    {
      "ok": false,
      "error": "player portal is disabled"
    }
    ```

### 1.2 鉴权方式

- **公开路由（Public）**：无需携带凭据（包含 `/_player/public/*`、`/_player/assets/*`，以及注册、登录、找回密码、发送邮箱验证码、Passkey 登录、引继码登录接口）。
- **受保护路由（Web JWT）**：须在请求头携带 Web Portal JWT：
  ```http
  Authorization: Bearer <web_jwt>
  ```
  （`current_web_user_id` 同时兼容不带 `Bearer ` 前缀的裸 token。）
  - **JWT 签发与校验规范**（`make_web_jwt` / `decode_web_jwt`）：
    - 算法：HMAC-SHA256（密钥 `config.jwt_secret`）
    - Claims：`wid`（`web_user_id`）、`iss = "server-of-dreams-web"`、`aud = "sirius-web-portal"`、`iat`、`nbf`、`exp`
    - 有效期：**7 天**（`WEB_SESSION_TTL = 7 * 86400` 秒）
  - **常见鉴权失败响应**：
    - 缺失、无效或过期 JWT：`401 Unauthorized`
      ```json
      { "ok": false, "error": "unauthorized: valid web jwt required" }
      ```
    - Web 用户记录不存在：`401 Unauthorized`
      ```json
      { "ok": false, "error": "web user not found" }
      ```
    - Web 账号已被禁用（`user.disabled == true`）：`403 Forbidden`
      ```json
      { "ok": false, "error": "web account has been disabled" }
      ```
    - 需当前激活游戏账号的接口（`require_active_game_user`，用于 `/_player/me/*` 等）：
      - 未绑定或未设置 `active_game_user_id`：`400 Bad Request`（`"no active game account bound to this web user"`）
      - 归属校验失败：`403 Forbidden`（`"active game account is not bound to this web user"`）
      - 对应游戏账号不存在：`404 Not Found`（`"game account not found"`）

### 1.3 通用错误格式

- **标准错误响应**（`err_resp`）：
  ```json
  {
    "ok": false,
    "error": "<错误描述>"
  }
  ```
- **敏感词拦截响应**（`apply_portal_sensitive_check`，`400 Bad Request`）：
  ```json
  {
    "ok": false,
    "error_code": "SENSITIVE_WORD_BLOCKED",
    "error": "操作失败"
  }
  ```

---

## 2. 公开信息与社区展示（Public，15 路由）

### 2.1 `GET /_player/public/info`

获取服务器版本、在线实时统计、门户配置（`PlayerPortalConfig`）、LAN 端口信息、邮箱验证及 Turnstile 配置。**不受 `player_portal.enabled == false` 关闭拦截**。

- **鉴权**：公开（Public）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "server_version": "0.1.0",
    "asset_version": "1.0.0",
    "online_realtime_conns": 12,
    "active_rooms": 2,
    "total_users": 150,
    "active_events": 1,
    "active_gachas": 5,
    "require_web_takeover_login": false,
    "portal": {
      "enabled": true,
      "allow_web_registration": true,
      "allow_chart_submissions": true,
      "auto_approve_custom_charts": false,
      "allow_self_unlock_all_music": false,
      "allow_self_grant_resources": false,
      "allow_self_max_enhance": false,
      "site_title": "Sirius",
      "site_logo_url": "",
      "site_notice": "",
      "chart_viewer_url": "https://teamopensirius.github.io/SiriusChartViewer/",
      "public_portal_url": "",
      "guest_register_guide": ""
    },
    "lan_dns_port": 53,
    "http_port": 8080,
    "https_port": 8443,
    "realtime_port": 9000,
    "lan_ip": "192.168.1.10",
    "email_verification": {
      "enabled": false,
      "require_on_register": false,
      "allowed_domains": ["gmail.com", "qq.com"],
      "resend_cooldown_seconds": 60,
      "code_ttl_seconds": 600
    },
    "turnstile": {
      "enabled": false,
      "site_key": ""
    }
  }
  ```

---

### 2.2 `GET /_player/public/announcements`

获取已启用且处于生效时间窗口（`start_at` ~ `end_at`）内的公开公告列表。

- **鉴权**：公开（Public）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "announcements": [
      {
        "id": 1,
        "title": "服务器维护公告",
        "body": "公告正文内容",
        "content": "公告正文内容",
        "banner_path": "",
        "category": 1,
        "notification_tab_category": 1,
        "notification_category": 1,
        "is_confirmation": false,
        "sort_order": 0,
        "posting_at": "2026-01-01T00:00:00Z",
        "last_updated_at": "2026-01-01T00:00:00Z",
        "start_at": "2026-01-01T00:00:00Z",
        "end_at": "2026-12-31T23:59:59Z"
      }
    ]
  }
  ```

---

### 2.3 `POST /_player/public/sensitive-words/check`

校验文本是否命中敏感词库，并返回当前词库开关状态、处理模式及脱敏过滤结果。

- **鉴权**：公开（Public）
- **请求体（JSON）**：
  ```json
  {
    "text": "待检测文本" // 可选（缺失时视为空字符串 ""）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "enabled": true,
    "mode": "reject",
    "clean": true,
    "filtered": "待检测文本"
  }
  ```

---

### 2.4 `GET /_player/public/certs/ca.crt`

下载服务端自签 Root CA 证书（PEM 文本）。

- **鉴权**：公开（Public）
- **请求体**：无请求体
- **响应**：`200 OK`
  - `Content-Type: application/x-x509-ca-cert`
  - `Content-Disposition: attachment; filename="sod-root-ca.crt"`
  - Body：Root CA PEM 证书内容

---

### 2.5 `GET /_player/public/certs/sod.mobileconfig`

下载 iOS / macOS 信任配置描述文件（XML）。

- **鉴权**：公开（Public）
- **请求体**：无请求体
- **响应**：`200 OK`
  - `Content-Type: application/x-apple-aspen-config`
  - `Content-Disposition: attachment; filename="sod-root-ca.mobileconfig"`
  - Body：`.mobileconfig` XML 内容

---

### 2.6 `GET /_player/public/leaderboards`

查询公开排行榜（Top 100）。会自动过滤 `UserProfile.isPublicPlayerRate == false` 的玩家（`circle` 榜除外）。

- **鉴权**：公开（Public）
- **查询参数（Query）**：
  - `kind`（`string`，可选，默认 `"rate"`）：排行榜类型，支持：
    - `"rate"`：Player Rate 榜
    - `"music"`：单曲/谱面达成率榜
    - `"event"`：自定义活动积分榜
    - `"course"`：课题/组曲最高分榜
    - `"league"`：联赛赛季积分榜
    - `"circle"`：剧团人数榜
  - `id`（`i64`，可选）：筛选目标 ID（`music` 时匹配 `liveMasterId` 或 `music_master_id`；`event` 时指定 `event_id`，未传取第一个活动；`course` 时匹配 `musicCourseMasterId` / `courseMasterId`；`league` 时指定 `season_id`，未传默认取第一个赛季或 `1`）。
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "kind": "rate",
    "items": [
      // 当 kind == "rate" 时：
      {
        "rank": 1,
        "user_id": 100001,
        "name": "Actor",
        "main_character_master_id": 101001,
        "player_rate": 15.25,
        "value": "15.25"
      }
      // 当 kind == "music" 时：
      // { "rank": 1, "user_id": 100001, "name": "Actor", "main_character_master_id": 101001, "live_master_id": 100014, "score": 100.5, "value": "100.50%" }
      // 当 kind == "event" 时：
      // { "rank": 1, "event_id": 1, "user_id": 100001, "name": "Actor", "main_character_master_id": 101001, "points": 50000, "value": "50000 pt" }
      // 当 kind == "course" / "league" 时：
      // { "rank": 1, ("season_id": 1,) "user_id": 100001, "name": "Actor", "main_character_master_id": 101001, "score": 1200000, "value": 1200000 }
      // 当 kind == "circle" 时：
      // { "rank": 1, "circle_id": 1, "id": 1, "circle_id_str": "1", "name": "Circle #1", "description": "", "member_count": 5, "data": {}, "value": "5 人" }
    ]
  }
  ```

---

### 2.7 `GET /_player/public/multilive/rooms`

获取多人 Live 当前活跃房间列表（合并实时内存快照与数据库中未关闭房间；私密房会置空 `key_code`）。

- **鉴权**：公开（Public）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "rooms": [
      {
        "hall_id": "room-uuid-or-id",
        "key_code": "12345",
        "host_name": "Actor",
        "is_private": false,
        "status": "waiting",
        "selected_music_id": 10001,
        "member_count": 2,
        "max_members": 4
      }
    ]
  }
  ```

---

### 2.8 `GET /_player/public/charts`

查询已审核通过（`approval_status == "approved"`）且启用（`enabled == true`）的公开自制谱列表。

- **鉴权**：公开（Public）
- **查询参数（Query）**：
  - `q`（`string`，可选）：关键词搜索，模糊匹配 `title`、`composer`、`lyric_writer`、`arranger`、`author_name`、`filename` 或 `music_id`。
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "charts": [
      {
        "id": 1,
        "music_id": 20001,
        "difficulty": 4,
        "filename": "4.enc",
        "title": "My Custom Song",
        "composer": "Composer",
        "lyric_writer": "Lyricist",
        "arranger": "Arranger",
        "level": 28,
        "note_count": 850,
        "author_name": "PlayerA",
        "approval_status": "approved",
        "audio_status": "converted",
        "has_audio": true,
        "has_acb": true,
        "has_awb": true,
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000,
        "notation_url": "/production/Notations/20001/4.enc"
      }
    ],
    "total_songs": 1
  }
  ```

---

### 2.9 `GET /_player/public/charts/:id/preview`

获取已审核并启用的自制谱解密后明文文本，供谱面预览器使用。

- **鉴权**：公开（Public）
- **路径参数（Path）**：
  - `id`（`i64`）：自制谱记录 ID
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "title": "My Custom Song",
    "text": "...解密后的谱面明文..."
  }
  ```
- **错误响应**：不存在或未启用/未过审返回 `404 Not Found`；磁盘文件缺失返回 `404 Not Found`。

---

### 2.10 `GET /_player/public/charts/:id/raw`

下载已审核并启用的自制谱解密后明文 CSV。

- **鉴权**：公开（Public）
- **路径参数（Path）**：
  - `id`（`i64`）：自制谱记录 ID
- **请求体**：无请求体
- **响应**：`200 OK`
  - `Content-Type: text/csv; charset=utf-8`
  - Body：解密后的谱面 CSV 字节流（失败返回 `404` / `500`）

---

### 2.11 `GET /_player/public/charts/:id/audio`

获取已审核并启用的自制谱源音频文件流。

- **鉴权**：公开（Public）
- **路径参数（Path）**：
  - `id`（`i64`）：自制谱记录 ID
- **查询参数（Query）**：
  - `kind`（`string`，可选，默认 `"source"`）：**公开接口仅允许 `"source"`**，传入其他值返回 `403 Forbidden`（`"audio download is disabled"`）。
- **请求体**：无请求体
- **响应**：`200 OK`
  - `Content-Type`：按扩展名自动推断（`audio/mpeg`、`audio/wav`、`audio/ogg`、`audio/flac`、`audio/mp4` 或 `application/octet-stream`）
  - `Content-Disposition: inline; filename="<文件名>"`
  - Body：音频二进制流

---

### 2.12 `GET /_player/public/charts/:id/download`

公开谱面加密文件包下载端点（当前已禁用）。

- **鉴权**：公开（Public）
- **路径参数（Path）**：
  - `id`（`i64`）：自制谱记录 ID
- **请求体**：无请求体
- **响应（`403 Forbidden`）**：
  ```json
  {
    "ok": false,
    "error": "chart download is disabled"
  }
  ```

---

### 2.13 `GET /_player/public/circles`

获取全服剧团汇总列表。

- **鉴权**：公开（Public）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "circles": [
      {
        "circle_id": 1,
        "id": 1,
        "circle_id_str": "1",
        "name": "剧团名称",
        "description": "剧团简介",
        "member_count": 10,
        "data": {}
      }
    ]
  }
  ```

---

### 2.14 `GET /_player/public/albums`

获取所有玩家设置为公开（`is_public == true`）的相册列表。

- **鉴权**：公开（Public）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "albums": [
      {
        "id": 10,
        "album_id": 10,
        "user_id": 100001,
        "owner_name": "Actor",
        "slot_index": 0,
        "photo_id": 55,
        "title": "相册标题",
        "like_count": 3,
        "updated_at": 1734000000000000
      }
    ]
  }
  ```

---

### 2.15 `GET /_player/public/profile/:user_id`

查看指定游戏账号的公开名片（当玩家 `isPublicPlayerRate == false` 时，`profile.player_rate` 返回 `null`）。`top_scores` 最多返回前 10 条高分记录。

- **鉴权**：公开（Public）
- **路径参数（Path）**：
  - `user_id`（`i64`）：游戏账号 ID
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "user_id": 100001,
    "hash_user_id": "AbCdEf1234",
    "profile": {
      "name": "Actor",
      "introduction": "个人简介",
      "rank": 50,
      "is_public_player_rate": true,
      "player_rate": 14.8,
      "league_class": 3,
      "main_character_master_id": 101001,
      "trophy_id1": 1001,
      "trophy_id2": 0,
      "trophy_id3": 0
    },
    "circle": {
      "circle_id": "1",
      "name": "剧团名称",
      "role": 1,
      "member_count": 8
    },
    "counts": {
      "characters": 40,
      "posters": 25,
      "accessories": 30,
      "costumes": 15,
      "musics": 120,
      "lives": 80
    },
    "stats": {
      "ap_count": 10,
      "fc_count": 35,
      "clear_count": 80,
      "played_charts": 80,
      "total_plays": 240,
      "by_difficulty": [
        { "difficulty": 1, "played": 10, "clear": 10, "fc": 10, "ap": 8 },
        { "difficulty": 2, "played": 15, "clear": 15, "fc": 12, "ap": 2 },
        { "difficulty": 3, "played": 20, "clear": 20, "fc": 8, "ap": 0 },
        { "difficulty": 4, "played": 25, "clear": 25, "fc": 5, "ap": 0 },
        { "difficulty": 5, "played": 10, "clear": 10, "fc": 0, "ap": 0 }
      ]
    },
    "top_scores": [
      {
        "live_master_id": 100014,
        "music_id": 10001,
        "difficulty": 4,
        "level": 28,
        "music_title": "Song Title",
        "score": "100.25%",
        "achievement_rate": "100.25%",
        "notation_rate": 15.12,
        "clear_lamp": "FC",
        "clear_lamp_code": 2,
        "times_completed": 5
      }
    ]
  }
  ```
- **错误响应**：账号不存在返回 `404 Not Found`（`"user not found"`）。

---

## 3. 游戏图像与 AssetBundle 资源（Assets，5 路由）

> 本组全部路由**不受 `player_portal.enabled == false` 拦截**，且均为公开访问。

### 3.1 `GET /_player/assets/image/:kind/:id`

从本地解压 AssetBundle（或自制曲目封面目录）按需解析渲染游戏图片资源。

- **鉴权**：公开（Public）
- **路径参数（Path）**：
  - `kind`（`string`）：资源类别，支持 `jacket`（含自制曲目自定义封面）、`character`、`poster`、`stamp`、`event`、`gacha`、`episode`、`story`、`nameplate`
  - `id`（`string`）：资源 ID（仅允许字母、数字、`_`、`-`）
- **查询参数（Query）**：
  - `w`（`u32`，可选，默认 `512`）：最大宽度缩放（非 `0` 时限制在 `32..=2048`）
  - `variant`（`u8`，可选，默认 `0`）：变体编号（用于 `character` 卡面觉醒前后 `_0`/`_1`）
  - `platform`（`string`，可选，默认 `"ios"`）：`"ios"` 或 `"android"`
- **请求体**：无请求体
- **响应**：`200 OK`
  - `Content-Type: image/png` / `image/jpeg` / `image/webp`
  - `Cache-Control: public, max-age=604800`
  - 资源未找到返回 `404 Not Found`（空响应体）

---

### 3.2 `GET /_player/assets/ab/list`

浏览本地 `config.local_assets_dir` 下的解压 AssetBundle 目录与文件。

- **鉴权**：公开（Public）
- **查询参数（Query）**：
  - `category`（`string`，默认 `"2d-assets"`）：可选 `"2d-assets"`、`"3d-assets"`、`"cri-assets"`
  - `platform`（`string`，默认 `"ios"`）：`"ios"` 或 `"android"`
  - `dir`（`string`，默认 `""`）：相对子目录路径
  - `q`（`string`，默认 `""`）：文件名包含过滤关键字
  - `limit`（`usize`，默认 `120`）：最大返回文件数（强制限制在 `1..=500`）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "configured": true,
    "category": "2d-assets",
    "platform": "ios",
    "dir": "",
    "directories": [
      { "name": "jacket_assets_jacket", "count": 200 }
    ],
    "files": [
      { "name": "10001.bundle", "path": "jacket_assets_jacket/10001.bundle", "size_bytes": 131072 }
    ],
    "total_files": 1
  }
  ```
  - 当 `local_assets_dir` 未配置时返回 `{ "ok": true, "configured": false, "directories": [], "files": [] }`。

---

### 3.3 `GET /_player/assets/ab/raw`

读取本地 AssetBundle 原始二进制文件。

- **鉴权**：公开（Public）
- **查询参数（Query）**：
  - `category`（`string`，默认 `"2d-assets"`）：`"2d-assets"` / `"3d-assets"` / `"cri-assets"`
  - `platform`（`string`，默认 `"ios"`）：`"ios"` 或 `"android"`
  - `path`（`string`，**必填**）：相对资源路径
- **请求体**：无请求体
- **响应**：`200 OK`
  - `Content-Type: application/octet-stream`
  - `Cache-Control: public, max-age=86400`
  - Body：AssetBundle 原始字节流（未找到返回 `404 Not Found`）

---

### 3.4 `GET /_player/assets/ab/texture`

解析指定 AssetBundle 中的 `Texture2D` 并解码为 PNG。

- **鉴权**：公开（Public）
- **查询参数（Query）**：
  - `category`（`string`，默认 `"2d-assets"`）：`"2d-assets"` / `"3d-assets"` / `"cri-assets"`
  - `platform`（`string`，默认 `"ios"`）：`"ios"` 或 `"android"`
  - `path`（`string`，**必填**）：相对资源路径
  - `path_id`（`i64`，可选）：指定 Texture2D 对象 `path_id`；未传时默认选取面积最大的纹理
  - `w`（`u32`，可选，默认 `0` 不缩放）：最大宽度
- **请求体**：无请求体
- **响应**：`200 OK`
  - `Content-Type: image/png`
  - `Cache-Control: public, max-age=86400`
  - 解码失败返回 `422 Unprocessable Entity`（`"failed to decode texture"`）

---

### 3.5 `POST /_player/assets/ab/decode-texture`

将客户端上传的原始 Unity `Texture2D` 像素字节流解码为 PNG。

- **鉴权**：公开（Public）
- **请求体大小限制（`DefaultBodyLimit`）**：**16 MB**（`16 * 1024 * 1024` 字节）
- **查询参数（Query）**：
  - `width`（`u32`，**必填**）：纹理宽度，范围 `1..=8192`
  - `height`（`u32`，**必填**）：纹理高度，范围 `1..=8192`
  - `format`（`i32`，**必填**）：Unity `TextureFormat` 枚举整数值
  - `w`（`u32`，可选，默认 `0` 不缩放）：输出 PNG 最大宽度
- **请求体**：原始纹理二进制字节流（`Bytes`，不能为空）
- **响应**：`200 OK`
  - `Content-Type: image/png`
  - 参数非法返回 `400 Bad Request`；解码失败返回 `422 Unprocessable Entity`。

---

## 4. 账号认证、邮箱验证、Passkey 与引继登录（Auth & Passkey，15 路由）

### 4.1 公开认证入口（8 路由）

#### 4.1.1 `POST /_player/auth/register`

注册新的 Web Portal 账号。支持可选邮箱验证、Turnstile 人机验证、同时通过引继码绑定已有游戏账号，或直接导入 JSON 存档创建并绑定新游戏账号。

- **鉴权**：公开（Public）
- **请求体大小限制（`DefaultBodyLimit`）**：**16 MB**（`16 * 1024 * 1024` 字节）
- **请求体（`RegisterWebReq` JSON）**：
  ```json
  {
    "username": "player01",                // 必填，3-32 字符（字母、数字、_、-、.），会做敏感词校验
    "password": "secret123",               // 必填，至少 4 位
    "display_name": "玩家昵称",            // 可选，默认 ""（为空时使用 username），会做敏感词校验
    "email": "user@example.com",           // 可选（当 require_on_register 开启时必填）
    "email_code": "123456",                // 可选（当携带 email 或 require_on_register 时必填）
    "turnstile_token": "0.xxx...",         // 可选（当 config.turnstile.enabled 时校验）
    "linkage_code": "AbCdEf1234",          // 可选，已有游戏账号的引继码或数字 UID
    "takeover_password": "pw123456",       // 可选，别名 "takeover_pw"；传入 linkage_code 时必填（支持动态 TOTP 或固定引继密码）
    "import_save_json": {                  // 可选，未传 linkage_code 时可用导出 JSON 存档迁移新建游戏账号
      "format": "sod_user_export_v1",
      "objects": {}
    }
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "token": "<web_jwt>",
    "web_user": {
      "web_user_id": 1,
      "username": "player01",
      "display_name": "玩家昵称",
      "disabled": false,
      "active_game_user_id": 100001,
      "role": "user",
      "email": "user@example.com",
      "email_verified": true,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000,
      "bindings": [
        {
          "game_user_id": 100001,
          "bound_at": 1734000000000000,
          "is_active": true,
          "name": "Actor",
          "rank": 1,
          "player_rate": 0.0,
          "main_character_master_id": 101001,
          "hash_user_id": "AbCdEf1234"
        }
      ]
    },
    "bindings": [
      {
        "game_user_id": 100001,
        "bound_at": 1734000000000000,
        "is_active": true,
        "name": "Actor",
        "rank": 1,
        "player_rate": 0.0,
        "main_character_master_id": 101001,
        "hash_user_id": "AbCdEf1234"
      }
    ],
    "imported_game_user_id": 100001
  }
  ```
- **常见错误**：
  - `403 Forbidden`：关闭注册（`allow_web_registration == false`）或 Turnstile 校验失败
  - `409 Conflict`：用户名、邮箱或游戏账号已被占用/绑定
  - `401 Unauthorized`：引继码或引继密码错误

---

#### 4.1.2 `POST /_player/auth/send-email-code`

发送 6 位数字邮箱验证码（受冷却时间及单邮箱/单 IP 每小时频控限制）。当 `purpose == "login"` 且可解析门户地址时，发回的邮件同时附带一键直接登录按钮（跳转至 `/?email_login=<login_token>`），与 6 位验证码共享同一条一次性凭证（任一方式使用后即作废）。

- **鉴权**：公开（Public）
- **请求体（`SendEmailCodeReq` JSON）**：
  ```json
  {
    "email": "user@example.com",           // 必填，须符合 allowed_domains 白名单
    "purpose": "register",                 // 可选，默认 "register"；可选值："register" | "login" | "reset_password" | "bind_email"
    "turnstile_token": "0.xxx..."          // 可选（当 config.turnstile.enabled 时校验）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "cooldown_seconds": 60,
    "ttl_seconds": 600
  }
  ```
- **常见错误**：`400`（未开启邮箱验证/目的无效/邮箱不合法）、`409`（`register`/`bind_email` 时邮箱已注册）、`404`（`login`/`reset_password` 时邮箱未绑定账号）、`429 Too Many Requests`（冷却中或超频）。

---

#### 4.1.3 `POST /_player/auth/reset-password`

通过邮箱验证码重置 Web 账号密码。

- **鉴权**：公开（Public）
- **请求体（`ResetPasswordReq` JSON）**：
  ```json
  {
    "email": "user@example.com",           // 必填
    "email_code": "123456",                // 必填
    "new_password": "newpassword123"       // 必填，至少 4 位
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```

---

#### 4.1.4 `POST /_player/auth/login`

使用用户名（或已绑定邮箱）+ 密码登录 Web Portal。

- **鉴权**：公开（Public）
- **请求体（`LoginWebReq` JSON）**：
  ```json
  {
    "username": "player01",                // 必填，支持传入用户名或邮箱（含 '@' 时按邮箱查找）
    "password": "secret123",               // 必填
    "turnstile_token": "0.xxx..."          // 可选（当 config.turnstile.enabled 时校验）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "token": "<web_jwt>",
    "web_user": {
      "web_user_id": 1,
      "username": "player01",
      "display_name": "玩家昵称",
      "disabled": false,
      "active_game_user_id": 100001,
      "role": "user",
      "email": "user@example.com",
      "email_verified": true,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000,
      "bindings": []
    }
  }
  ```

---

#### 4.1.5 `POST /_player/auth/login-email`

使用邮箱 + 6 位验证码，或邮件一键登录链接中的 `login_token` 登录 Web Portal（免密邮箱登录）。

- **鉴权**：公开（Public）
- **请求体（`LoginEmailReq` JSON）**：
  方式一（邮箱 + 验证码）：
  ```json
  {
    "email": "user@example.com",           // 必填
    "email_code": "123456"                 // 必填（purpose 须为 "login"）
  }
  ```
  方式二（邮件直登按钮链接参数 `email_login`）：
  ```json
  {
    "login_token": "<payload_b64.sig_b64>" // 必填，一次性签名令牌，使用后对应验证码同步失效
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "token": "<web_jwt>",
    "web_user": {
      "web_user_id": 1,
      "username": "player01",
      "display_name": "玩家昵称",
      "disabled": false,
      "active_game_user_id": 100001,
      "role": "user",
      "email": "user@example.com",
      "email_verified": true,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000,
      "bindings": []
    }
  }
  ```

---

#### 4.1.6 `POST /_player/auth/passkey/login/start`

开始 WebAuthn Passkey 登录，生成一次性 challenge（有效期 300 秒）。若提供 `username`，则填充 `allowCredentials`。

- **鉴权**：公开（Public）
- **请求体（`Option<PasskeyLoginStartReq>` JSON，可省略或为空对象 `{}`）**：
  ```json
  {
    "username": "player01"                 // 可选（支持用户名或邮箱，用于提示 allowCredentials）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "challenge_id": "base64url-challenge-id",
    "options": {
      "challenge": "base64url-32bytes",
      "rpId": "example.com",
      "timeout": 120000,
      "userVerification": "preferred",
      "allowCredentials": [
        {
          "type": "public-key",
          "id": "credential_id_b64u",
          "transports": ["internal", "hybrid"]
        }
      ]
    }
  }
  ```

---

#### 4.1.7 `POST /_player/auth/passkey/login/finish`

提交浏览器 `navigator.credentials.get()` 断言结果，完成 Passkey 登录并签发 Web JWT。

- **鉴权**：公开（Public）
- **请求体（`PasskeyLoginFinishReq` JSON）**：
  ```json
  {
    "challenge_id": "base64url-challenge-id", // 必填
    "credential_id": "credential_id_b64u",    // 必填
    "client_data_json": "base64url...",       // 必填
    "authenticator_data": "base64url...",     // 必填
    "signature": "base64url..."               // 必填
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "token": "<web_jwt>",
    "web_user": {
      "web_user_id": 1,
      "username": "player01",
      "display_name": "玩家昵称",
      "disabled": false,
      "active_game_user_id": 100001,
      "role": "user",
      "email": "user@example.com",
      "email_verified": true,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000,
      "bindings": []
    }
  }
  ```

---

#### 4.1.8 `POST /_player/auth/login-with-takeover`

使用游戏内引继码（`linkage_code`）与引继密码（动态 TOTP 或固定引继密码）直接登录已绑定的 Web 账号；若该游戏账号尚未绑定任何 Web 账号，返回引导注册信息。

- **鉴权**：公开（Public）
- **请求体（`LoginWithTakeoverReq` JSON）**：
  ```json
  {
    "linkage_code": "AbCdEf1234",          // 必填，游戏引继码（Hash ID）或数字 UID
    "takeover_password": "pw123456"        // 必填，别名 "password"、"takeover_pw"
  }
  ```
- **响应体（`200 OK`）**：
  - **已绑定 Web 账号时**：
    ```json
    {
      "ok": true,
      "token": "<web_jwt>",
      "web_user": {
        "web_user_id": 1,
        "username": "player01",
        "display_name": "玩家昵称",
        "disabled": false,
        "active_game_user_id": 100001,
        "role": "user",
        "email": null,
        "email_verified": false,
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000,
        "bindings": []
      },
      "bindings": []
    }
    ```
  - **尚未绑定 Web 账号时**（HTTP 状态码仍为 `200 OK`）：
    ```json
    {
      "ok": false,
      "needs_web_registration": true,
      "game_user_id": 100001,
      "linkage_code": "AbCdEf1234",
      "name": "Actor",
      "rank": 25
    }
    ```

---

### 4.2 已登录认证管理（7 路由）

#### 4.2.1 `GET /_player/auth/me`

获取当前登录 Web 账号信息及所有已绑定游戏账号详情。

- **鉴权**：受保护（Web JWT）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "web_user": {
      "web_user_id": 1,
      "username": "player01",
      "display_name": "玩家昵称",
      "disabled": false,
      "active_game_user_id": 100001,
      "role": "user",
      "email": "user@example.com",
      "email_verified": true,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000,
      "bindings": []
    },
    "bindings": [
      {
        "game_user_id": 100001,
        "bound_at": 1734000000000000,
        "is_active": true,
        "name": "Actor",
        "rank": 25,
        "player_rate": 14.5,
        "main_character_master_id": 101001,
        "hash_user_id": "AbCdEf1234"
      }
    ]
  }
  ```

---

#### 4.2.2 `POST /_player/auth/password`

修改当前登录 Web 账号的密码。

- **鉴权**：受保护（Web JWT）
- **请求体（`ChangeWebPasswordReq` JSON）**：
  ```json
  {
    "old_password": "oldpassword",         // 必填
    "new_password": "newpassword123"       // 必填，至少 4 位
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```

---

#### 4.2.3 `POST /_player/auth/email/bind`

为当前登录 Web 账号绑定或更换邮箱（需先调用 `/_player/auth/send-email-code` 且 `purpose = "bind_email"`）。

- **鉴权**：受保护（Web JWT）
- **请求体（`BindEmailReq` JSON）**：
  ```json
  {
    "email": "new@example.com",            // 必填
    "email_code": "123456"                 // 必填
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "web_user": {
      "web_user_id": 1,
      "username": "player01",
      "display_name": "玩家昵称",
      "disabled": false,
      "active_game_user_id": 100001,
      "role": "user",
      "email": "new@example.com",
      "email_verified": true,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000,
      "bindings": []
    }
  }
  ```

---

#### 4.2.4 `GET /_player/auth/passkey/list`

列出当前 Web 账号已注册的所有 Passkey 凭据。

- **鉴权**：受保护（Web JWT）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "passkeys": [
      {
        "id": 1,
        "credential_id": "credential_id_b64u",
        "label": "MacBook Touch ID",
        "alg": -7,
        "transports": "internal",
        "created_at": 1734000000000000,
        "last_used_at": 1734000100000000
      }
    ]
  }
  ```

---

#### 4.2.5 `POST /_player/auth/passkey/register/start`

开始为当前 Web 账号注册新 Passkey，返回 `PublicKeyCredentialCreationOptions` 及 `challenge_id`。

- **鉴权**：受保护（Web JWT）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "challenge_id": "base64url-challenge-id",
    "options": {
      "challenge": "base64url-32bytes",
      "rp": { "id": "example.com", "name": "Sirius" },
      "user": {
        "id": "AAAAAAAAAAA",
        "name": "player01",
        "displayName": "玩家昵称"
      },
      "pubKeyCredParams": [
        { "type": "public-key", "alg": -7 },
        { "type": "public-key", "alg": -257 },
        { "type": "public-key", "alg": -8 }
      ],
      "authenticatorSelection": {
        "residentKey": "required",
        "requireResidentKey": true,
        "userVerification": "preferred"
      },
      "excludeCredentials": [],
      "timeout": 120000,
      "attestation": "none"
    }
  }
  ```

---

#### 4.2.6 `POST /_player/auth/passkey/register/finish`

提交 `navigator.credentials.create()` 认证器响应并保存 Passkey 凭据。

- **鉴权**：受保护（Web JWT）
- **请求体（`PasskeyRegisterFinishReq` JSON）**：
  ```json
  {
    "challenge_id": "base64url-challenge-id", // 必填
    "client_data_json": "base64url...",       // 必填
    "attestation_object": "base64url...",     // 必填
    "label": "MacBook Touch ID",              // 可选，默认 "Passkey"，最长截取 64 字符
    "transports": ["internal"]                // 可选，默认 []
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "passkey": {
      "id": 1,
      "credential_id": "credential_id_b64u",
      "label": "MacBook Touch ID",
      "alg": -7,
      "transports": "internal",
      "created_at": 1734000000000000,
      "last_used_at": 0
    }
  }
  ```

---

#### 4.2.7 `DELETE /_player/auth/passkey/:id`

删除当前 Web 账号下的指定 Passkey。

- **鉴权**：受保护（Web JWT）
- **路径参数（Path）**：
  - `id`（`i64`）：Passkey 记录 ID
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误响应**：记录不存在或不属于当前用户返回 `404 Not Found`（`"passkey not found"`）。

---

## 5. 游戏账号绑定与引继管理（Bindings，8 路由）

> 注：当前逻辑限制每个 Web 用户仅可绑定 **1 个**游戏账号（否则返回 `409 Conflict`: `"each web user can only own one game account"`）。

### 5.1 `GET /_player/bindings`

列出当前 Web 账号绑定的所有游戏账号及当前激活 ID。

- **鉴权**：受保护（Web JWT）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "active_game_user_id": 100001,
    "bindings": [
      {
        "game_user_id": 100001,
        "bound_at": 1734000000000000,
        "is_active": true,
        "name": "Actor",
        "rank": 25,
        "player_rate": 14.5,
        "main_character_master_id": 101001,
        "hash_user_id": "AbCdEf1234"
      }
    ]
  }
  ```

---

### 5.2 `POST /_player/bindings/link`

通过引继码与引继密码（动态 TOTP 或固定引继密码）绑定一个已存在的游戏账号。绑定成功后会清理临时游客引继密码并初始化 TOTP 密钥。

- **鉴权**：受保护（Web JWT）
- **请求体（`LinkBindingReq` JSON）**：
  ```json
  {
    "linkage_code": "AbCdEf1234",          // 必填，游戏引继码或数字 UID
    "password": "pw123456"                 // 必填，TOTP 或固定引继密码
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001
  }
  ```
  - 若此前已由当前用户绑定，还会包含 `"already_bound": true`。

---

### 5.3 `POST /_player/bindings/create-game-account`

在当前 Web 账号下直接新建一个游戏账号并自动绑定激活（仅限尚未绑定任何游戏账号的 Web 用户）。

- **鉴权**：受保护（Web JWT）
- **请求体（`CreateGameAccountReq` JSON，可省略或为空请求体）**：
  ```json
  {
    "name": "Actor"                        // 可选，默认 "Actor"，最长截取 32 字符，会做敏感词校验
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100002,
    "linkage_code": "XyZ9876543",
    "totp_code": "482910",
    "period_seconds": 600,
    "remaining_seconds": 420,
    "expires_at": 1734000600,
    "active_game_user_id": 100002,
    "bindings": [
      {
        "game_user_id": 100002,
        "bound_at": 1734000000000000,
        "is_active": true,
        "name": "Actor",
        "rank": 1,
        "player_rate": 0.0,
        "main_character_master_id": 101001,
        "hash_user_id": "XyZ9876543"
      }
    ]
  }
  ```

---

### 5.4 `POST /_player/bindings/import-save`

上传导出的游戏存档 JSON，创建新游戏账号并自动绑定到当前 Web 用户（仅限尚未绑定任何游戏账号的 Web 用户）。

- **鉴权**：受保护（Web JWT）
- **请求体大小限制（`DefaultBodyLimit`）**：**16 MB**（`16 * 1024 * 1024` 字节）
- **请求体（JSON）**：支持两种包装方式：
  - 方式 A：包装在 `save_json` 字段中：
    ```json
    {
      "save_json": {
        "format": "sod_user_export_v1",
        "account": { "platform": "Android" },
        "kv": {},
        "objects": {
          "User": [{}],
          "UserProfile": [{}]
        }
      }
    }
    ```
  - 方式 B：直接传入存档根节点（含 `objects` 字段，或含 `users[0].objects`）。
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100003,
    "linkage_code": "MnOpQr5678",
    "active_game_user_id": 100003,
    "bindings": []
  }
  ```

---

### 5.5 `POST /_player/bindings/active`

切换当前 Web 账号的激活游戏账号（仅允许切换至本人已绑定的游戏账号）。

- **鉴权**：受保护（Web JWT）
- **请求体（`ActiveBindingReq` JSON）**：
  ```json
  {
    "game_user_id": 100001                 // 必填
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "active_game_user_id": 100001
  }
  ```

---

### 5.6 `DELETE /_player/bindings/:game_user_id`

自助解绑接口（服务端已禁用自助解绑）。

- **鉴权**：受保护（Web JWT）
- **路径参数（Path）**：
  - `game_user_id`（`i64`）：游戏账号 ID
- **请求体**：无请求体
- **响应（`403 Forbidden`）**：
  ```json
  {
    "ok": false,
    "error": "self-unbind is disabled; contact an administrator"
  }
  ```

---

### 5.7 `GET /_player/bindings/:game_user_id/takeover-code`

获取已绑定游戏账号的引继码及当前 10 分钟（`600` 秒）动态 TOTP 引继密码。

- **鉴权**：受保护（Web JWT，且 `game_user_id` 须绑定在当前 Web 账号下）
- **路径参数（Path）**：
  - `game_user_id`（`i64`）：游戏账号 ID
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001,
    "linkage_code": "AbCdEf1234",
    "totp_code": "482910",
    "period_seconds": 600,
    "remaining_seconds": 420,
    "expires_at": 1734000600,
    "has_static_password": true
  }
  ```

---

### 5.8 `POST /_player/bindings/:game_user_id/takeover-password`

设置或随机生成指定已绑定游戏账号的固定引继密码（设置后向在线游戏客户端推送维护提醒）。

- **鉴权**：受保护（Web JWT，且 `game_user_id` 须绑定在当前 Web 账号下）
- **路径参数（Path）**：
  - `game_user_id`（`i64`）：游戏账号 ID
- **请求体（`Option<SetBindingTakeoverPwReq>` JSON，可省略或为空对象 `{}`）**：
  ```json
  {
    "password": "MyPass1234"               // 可选，不传或为空时自动生成 8 位随机密码；自定义时须为 8-16 位 ASCII 字母或数字
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001,
    "linkage_code": "AbCdEf1234",
    "static_password": "MyPass1234",
    "totp_code": "482910",
    "period_seconds": 600,
    "remaining_seconds": 420,
    "expires_at": 1734000600,
    "has_static_password": true
  }
  ```

---

## 6. 个人中心与玩家自助（Me，18 路由 / 20 操作）

> 除 `/_player/me/charts/submit`、`_player/me/charts/pushed`、`_player/me/charts/:chart_id/push`（支持可选 `game_user_id` 或仅需 Web JWT）外，其余 `/_player/me/*` 接口均要求已绑定激活游戏账号（`require_active_game_user`）。

### 6.1 `GET /_player/me/summary`

获取当前激活游戏账号的完整总览（用户信息、名片、货币、成绩统计、编队、顶置角色、剧团、好友、Master 图鉴总数等）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001,
    "allow_third_party_read": false,
    "summary": {
      "user_id": 100001,
      "hash_user_id": "AbCdEf1234",
      "name": "Actor",
      "introduction": "",
      "platform": "iOS",
      "player_rank": 50,
      "current_rank_point": 1200,
      "player_rank_limit": 200,
      "current_stamina": 100,
      "player_rate": 14.8,
      "league_class": 3,
      "main_character_master_id": 101001,
      "coin": 100000,
      "free_jewel": 3000,
      "paid_jewel": 0,
      "ban_level": 0,
      "warned_until": null,
      "tutorial_status": 99,
      "registered_at": 1734000000,
      "last_login_at": 1734050000,
      "friends_count": 3,
      "circle_id": "1",
      "circle_name": "剧团",
      "bound_web_user_id": 1,
      "bound_web_username": "player01",
      "score_stats": {},
      "counts": {}
    },
    "counts": {
      "characters": 40,
      "character_bases": 20,
      "posters": 25,
      "accessories": 30,
      "costumes": 15,
      "musics": 120,
      "music_videos": 10,
      "items": 50,
      "parties": 5,
      "lives": 80,
      "missions": 30,
      "inbox_unclaimed": 2,
      "inbox_total": 10
    },
    "master_totals": {
      "characters": 200,
      "posters": 150,
      "accessories": 100,
      "costumes": 180,
      "musics": 220,
      "items": 90
    },
    "user": {
      "user_id": 100001,
      "hash_user_id": "AbCdEf1234",
      "platform": "iOS",
      "registered_at": 1734000000,
      "last_login_at": 1734050000,
      "name": "Actor",
      "player_rank": 50,
      "player_rank_limit": 200,
      "current_rank_point": 1200,
      "current_stamina": 100,
      "player_rate": 14.8,
      "league_class": 3
    },
    "profile": {
      "name": "Actor",
      "introduction": "",
      "rank": 50,
      "player_rate": 14.8,
      "league_class": 3,
      "is_public_player_rate": true,
      "main_character_master_id": 101001,
      "trophy_id1": 1001,
      "trophy_id2": 0,
      "trophy_id3": 0
    },
    "currency": {
      "coin": 100000,
      "free_jewel": 3000,
      "paid_jewel": 0
    },
    "score_stats": {
      "ap_count": 10,
      "fc_count": 35,
      "clear_count": 80,
      "played_charts": 80,
      "total_plays": 240,
      "by_difficulty": []
    },
    "circle": null,
    "friends": [],
    "parties": [],
    "top_characters": []
  }
  ```

---

### 6.2 `GET /_player/me/devices`

列出当前激活游戏账号的已登录设备记录。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001,
    "devices": [
      {
        "device_id": "dev-uuid-01",
        "label": "iPhone 15 Pro",
        "platform": "iOS",
        "user_agent": "UnityPlayer/...",
        "first_ip": "192.168.1.20",
        "last_ip": "192.168.1.20",
        "login_method": "takeover",
        "first_login_at": 1734000000,
        "last_seen_at": 1734050000,
        "revoked": false,
        "revoked_at": null
      }
    ]
  }
  ```

---

### 6.3 `POST /_player/me/devices/:device_id/rename`

重命名指定已登录设备的备注名称（会做敏感词校验）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **路径参数（Path）**：
  - `device_id`（`string`）：设备 ID
- **请求体（`RenameDeviceReq` JSON）**：
  ```json
  {
    "label": "我的主力 iPad"               // 必填
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "devices": []
  }
  ```

---

### 6.4 `POST /_player/me/devices/:device_id/revoke`

注销（吊销）指定已登录设备，强制该设备令牌失效。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **路径参数（Path）**：
  - `device_id`（`string`）：设备 ID
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "devices": []
  }
  ```

---

### 6.5 `POST /_player/me/devices/revoke-all`

注销当前激活游戏账号下的全部已登录设备。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "revoked_count": 2,
    "devices": []
  }
  ```

---

### 6.6 `POST /_player/me/profile`

更新当前游戏账号名片（昵称、简介、Rate 公开开关、看板角色、3 个称号），更新后向在线游戏设备推送维护刷新提醒。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`UpdateProfileReq` JSON，所有字段均可选）**：
  ```json
  {
    "name": "新昵称",                      // 可选，非空时校验敏感词并写入 UserProfile.name
    "introduction": "新个人简介",          // 可选，校验敏感词并写入 UserProfile.introduction
    "is_public_player_rate": true,         // 可选，写入 UserProfile.isPublicPlayerRate
    "main_character_master_id": 101001,    // 可选，写入 UserProfile.mainCharacterMasterId
    "trophy_id1": 1001,                    // 可选，写入 UserProfile.mTrophyId1
    "trophy_id2": 1002,                    // 可选，写入 UserProfile.mTrophyId2
    "trophy_id3": 0                        // 可选，写入 UserProfile.mTrophyId3
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "profile": {
      "id": 100001,
      "userId": 100001,
      "name": "新昵称",
      "introduction": "新个人简介",
      "isPublicPlayerRate": true,
      "mainCharacterMasterId": 101001,
      "mTrophyId1": 1001,
      "mTrophyId2": 1002,
      "mTrophyId3": 0
    }
  }
  ```

---

### 6.7 `GET /_player/me/privacy` & `POST /_player/me/privacy`

读取或更新当前激活游戏账号允许第三方开发者 Open API 读取个人数据的授权开关与 Scope 列表。

#### `GET /_player/me/privacy`
- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001,
    "allow_third_party_read": true,
    "scopes": ["profile", "scores", "box"]
  }
  ```

#### `POST /_player/me/privacy`
- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`SetPrivacyReq` JSON）**：
  ```json
  {
    "allow_third_party_read": true,        // 必填
    "scopes": ["profile", "scores", "box", "gacha"] // 可选；仅保留 "profile" | "scores" | "box" | "gacha"，未传则保留已有 scopes
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001,
    "allow_third_party_read": true,
    "scopes": ["profile", "scores", "box", "gacha"]
  }
  ```

---

### 6.8 `GET /_player/me/scores`

查询当前激活游戏账号的游玩成绩列表（按 `notation_rate` 降序）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **查询参数（Query）**：
  - `difficulty`（`i64`，可选）：按难度过滤（`1`~`5`）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "scores": [
      {
        "live_master_id": 100014,
        "music_id": 10001,
        "difficulty": 4,
        "level": 28,
        "music_title": "Song Title",
        "score": "100.25%",
        "achievement_rate": "100.25%",
        "notation_rate": 15.12,
        "clear_lamp": "FC",
        "clear_lamp_code": 2,
        "times_completed": 5
      }
    ]
  }
  ```

---

### 6.9 `GET /_player/me/box`

按类别查看当前激活游戏账号的持有图鉴/仓库（角色、海报、饰品、服装、乐曲、照片、道具）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **查询参数（Query）**：
  - `category`（`string`，可选，默认 `"characters"`）：支持 `"characters"`、`"posters"`、`"accessories"`、`"costumes"`、`"musics"`、`"photos"`、`"items"`
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "category": "characters",
    "owned_count": 40,
    "total_master": 200,
    "items": [
      {
        "id": 1,
        "master_id": 101001,
        "name": "凤梦【Star】",
        "actor_name": "凤梦",
        "card_name": "Star",
        "level": 60,
        "rarity": 4,
        "attribute": 1,
        "talent_stage": 5,
        "awakening_phase": 1,
        "sense_level": 5,
        "is_favorite": true
      }
    ]
  }
  ```

---

### 6.10 `GET /_player/me/gacha-history`

查询当前激活游戏账号最近 100 条抽卡记录。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "histories": [
      {
        "id": 15,
        "gacha_master_id": 1001,
        "gacha_name": "限定卡池",
        "draw_count": 10,
        "results": [
          {
            "thing_type": 2,
            "thing_id": 101001,
            "name": "凤梦【Star】",
            "rarity": 4,
            "quantity": 1,
            "asset_kind": "character"
          }
        ],
        "summary": "10 抽",
        "created_at": 1734000000000000
      }
    ]
  }
  ```

---

### 6.11 `GET /_player/me/export`

导出当前激活游戏账号的完整存档文件（JSON 或 ZIP）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **查询参数（Query）**：
  - `format`（`string`，可选，默认 `"json"`）：`"json"` 或 `"zip"`
- **请求体**：无请求体
- **响应**：`200 OK`
  - 当 `format == "zip"`：`Content-Type: application/zip`，`Content-Disposition: attachment; filename="sirius_save_<gid>.zip"`
  - 默认（`json`）：`Content-Type: application/json; charset=utf-8`，`Content-Disposition: attachment; filename="sirius_save_<gid>.json"`，Body 结构为 `sod_user_export_v1`（含 `format`、`exported_at`、`account`、`kv`、`friends`、`circles`、`objects`）。

---

### 6.12 `POST /_player/me/cdkey/redeem`

使用兑换码（CDKey）为当前激活游戏账号发放奖励，并向在线设备推送维护刷新提醒。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`RedeemCdkeyReq` JSON）**：
  ```json
  {
    "code": "SIRIUS2026"                    // 必填，自动 trim
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "code": "SIRIUS2026",
    "title": "周年纪念礼包",
    "rewards": [
      {
        "thing_type": 13,
        "thing_id": 0,
        "thing_quantity": 3000
      }
    ]
  }
  ```

---

### 6.13 `GET /_player/me/web-shop`

列出所有已启用的 Web 商店商品及当前激活游戏账号的领取次数/可领取状态。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "offers": [
      {
        "id": 1,
        "offer_id": 1,
        "title": "每日免费星石礼包",
        "description": "Web 门户每日福利",
        "category": "daily",
        "price_label": "免费",
        "rewards": [
          { "thing_type": 13, "thing_id": 0, "thing_quantity": 300 }
        ],
        "claimed_count": 0,
        "max_claims": 1,
        "max_claims_per_user": 1,
        "can_claim": true
      }
    ]
  }
  ```

---

### 6.14 `POST /_player/me/web-shop/:offer_id/claim`

领取指定 Web 商店商品奖励到当前激活游戏账号。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **路径参数（Path）**：
  - `offer_id`（`i64`）：Web 商店商品 ID
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "offer_id": 1,
    "title": "每日免费星石礼包",
    "rewards": [
      { "thing_type": 13, "thing_id": 0, "thing_quantity": 300 }
    ]
  }
  ```

---

### 6.15 `POST /_player/me/charts/submit`

玩家向平台投稿自制曲目与多难度谱面（`approval_status` 固定为 `"pending"`，待管理员审核后启用；支持附带音频自动转码 Criware `.acb`/`.awb` 及封面图片）。

- **鉴权**：受保护（Web JWT；须开启 `config.player_portal.allow_chart_submissions`）
- **请求体大小限制（`DefaultBodyLimit`）**：**40 MB**（`40 * 1024 * 1024` 字节）
- **请求体（`SubmitChartReq` JSON）**：
  ```json
  {
    "music_id": 0,                         // 可选（服务端自动分配新 custom music_id，该字段忽略）
    "difficulty": 4,                       // 可选，默认 4（当 charts 数组为空时生效，范围 1..=5）
    "filename": "4.enc",                   // 可选，默认 "<difficulty>.enc"
    "title": "自制曲目标题",               // 必填，非空，校验敏感词
    "composer": "作曲者",                  // 可选，默认 ""，校验敏感词
    "lyric_writer": "作词者",              // 可选，默认 ""，校验敏感词
    "arranger": "编曲者",                  // 可选，默认 ""，校验敏感词
    "level": 28,                           // 可选，默认 28（charts 数组为空时生效）
    "note_count": 0,                       // 可选，默认 0（明文谱面时自动统计非空非 # 注释行数）
    "content": "...谱面明文...",           // 可选（与 chart_text、chart_base64 三选一提供）
    "chart_text": null,                    // 可选，谱面明文备选字段
    "chart_base64": null,                  // 可选，Base64 编码谱面（若配合以下布尔标志则按已加密字节处理）
    "is_encrypted_base64": false,          // 可选，默认 false
    "already_encrypted": false,            // 可选，默认 false
    "charts": [                            // 可选，多难度投稿数组（ChartDifficultyInput）；非空时覆盖单难度顶层字段
      {
        "difficulty": 4,                   // 可选，默认 4（1..=5，不可重复）
        "level": 28,                       // 可选，默认 28
        "filename": "4.enc",               // 可选，默认 ""
        "note_count": 0,                   // 可选，默认 0
        "content": "...谱面明文...",       // 可选
        "chart_text": null,                // 可选
        "chart_base64": null,              // 可选
        "is_encrypted_base64": false,      // 可选，默认 false
        "already_encrypted": false         // 可选，默认 false
      }
    ],
    "audio_base64": "UklGR...",            // 可选，音频文件 Base64
    "audio_filename": "song.wav",          // 可选，默认 "audio.wav"
    "cover_base64": "data:image/png;base64,...", // 可选，封面图 Base64（支持 data URI；限 1 B..10 MB，仅 PNG/JPEG/WebP）
    "cover_filename": "cover.png"          // 可选（服务端按文件头自动命名为 cover.png/jpg/webp）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 10,
    "ids": [10, 11],
    "chart_count": 2,
    "music_id": 20001,
    "filename": "4.enc",
    "approval_status": "pending",
    "enabled": false,
    "has_cover": true,
    "audio_status": "converted",
    "audio_error": ""
  }
  ```

---

### 6.16 `GET /_player/me/charts/pushed`

列出当前 Web 账号（或指定已绑定游戏账号）已推送的自制谱与按曲目聚合结果。

- **鉴权**：受保护（Web JWT）
- **查询参数（Query）**：
  - `game_user_id`（`i64`，可选）：按指定已绑定游戏账号筛选（非本人绑定返回 `403 Forbidden`）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "pushes": [
      {
        "game_user_id": 100001,
        "chart_id": 1,
        "pushed_by_web_user_id": 1,
        "pushed_at": 1734000000000000,
        "title": "My Custom Song",
        "music_id": 20001,
        "difficulty": 4,
        "level": 28,
        "composer": "Composer",
        "author_name": "PlayerA",
        "has_audio": true
      }
    ],
    "pushed_chart_count": 1,
    "pushed_song_count": 1,
    "pushed_songs": [
      {
        "game_user_id": 100001,
        "music_id": 20001,
        "title": "My Custom Song",
        "composer": "Composer",
        "author_name": "PlayerA",
        "first_chart_id": 1,
        "chart_ids": [1],
        "difficulties": [4],
        "pushed_at": 1734000000000000
      }
    ]
  }
  ```

---

### 6.17 `POST /_player/me/charts/:chart_id/push` & `DELETE /_player/me/charts/:chart_id/push`

将已审核启用的自制曲目（整首歌曲的所有已启用难度）推送到游戏账号或取消推送。

#### `POST /_player/me/charts/:chart_id/push`
推送自制曲目到目标游戏账号，自动解锁对应 `Music`（含 Stella/Olivier）、加入「お気に入り 1」收藏、发送礼物箱通知邮件并提醒在线客户端刷新。
- **鉴权**：受保护（Web JWT）
- **路径参数（Path）**：
  - `chart_id`（`i64`）：自制谱 ID
- **请求体（`Option<PushChartReq>` JSON，可省略或为空对象 `{}`）**：
  ```json
  {
    "game_user_id": 100001                 // 可选，默认使用当前 Web 用户的 active_game_user_id
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001,
    "chart_id": 1,
    "music_id": 20001,
    "pushed_chart_ids": [1, 2]
  }
  ```

#### `DELETE /_player/me/charts/:chart_id/push`
取消推送该自制谱所属曲目的全部难度，并移除收藏标志。
- **鉴权**：受保护（Web JWT）
- **路径参数（Path）**：
  - `chart_id`（`i64`）：自制谱 ID
- **查询参数（Query）**：
  - `game_user_id`（`i64`，可选）：默认使用 `active_game_user_id`
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "game_user_id": 100001,
    "chart_id": 1,
    "removed": true,
    "removed_count": 2
  }
  ```

---

### 6.18 `POST /_player/me/sandbox-action`

玩家自助沙盒快捷操作（需服务端配置对应 `player_portal.allow_self_*` 开关为 `true`，否则返回 `403 Forbidden`）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`SandboxActionReq` JSON）**：
  ```json
  {
    "action": "unlock_all_music"           // 必填，可选："unlock_all_music" | "grant_resources" | "max_enhance"
  }
  ```
- **响应体（`200 OK`）**：
  - 当 `action == "unlock_all_music"`：
    ```json
    {
      "ok": true,
      "report": {
        "added": 10,
        "updated": 5,
        "total_music": 220,
        "videos_added": 12,
        "source": "masterdata"
      },
      "message": "曲目全解完成：新增 10 首，升级 5 首"
    }
    ```
  - 当 `action == "grant_resources"`（发放 10,000 星石、1,000,000 金币、100 曲目券）：
    ```json
    {
      "ok": true,
      "message": "已自助补充 10000 星石、100 万金币与 100 曲目券"
    }
    ```
  - 当 `action == "max_enhance"`：
    ```json
    {
      "ok": true,
      "updated": {
        "characters": 40,
        "posters": 25,
        "accessories": 30
      },
      "message": "已满养成：40 角色、25 海报、30 饰品"
    }
    ```

---

## 7. 好友与黑名单管理（Friends，10 路由）

> 所有变更操作（请求/同意/拒绝/撤回/删除/特别关注/拉黑/解除拉黑）完成后均会向相关在线设备推送维护刷新提醒。

### 7.1 `GET /_player/me/friends`

获取当前激活游戏账号的好友总览（含好友列表、收到的申请、发出的申请、黑名单）。好友列表中特别关注（`is_favorite == true`）排在前面。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "my_user_id": 100001,
    "my_hash_id": "AbCdEf1234",
    "friends": [
      {
        "user_id": 100002,
        "hash_user_id": "XyZ9876543",
        "name": "FriendA",
        "introduction": "",
        "player_rank": 30,
        "player_rate": 14.2,
        "is_public_player_rate": true,
        "league_class": 2,
        "main_character_master_id": 101002,
        "last_logged_in_at": 1734050000,
        "is_favorite": true
      }
    ],
    "incoming": [],
    "outgoing": [],
    "blocked": []
  }
  ```

---

### 7.2 `GET /_player/me/friends/search`

按玩家昵称、Hash ID 或数字 UID 搜索其他玩家（最多返回 20 条结果，自动排除自己并附带当前关系状态 `relation`）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **查询参数（Query）**：
  - `q`（`string`，可选，默认 `""`）：搜索关键字；为空时返回 `results: []`
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "results": [
      {
        "user_id": 100002,
        "hash_user_id": "XyZ9876543",
        "name": "FriendA",
        "introduction": "",
        "player_rank": 30,
        "player_rate": 14.2,
        "is_public_player_rate": true,
        "league_class": 2,
        "main_character_master_id": 101002,
        "last_logged_in_at": 1734050000,
        "is_favorite": false,
        "relation": "none"
      }
    ]
  }
  ```
  - `relation` 取值：`"friend"` | `"blocked"` | `"outgoing"` | `"incoming"` | `"none"`

---

### 7.3 `POST /_player/me/friends/request`

向目标玩家发送好友申请（若对方已向自己发送申请则自动互相通过成为好友）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`FriendTargetReq` JSON）**：
  ```json
  {
    "target": "XyZ9876543",                // 可选（目标玩家 Hash ID 或数字 UID 字符串；与 target_user_id 二选一，优先使用 target_user_id）
    "target_user_id": 100002,              // 可选（目标游戏 UID）
    "is_favorite": null                    // 可选（本接口不使用，忽略）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "status": "sent"                       // 可能值："sent" | "accepted" | "already_friends"
  }
  ```

---

### 7.4 `POST /_player/me/friends/accept`

同意来自目标玩家的好友申请。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`FriendTargetReq` JSON）**：
  ```json
  {
    "target": "XyZ9876543",                // 可选（与 target_user_id 二选一）
    "target_user_id": 100002,              // 可选
    "is_favorite": null                    // 可选（忽略）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```

---

### 7.5 `POST /_player/me/friends/deny`

拒绝来自目标玩家的好友申请。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`FriendTargetReq` JSON）**：
  ```json
  {
    "target": "XyZ9876543",                // 可选（与 target_user_id 二选一）
    "target_user_id": 100002,              // 可选
    "is_favorite": null                    // 可选（忽略）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```

---

### 7.6 `POST /_player/me/friends/cancel`

撤回自己发给目标玩家的好友申请。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`FriendTargetReq` JSON）**：
  ```json
  {
    "target": "XyZ9876543",                // 可选（与 target_user_id 二选一）
    "target_user_id": 100002,              // 可选
    "is_favorite": null                    // 可选（忽略）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```

---

### 7.7 `POST /_player/me/friends/remove`

解除与目标玩家的好友关系（双向删除并取消特别关注）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`FriendTargetReq` JSON）**：
  ```json
  {
    "target": "XyZ9876543",                // 可选（与 target_user_id 二选一）
    "target_user_id": 100002,              // 可选
    "is_favorite": null                    // 可选（忽略）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```

---

### 7.8 `POST /_player/me/friends/favorite`

设置或取消对某位好友的特别关注状态。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`FriendTargetReq` JSON）**：
  ```json
  {
    "target": "XyZ9876543",                // 可选（与 target_user_id 二选一）
    "target_user_id": 100002,              // 可选
    "is_favorite": true                    // 可选，默认 true
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "is_favorite": true
  }
  ```

---

### 7.9 `POST /_player/me/friends/block`

拉黑目标玩家（自动解除双向好友/申请关系并写入 `UserBlock` 对象）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`FriendTargetReq` JSON）**：
  ```json
  {
    "target": "XyZ9876543",                // 可选（与 target_user_id 二选一）
    "target_user_id": 100002,              // 可选
    "is_favorite": null                    // 可选（忽略）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```

---

### 7.10 `POST /_player/me/friends/unblock`

将目标玩家移出黑名单（同时删除 `UserBlock` 对象）。

- **鉴权**：受保护（Web JWT + 激活游戏账号）
- **请求体（`FriendTargetReq` JSON）**：
  ```json
  {
    "target": "XyZ9876543",                // 可选（与 target_user_id 二选一）
    "target_user_id": 100002,              // 可选
    "is_favorite": null                    // 可选（忽略）
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```

---

## 8. 开发者自助平台（Developer，4 路由）

### 8.1 `GET /_player/developer/status`

查看当前 Web 账号的开发者应用申请记录及已签发的 Open API Key 元数据列表（不包含密钥明文/哈希）。

- **鉴权**：受保护（Web JWT）
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "applications": [
      {
        "id": 1,
        "web_user_id": 1,
        "app_name": "Sirius Tracker",
        "description": "个人战绩统计工具",
        "contact": "dev@example.com",
        "requested_scopes": "profile,scores,box",
        "status": "approved",
        "review_note": "",
        "rate_limit_per_min": 60,
        "created_at": 1734000000000000,
        "reviewed_at": 1734010000000000
      }
    ],
    "keys": [
      {
        "key_id": 1,
        "web_user_id": 1,
        "app_id": 1,
        "name": "Default Key",
        "key_prefix": "sod_dev_a1b2c3d4",
        "scopes": "profile,scores,box",
        "enabled": true,
        "rate_limit_per_min": 60,
        "request_count": 42,
        "last_used_at": 1734050000000000,
        "created_at": 1734010000000000
      }
    ]
  }
  ```

---

### 8.2 `POST /_player/developer/apply`

提交 Open API 开发者应用申请（每位用户最多允许存在一个 `pending` 或 `approved` 状态的应用，重复申请返回 `409 Conflict`）。

- **鉴权**：受保护（Web JWT）
- **请求体（JSON）**：
  ```json
  {
    "app_name": "Sirius Tracker",          // 必填，非空，校验敏感词
    "description": "个人战绩统计工具",     // 可选，默认 ""，校验敏感词
    "contact": "dev@example.com",          // 可选，默认 ""
    "requested_scopes": ["profile", "scores", "box"] // 可选，支持字符串数组或逗号分隔字符串；过滤为 "profile"|"scores"|"box"|"gacha"，为空或未传默认 "profile,scores,box"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "application": {
      "id": 1,
      "web_user_id": 1,
      "app_name": "Sirius Tracker",
      "description": "个人战绩统计工具",
      "contact": "dev@example.com",
      "requested_scopes": "profile,scores,box",
      "status": "pending",
      "review_note": "",
      "rate_limit_per_min": 60,
      "created_at": 1734000000000000,
      "reviewed_at": 0
    }
  }
  ```

---

### 8.3 `POST /_player/developer/keys`

为已审核通过（`status == "approved"`）的自有开发者应用生成新的 Open API Key（`api_key` 明文仅在创建时返回一次）。

- **鉴权**：受保护（Web JWT）
- **请求体（`CreateDevKeyReq` JSON）**：
  ```json
  {
    "app_id": 1,                           // 必填，须为当前用户名下且 status == "approved" 的应用
    "name": "Production Key"               // 可选，默认 "Default Key"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "key_id": 1,
    "key_prefix": "sod_dev_a1b2c3d4",
    "api_key": "sod_dev_a1b2c3d4e5f60718293a4b5c6d7e8f90",
    "scopes": "profile,scores,box",
    "rate_limit_per_min": 60
  }
  ```

---

### 8.4 `DELETE /_player/developer/keys/:key_id`

吊销当前 Web 用户名下的指定开发者 API Key。

- **鉴权**：受保护（Web JWT）
- **路径参数（Path）**：
  - `key_id`（`i64`）：API Key ID
- **请求体**：无请求体
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误响应**：不存在或不属于当前用户返回 `404 Not Found`（`"developer api key not found"`）。
