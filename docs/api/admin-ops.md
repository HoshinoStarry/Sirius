# Admin 内容与运维管理 API（`/_sod/*`）

> 返回 [API 总览](../API.md) | [Admin 总览](admin.md)

本文档完整记录 `rust/sod-core/src/server/content_admin.rs`（16 个 `.route()`，18 个方法端点）与 `rust/sod-core/src/server/ops_admin.rs`（43 个 `.route()`，49 个方法端点）中的全部 **59 个路由 / 67 个 HTTP 端点**。

- **全局鉴权中间件（`admin_cors_and_auth`）**：所有 `/_sod/*` 接口均受管理员鉴权保护，按优先级支持：
  1. **Bootstrap 开放模式（`mode = "open"`）**：当 `config.admin_token` 为空且数据库尚无任何 `web_users` 时放行。
  2. **静态管理员令牌（`mode = "admin_token"`）**：当 `config.admin_token` 非空时，通过请求头 `X-Admin-Token: <token>`、`Authorization: Bearer <token>` 或查询参数 `?token=<token>` 精确匹配。
  3. **Web Admin JWT**：通过 `Authorization: Bearer <web_jwt>`（或 `X-Admin-Token` / `?token=`）校验，要求关联 Web 账号未禁用且 `role == "admin"`。
- **通用错误响应格式**：
  ```json
  {
    "ok": false,
    "error": "<错误信息>"
  }
  ```

---

## 目录

1. [自制谱管理（`content_admin.rs`）](#1-自制谱管理content_adminrs)
2. [自定义活动管理（`content_admin.rs`）](#2-自定义活动管理content_adminrs)
3. [连通性测试与资源存储测试（`ops_admin.rs`）](#3-连通性测试与资源存储测试ops_adminrs)
4. [公告管理（`ops_admin.rs`）](#4-公告管理ops_adminrs)
5. [登录奖励管理（`ops_admin.rs`）](#5-登录奖励管理ops_adminrs)
6. [兑换码（CDKey）管理（`ops_admin.rs`）](#6-兑换码cdkey管理ops_adminrs)
7. [Web 商店（Web Shop）管理（`ops_admin.rs`）](#7-web-商店web-shop管理ops_adminrs)
8. [静态媒体资源管理（`ops_admin.rs`）](#8-静态媒体资源管理ops_adminrs)
9. [敏感词过滤自维护（`ops_admin.rs`）](#9-敏感词过滤自维护ops_adminrs)
10. [Web 门户用户与绑定管理（`ops_admin.rs`）](#10-web-门户用户与绑定管理ops_adminrs)
11. [开发者应用与 API Key 审核（`ops_admin.rs`）](#11-开发者应用与-api-key-审核ops_adminrs)
12. [实时房间、剧团监控与联赛结算（`ops_admin.rs`）](#12-实时房间剧团监控与联赛结算ops_adminrs)
13. [MasterData 浏览器与热补丁（`ops_admin.rs`）](#13-masterdata-浏览器与热补丁ops_adminrs)

---

## 1. 自制谱管理（`content_admin.rs`）

路由 `/_sod/custom-charts` 为多方法路由（`get(list_custom_charts).post(upsert_custom_chart)`），并挂载 `DefaultBodyLimit::max(40 * 1024 * 1024)`（**40 MB**）。

### `GET /_sod/custom-charts`

列出所有自制谱及其音频、审核状态与元数据。

- **鉴权**：Admin 鉴权
- **Query 参数**（`ListChartsQuery`）：
  - `author_web_user_id`（`i64?`，可选，默认 `None`）：按投稿作者 `web_user_id` 过滤。
- **请求体**：无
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
        "title": "Custom Track #20001",
        "composer": "Composer Name",
        "lyric_writer": "Lyricist",
        "arranger": "Arranger",
        "level": 28,
        "note_count": 720,
        "enabled": true,
        "author_web_user_id": 1,
        "author_name": "admin",
        "approval_status": "approved",
        "audio_status": "converted",
        "audio_error": "",
        "has_audio": true,
        "has_acb": true,
        "has_awb": true,
        "size_bytes": 16384,
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000,
        "notation_url": "/production/Notations/20001/4.enc"
      }
    ]
  }
  ```

### `POST /_sod/custom-charts`

创建或更新自制曲目及一个或多个难度谱面（支持加密/明文 CSV、封面图片 base64、源音频上传及 Criware `.acb`/`.awb` 转码、自动解锁）。

- **鉴权**：Admin 鉴权
- **Body 限制**：`DefaultBodyLimit` **40 MB**（`40 * 1024 * 1024`）
- **请求体字段（`UpsertCustomChartReq` & `ChartDifficultyInput`）**：
  - `music_id`（`i64`，默认 `0`）：`<= 0` 时自动分配（从 `>= 20001` 且未占用的 ID）；指定正数且已存在时返回 `409 Conflict`。
  - `difficulty`（`i64`，默认 `4`）：单难度模式下使用，范围 `1..=5`。
  - `filename`（`string`，默认 `""`）：单难度模式下文件名，清理非法字符后自动补全 `.enc`（空时默认 `"{difficulty}.enc"`）。
  - `title`（`string`，默认 `""`）：空时回退为 `"Custom Track #{music_id}"`。
  - `composer`（`string`，默认 `""`）、`lyric_writer`（`string`，默认 `""`）、`arranger`（`string`，默认 `""`）。
  - `level`（`i64`，默认 `28`）、`note_count`（`i64`，默认 `0`；`<= 0` 且为明文谱面时按非空非 `#` 注释行数自动统计）。
  - `enabled`（`bool`，默认 `true`）。
  - `chart_text`（`string?`，默认 `null`）、`chart_base64`（`string?`，默认 `null`）、`already_encrypted`（`bool`，默认 `false`）。
  - `auto_unlock`（`bool`，默认 `true`）：当 `auto_unlock && enabled` 时为全服账号解锁该曲目并添加书签。
  - `music_override_json`（`JSON?`，默认 `null` -> `"{}"`）、`live_override_json`（`JSON?`，默认 `null` -> `"{}"`）。
  - `charts`（`ChartDifficultyInput[]`，默认 `[]`）：非空时按多难度批量提交；每项包含：
    - `difficulty`（`i64`，默认 `4`，范围 `1..=5`，不可重复）
    - `level`（`i64`，默认 `28`）
    - `filename`（`string`，默认 `""`）
    - `note_count`（`i64`，默认 `0`）
    - `content`（`string?`，默认 `null`）
    - `chart_text`（`string?`，默认 `null`）
    - `chart_base64`（`string?`，默认 `null`）
    - `is_encrypted_base64`（`bool`，默认 `false`）
    - `already_encrypted`（`bool`，默认 `false`）
  - `audio_base64`（`string?`，默认 `null`）：源音频 Base64。
  - `audio_filename`（`string?`，默认 `null` -> `"audio.wav"`）。
  - `cover_base64`（`string?`，默认 `null`）：封面图 Base64（支持 `data:...;base64,` 前缀，仅限 PNG/JPEG/WebP，1 B ~ 10 MB）。
  - `cover_filename`（`string?`，默认 `null`，保留字段，服务端按魔数命名为 `cover.png`/`cover.jpg`/`cover.webp`）。
- **请求体示例**：
  ```json
  {
    "music_id": 0,
    "difficulty": 4,
    "filename": "4.enc",
    "title": "Dreaming Star",
    "composer": "Sirius Composer",
    "lyric_writer": "Sirius Lyricist",
    "arranger": "Sirius Arranger",
    "level": 28,
    "note_count": 720,
    "enabled": true,
    "chart_text": "#BPM 180\n0.000,1,0,0",
    "chart_base64": null,
    "already_encrypted": false,
    "auto_unlock": true,
    "music_override_json": {
      "bpm": 180
    },
    "live_override_json": {
      "liveTime": 120.5
    },
    "charts": [
      {
        "difficulty": 4,
        "level": 28,
        "filename": "4.enc",
        "note_count": 720,
        "content": null,
        "chart_text": "#BPM 180\n0.000,1,0,0",
        "chart_base64": null,
        "is_encrypted_base64": false,
        "already_encrypted": false
      },
      {
        "difficulty": 5,
        "level": 31,
        "filename": "5.enc",
        "note_count": 0,
        "content": "#BPM 180\n0.000,1,0,0",
        "chart_text": null,
        "chart_base64": "BASE64_OPTIONAL_FALLBACK",
        "is_encrypted_base64": false,
        "already_encrypted": false
      }
    ],
    "audio_base64": "UklGRiQAAABXQVZFZm10...",
    "audio_filename": "song.wav",
    "cover_base64": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUg...",
    "cover_filename": "cover.png"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "ids": [1, 2],
    "chart_count": 2,
    "music_id": 20001,
    "difficulty": 4,
    "filename": "4.enc",
    "size_bytes": 32768,
    "has_cover": true,
    "audio_status": "converted",
    "audio_error": "",
    "has_audio": true,
    "has_acb": true,
    "has_awb": true,
    "notation_url": "/production/Notations/20001/4.enc"
  }
  ```
- **错误状态**：`400 Bad Request`（参数校验失败）、`409 Conflict`（`music_id` 已存在）、`500 Internal Server Error`。

### `GET /_sod/custom-charts/:id/preview`

读取并解密指定自制谱文本用于预览。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "size_bytes": 16384,
    "plain_bytes": 16210,
    "text": "#BPM 180\n0.000,1,0,0\n..."
  }
  ```
- **错误状态**：`404 Not Found`（谱面或磁盘文件不存在）、`500 Internal Server Error`（解密失败）。

### `GET /_sod/custom-charts/:id/raw`

直接以 `text/csv; charset=utf-8` 返回解密后的明文 CSV 谱面内容。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：`Content-Type: text/csv; charset=utf-8`，附带 `Access-Control-Allow-Origin: *`，Body 为明文谱面 CSV 字节流。
- **错误状态**：`404 Not Found` / `500 Internal Server Error`。

### `GET /_sod/custom-charts/:id/audio`

下载自制谱音频文件（源音频或转换后的 `.acb`/`.awb`）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**（`ChartAudioQuery`）：
  - `kind`（`string`，默认 `"source"`）：可选 `"source"`（源音频）、`"acb"`、`"awb"`（不区分大小写，其他值均回退为源音频）。
- **请求体**：无
- **响应体（`200 OK`）**：二进制音频流，`Content-Type` 根据后缀匹配（`audio/mpeg` / `audio/wav` / `audio/ogg` / `audio/flac` / `audio/mp4` / `application/octet-stream`），`Content-Disposition: inline; filename="<fname>"`。
- **错误状态**：`404 Not Found`（谱面不存在、未配置音频或文件丢失）。

### `POST /_sod/custom-charts/:id/convert-audio`

使用已保存的源音频重新执行 Criware `.acb`/`.awb` 转码，并同步更新数据库与 UGC 存储、清理自定义 Bundle 缓存并重建 MasterData/Catalog 覆盖层。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`，转码成功）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "audio_status": "converted",
    "audio_error": "",
    "has_acb": true,
    "has_awb": true,
    "encoder": "ffmpeg+criware"
  }
  ```
- **响应体（`200 OK`，转码失败）**：
  ```json
  {
    "ok": false,
    "id": 1,
    "audio_status": "failed",
    "audio_error": "<错误详情>"
  }
  ```
- **错误状态**：`404 Not Found`、`400 Bad Request`（无源音频文件）、`500 Internal Server Error`。

### `GET /_sod/custom-charts/:id/download`

以附件形式下载加密后的自制谱 `.enc` 文件。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：`Content-Type: application/octet-stream`，`Content-Disposition: attachment; filename="{music_id}_{filename}"`，Body 为原始加密谱面字节流。
- **错误状态**：`404 Not Found`。

### `POST /_sod/custom-charts/:id/approve`

审核通过自制谱，设置 `approval_status = "approved"` 与 `enabled = true` 并重建 MasterData/Catalog。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体（可选，`ApproveChartReq`）**：
  - `force`（`bool`，默认 `false`）：当谱面 `audio_status == "failed"` 时默认拒绝审核；传 `true` 可强制通过。
  ```json
  {
    "force": false
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "approval_status": "approved",
    "enabled": true
  }
  ```
- **错误状态**：`400 Bad Request`（音频转码失败且未传 `force: true`）、`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/custom-charts/:id/reject`

驳回自制谱，设置 `approval_status = "rejected"` 与 `enabled = false` 并重建 MasterData/Catalog。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "approval_status": "rejected",
    "enabled": false
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `PATCH /_sod/custom-charts/:id/toggle`

切换自制谱启用状态并重建 MasterData/Catalog。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体（`ToggleReq`）**：
  - `enabled`（`bool`，必填）
  ```json
  {
    "enabled": true
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "enabled": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `DELETE /_sod/custom-charts/:id`

删除自制谱数据库记录及磁盘谱面文件，并重建 MasterData/Catalog。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

---

## 2. 自定义活动管理（`content_admin.rs`）

路由 `/_sod/custom-events` 为多方法路由（`get(list_custom_events).post(upsert_custom_event)`）。

### `GET /_sod/custom-events`

列出所有自定义活动、实时激活状态与参与人数。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "events": [
      {
        "event_id": 900001,
        "name": "Winter Star Festival",
        "description": "Custom festival event",
        "event_type": 20,
        "start_date": "2026-12-01T00:00:00+00:00",
        "end_date": "2026-12-15T00:00:00+00:00",
        "enabled": true,
        "is_active": true,
        "bonus_attribute": 1,
        "point_multiplier": 1.5,
        "featured_music_ids": [20001, 1001],
        "point_rewards": [
          {
            "id": 1,
            "required_point": 1000,
            "thing_type": 13,
            "thing_id": 0,
            "thing_quantity": 300
          }
        ],
        "ranking_rewards": [
          {
            "target_highest_rank": 1,
            "target_lowest_rank": 10,
            "rewards": [
              {
                "thing_type": 13,
                "thing_id": 0,
                "thing_quantity": 1000
              }
            ]
          }
        ],
        "participant_count": 42,
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000
      }
    ]
  }
  ```

### `POST /_sod/custom-events`

新增或更新自定义活动，并重建 MasterData 与 Catalog 覆盖层。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体字段（`UpsertCustomEventReq`）**：
  - `event_id`（`i64?`，可选）：`null` 或 `<= 0` 时自动分配（`next_custom_event_id`，起始默认 `900001`）。
  - `name`（`string`，必填，不可为空白）。
  - `description`（`string`，默认 `""`）。
  - `event_type`（`i64`，默认 `20`）。
  - `start_date`（`string?`，默认当前时间前 1 分钟的 RFC3339 字符串）。
  - `end_date`（`string?`，默认当前时间 + `duration_days.max(1)` 天的 RFC3339 字符串）。
  - `duration_days`（`i64`，默认 `14`）：仅在未提供 `end_date` 时生效。
  - `enabled`（`bool`，默认 `true`）。
  - `bonus_attribute`（`i64`，默认 `0`）。
  - `point_multiplier`（`f64`，默认 `1.0`，服务端下限钳位 `>= 0.1`）。
  - `featured_music_ids`（`i64[]`，默认 `[]`）。
  - `point_rewards`（`JSON[]`，默认 `[]`）：积分里程碑奖励数组。
  - `ranking_rewards`（`JSON[]`，默认 `[]`）：排行结算奖励区间数组。
  - `master_override_json`（`JSON?`，默认 `null` -> `"{}"`）。
- **请求体示例**：
  ```json
  {
    "event_id": null,
    "name": "Winter Star Festival",
    "description": "Custom festival event",
    "event_type": 20,
    "start_date": "2026-12-01T00:00:00Z",
    "end_date": "2026-12-15T00:00:00Z",
    "duration_days": 14,
    "enabled": true,
    "bonus_attribute": 1,
    "point_multiplier": 1.5,
    "featured_music_ids": [20001, 1001],
    "point_rewards": [
      {
        "id": 1,
        "required_point": 1000,
        "thing_type": 13,
        "thing_id": 0,
        "thing_quantity": 300
      }
    ],
    "ranking_rewards": [
      {
        "target_highest_rank": 1,
        "target_lowest_rank": 10,
        "rewards": [
          {
            "thing_type": 13,
            "thing_id": 0,
            "thing_quantity": 1000
          }
        ]
      }
    ],
    "master_override_json": {
      "titleImageId": 1
    }
  }
  ```
- **响应体（`200 OK`，`event` 为 `CustomEventRecord` 序列化结果）**：
  ```json
  {
    "ok": true,
    "event_id": 900001,
    "event": {
      "event_id": 900001,
      "name": "Winter Star Festival",
      "description": "Custom festival event",
      "event_type": 20,
      "start_date": "2026-12-01T00:00:00Z",
      "end_date": "2026-12-15T00:00:00Z",
      "enabled": true,
      "bonus_attribute": 1,
      "point_multiplier": 1.5,
      "featured_music_ids_json": "[20001,1001]",
      "point_rewards_json": "[{\"id\":1,\"required_point\":1000,\"thing_id\":0,\"thing_quantity\":300,\"thing_type\":13}]",
      "ranking_rewards_json": "[{\"rewards\":[{\"thing_id\":0,\"thing_quantity\":1000,\"thing_type\":13}],\"target_highest_rank\":1,\"target_lowest_rank\":10}]",
      "master_override_json": "{\"titleImageId\":1}",
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000
    }
  }
  ```
- **错误状态**：`400 Bad Request`（`name` 为空）、`500 Internal Server Error`。

### `PATCH /_sod/custom-events/:event_id/toggle`

启用或禁用指定自定义活动并重建 MasterData/Catalog。

- **鉴权**：Admin 鉴权
- **Path 参数**：`event_id`（`i64`）
- **Query 参数**：无
- **请求体（`ToggleReq`）**：
  - `enabled`（`bool`，必填）
  ```json
  {
    "enabled": false
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "enabled": false
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `DELETE /_sod/custom-events/:event_id`

删除指定自定义活动并重建 MasterData/Catalog。

- **鉴权**：Admin 鉴权
- **Path 参数**：`event_id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `GET /_sod/custom-events/:event_id/leaderboard`

查询指定自定义活动的实时积分排行榜。

- **鉴权**：Admin 鉴权
- **Path 参数**：`event_id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "event_id": 900001,
    "event_name": "Winter Star Festival",
    "leaderboard": [
      {
        "rank": 1,
        "user_id": 10001,
        "name": "PlayerOne",
        "points": 15200,
        "claimed_tiers": [1, 2],
        "updated_at": 1734000000000000
      }
    ]
  }
  ```
- **错误状态**：`404 Not Found`。

### `POST /_sod/custom-events/:event_id/grant-points`

为指定玩家发放（或扣减）自定义活动积分，并自动触发未领取的里程碑奖励邮件发放。

- **鉴权**：Admin 鉴权
- **Path 参数**：`event_id`（`i64`）
- **Query 参数**：无
- **请求体（`GrantEventPointsReq`）**：
  - `user_id`（`i64`，必填）
  - `points`（`i64`，必填）
  ```json
  {
    "user_id": 10001,
    "points": 5000
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "event_id": 900001,
    "user_id": 10001,
    "total_points": 20200,
    "rewards_sent": 2
  }
  ```
- **错误状态**：`404 Not Found`（用户不存在）、`500 Internal Server Error`。

### `POST /_sod/custom-events/:event_id/distribute-ranking`

按照活动的 `ranking_rewards` 配置结算当前积分榜，并将对应区间奖励发送到玩家礼物箱（有效期 30 天）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`event_id`（`i64`）
- **Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "recipient_count": 10,
    "mail_count": 10
  }
  ```
- **错误状态**：`404 Not Found`（活动不存在）、`400 Bad Request`（未配置 `ranking_rewards`）。

---

## 3. 连通性测试与资源存储测试（`ops_admin.rs`）

### `POST /_sod/remote-forward/test`

测试远程转发游戏服务端 URL 的连通性（依次探测 `/api/Environment/Ping`，若 404 则回退探测 `/`）。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体（`TestRemoteForwardReq`）**：
  - `api_url`（`string`，必填，须以 `http://` 或 `https://` 开头）
  - `allow_insecure_tls`（`bool`，默认 `true`）
  ```json
  {
    "api_url": "https://example.com:5443",
    "allow_insecure_tls": true
  }
  ```
- **响应体（`200 OK`，成功）**：
  ```json
  {
    "ok": true,
    "latency_ms": 42,
    "status": 200
  }
  ```
- **响应体（`200 OK`，失败示例）**：
  ```json
  {
    "ok": false,
    "latency_ms": 0,
    "status": 0,
    "error": "api_url must start with http:// or https://"
  }
  ```

### `POST /_sod/assets/storage/test`

测试资源存储后端配置（`local` / `webdav` / `s3`）。注意：当 `webdav_assets.password` 或 `s3_assets.secret_access_key` 为空或 `"***"` 时，自动复用服务端当前配置中的已有密钥。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体（`JsonValue`，按 `kind` 区分）**：
  - 公共字段：`kind`（`string`，必填：`"local"` / `"webdav"` / `"s3"`，不区分大小写）
  - **1）`kind = "local"`**：`local_assets_dir`（`string?`，默认复用 `config.local_assets_dir`）
    ```json
    {
      "kind": "local",
      "local_assets_dir": "/data/assets"
    }
    ```
  - **2）`kind = "webdav"`**：`webdav_assets`（`WebDavAssetConfig?`，缺省时复用当前配置）
    ```json
    {
      "kind": "webdav",
      "webdav_assets": {
        "enabled": true,
        "base_url": "https://dav.example.com/remote.php/dav/files/user",
        "username": "user",
        "password": "***",
        "root_prefix": "sirius-assets",
        "allow_insecure_tls": false,
        "redirect_client": false
      }
    }
    ```
  - **3）`kind = "s3"`**：`s3_assets`（`S3AssetConfig?`，缺省时复用当前配置）
    ```json
    {
      "kind": "s3",
      "s3_assets": {
        "enabled": true,
        "endpoint": "https://s3.example.com",
        "region": "auto",
        "bucket": "sirius-assets",
        "prefix": "production",
        "access_key_id": "AKIAEXAMPLE",
        "secret_access_key": "***",
        "path_style": true,
        "public_base_url": "https://cdn.example.com/sirius-assets",
        "allow_insecure_tls": false
      }
    }
    ```
- **响应体（`200 OK`）**：
  - **`local`**：
    ```json
    {
      "ok": true,
      "path": "/data/assets",
      "entry_count": 4,
      "subdirs": ["2d-assets", "3d-assets", "cri-assets"]
    }
    ```
  - **`webdav` / `s3`**：
    ```json
    {
      "ok": true,
      "status": 207,
      "latency_ms": 85,
      "error": null
    }
    ```
- **错误状态**：`400 Bad Request`（`kind` 非法或 `webdav_assets`/`s3_assets` 反序列化失败）。

---

## 4. 公告管理（`ops_admin.rs`）

路由 `/_sod/announcements` 为多方法路由（`get(list_announcements).post(upsert_announcement)`）。

### `GET /_sod/announcements`

列出全部公告（包含未启用与过期的公告）。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "announcements": [
      {
        "id": 1,
        "title": "Server Maintenance Notice",
        "body": "Maintenance completed.",
        "content": "Maintenance completed.",
        "banner_path": "/static/banner_01.png",
        "category": 1,
        "notification_tab_category": 1,
        "notification_category": 1,
        "is_confirmation": false,
        "sort_order": -100,
        "enabled": true,
        "posting_at": "2026-12-15T08:00:00+00:00",
        "last_updated_at": "2026-12-15T08:00:00+00:00",
        "start_at": "2026-12-15T00:00:00Z",
        "end_at": "2026-12-31T23:59:59Z",
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000
      }
    ]
  }
  ```

### `POST /_sod/announcements`

创建或更新公告。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体字段（`JsonValue`）**：
  - `id`（`i64`，默认 `0`）：`> 0` 时更新对应公告。
  - `title`（`string`，必填，去空白后不可为空）。
  - `body`（`string`，别名 `content`，默认 `""`）。
  - `banner_path`（`string`，默认 `""`）。
  - `notification_category`（`i64`，别名 `category`，默认 `1`）。
  - `notification_tab_category`（`i64`，默认 `1`）。
  - `is_confirmation`（`bool`，默认 `false`）。
  - `sort_order`（`i64`，默认 `0`）。
  - `enabled`（`bool`，默认 `true`）。
  - `posting_at`（`string`，可选；为空时保留原值或设为当前 RFC3339 时间）。
  - `start_at`（`string`，默认 `""`）。
  - `end_at`（`string`，默认 `""`）。
- **请求体示例**：
  ```json
  {
    "id": 0,
    "title": "Server Maintenance Notice",
    "body": "Maintenance completed.",
    "content": "Maintenance completed.",
    "banner_path": "/static/banner_01.png",
    "notification_category": 1,
    "category": 1,
    "notification_tab_category": 1,
    "is_confirmation": false,
    "sort_order": 0,
    "enabled": true,
    "posting_at": "2026-12-15T08:00:00Z",
    "start_at": "2026-12-15T00:00:00Z",
    "end_at": "2026-12-31T23:59:59Z"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "announcement": {
      "id": 1,
      "title": "Server Maintenance Notice",
      "body": "Maintenance completed.",
      "content": "Maintenance completed.",
      "banner_path": "/static/banner_01.png",
      "category": 1,
      "notification_tab_category": 1,
      "notification_category": 1,
      "is_confirmation": false,
      "sort_order": 0,
      "enabled": true,
      "posting_at": "2026-12-15T08:00:00Z",
      "last_updated_at": "2026-12-15T08:00:00+00:00",
      "start_at": "2026-12-15T00:00:00Z",
      "end_at": "2026-12-31T23:59:59Z",
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000
    }
  }
  ```
- **错误状态**：`400 Bad Request`（`title` 为空）、`500 Internal Server Error`。

### `DELETE /_sod/announcements/:id`

删除指定公告。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/announcements/:id/toggle`

翻转公告的 `enabled` 状态并更新 `last_updated_at` / `updated_at`。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "announcement": {
      "id": 1,
      "title": "Server Maintenance Notice",
      "enabled": false
    }
  }
  ```
  > 注：`announcement` 返回完整的 `announcement_to_json` 对象（字段同 `GET /_sod/announcements`）。
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/announcements/:id/pin`

切换公告置顶状态：若 `sort_order < 0` 则重置为 `0`，否则设为 `-100`。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "announcement": {
      "id": 1,
      "title": "Server Maintenance Notice",
      "sort_order": -100
    }
  }
  ```
  > 注：`announcement` 返回完整的 `announcement_to_json` 对象。
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

---

## 5. 登录奖励管理（`ops_admin.rs`）

路由 `/_sod/login-bonuses` 为多方法路由（`get(list_login_bonuses).post(upsert_login_bonus)`）。

### `GET /_sod/login-bonuses`

列出所有登录奖励配置（含未启用项）。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "login_bonuses": [
      {
        "id": 1,
        "login_bonus_id": 1,
        "title": "7-Day Welcome Bonus",
        "bonus_type": 1,
        "layout_type": 1,
        "start_date": "2026-12-01T00:00:00Z",
        "end_date": "2026-12-31T23:59:59Z",
        "message_template": "Day {day} reward!",
        "background_image_path": "/static/lb_bg.png",
        "cardboard_image_path": "/static/lb_card.png",
        "logo_image_path": "/static/lb_logo.png",
        "total_days": 7,
        "is_loop": true,
        "sort_order": 0,
        "details": [
          {
            "login_count": 1,
            "thing_type": 13,
            "thing_id": 0,
            "thing_quantity": 300
          }
        ],
        "rewards": [
          {
            "login_count": 1,
            "thing_type": 13,
            "thing_id": 0,
            "thing_quantity": 300
          }
        ],
        "navigation_spine_id": "110010",
        "voice_asset_id": "vo_001",
        "send_to_inbox": false,
        "enabled": true,
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000
      }
    ]
  }
  ```

### `POST /_sod/login-bonuses`

创建或更新登录奖励配置。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体字段（`JsonValue`）**：
  - `login_bonus_id`（`i64`，别名 `id`，默认 `0`）：`> 0` 时更新已有配置。
  - `title`（`string`，必填，不可为空白）。
  - `bonus_type`（`i64`，默认 `1`）。
  - `layout_type`（`i64`，默认 `1`）。
  - `start_date`（`string`，可选；为空时保留原值或设为当前 RFC3339 时间）。
  - `end_date`（`string`，默认 `""`）。
  - `message_template`（`string`，默认 `""`）。
  - `background_image_path`（`string`，默认 `""`）。
  - `cardboard_image_path`（`string`，默认 `""`）。
  - `logo_image_path`（`string`，默认 `""`）。
  - `details`（`array | JSON string`，别名 `rewards`、`details_json`，默认 `[]`）：每日奖励明细，支持 `login_count`、`thing_type`、`thing_id`、`thing_quantity`。
  - `total_days`（`i64`，默认取 `details.len().max(1)`，解析失败默认 `7`）。
  - `is_loop`（`bool`，默认 `true`）。
  - `sort_order`（`i64`，默认 `0`）。
  - `navigation_spine_id`（`string`，默认 `""`）。
  - `voice_asset_id`（`string`，默认 `""`）。
  - `send_to_inbox`（`bool`，默认 `false`）。
  - `enabled`（`bool`，默认 `true`）。
- **请求体示例**：
  ```json
  {
    "login_bonus_id": 0,
    "id": 0,
    "title": "7-Day Welcome Bonus",
    "bonus_type": 1,
    "layout_type": 1,
    "start_date": "2026-12-01T00:00:00Z",
    "end_date": "2026-12-31T23:59:59Z",
    "message_template": "Day {day} reward!",
    "background_image_path": "/static/lb_bg.png",
    "cardboard_image_path": "/static/lb_card.png",
    "logo_image_path": "/static/lb_logo.png",
    "total_days": 2,
    "is_loop": true,
    "sort_order": 0,
    "details": [
      {
        "login_count": 1,
        "thing_type": 13,
        "thing_id": 0,
        "thing_quantity": 300
      },
      {
        "login_count": 2,
        "thing_type": 12,
        "thing_id": 0,
        "thing_quantity": 50000
      }
    ],
    "navigation_spine_id": "110010",
    "voice_asset_id": "vo_001",
    "send_to_inbox": false,
    "enabled": true
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "login_bonus_id": 1,
    "login_bonus": {
      "id": 1,
      "login_bonus_id": 1,
      "title": "7-Day Welcome Bonus",
      "bonus_type": 1,
      "layout_type": 1,
      "start_date": "2026-12-01T00:00:00Z",
      "end_date": "2026-12-31T23:59:59Z",
      "message_template": "Day {day} reward!",
      "background_image_path": "/static/lb_bg.png",
      "cardboard_image_path": "/static/lb_card.png",
      "logo_image_path": "/static/lb_logo.png",
      "total_days": 2,
      "is_loop": true,
      "sort_order": 0,
      "details": [
        {
          "login_count": 1,
          "thing_type": 13,
          "thing_id": 0,
          "thing_quantity": 300
        }
      ],
      "rewards": [
        {
          "login_count": 1,
          "thing_type": 13,
          "thing_id": 0,
          "thing_quantity": 300
        }
      ],
      "navigation_spine_id": "110010",
      "voice_asset_id": "vo_001",
      "send_to_inbox": false,
      "enabled": true,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000
    }
  }
  ```
- **错误状态**：`400 Bad Request`（`title` 为空）、`500 Internal Server Error`。

### `DELETE /_sod/login-bonuses/:id`

删除指定登录奖励配置。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

---

## 6. 兑换码（CDKey）管理（`ops_admin.rs`）

路由 `/_sod/cdkeys` 为多方法路由（`get(list_cdkeys).post(upsert_cdkey)`）。

### `GET /_sod/cdkeys`

列出所有兑换码及其使用计数与奖励内容。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "cdkeys": [
      {
        "code": "SOD-2026WINTER",
        "title": "Winter Gift",
        "description": "Free jewels for players",
        "rewards": [
          {
            "thing_type": 13,
            "thing_id": 0,
            "thing_quantity": 1000
          }
        ],
        "max_uses": 100,
        "used_count": 3,
        "per_user_limit": 1,
        "expires_at": 0,
        "enabled": true,
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000
      }
    ]
  }
  ```

### `POST /_sod/cdkeys`

创建或更新兑换码；未传 `code`（或为空白）时自动生成形如 `SOD-XXXXXXXXXX` 的 10 位随机码。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体字段（`JsonValue`）**：
  - `code`（`string`，可选，默认自动生成 `SOD-XXXXXXXXXX`）。
  - `title`（`string`，默认 `"Gift"`）。
  - `description`（`string`，默认 `""`）。
  - `rewards`（`array | JSON string`，别名 `rewards_json`，默认 `[]`）：奖励项支持 `thing_type`（默认 `13`）、`thing_id`（默认 `0`）、`thing_quantity`（别名 `quantity`，默认 `1`）。
  - `max_uses`（`i64`，默认 `100`）。
  - `per_user_limit`（`i64`，默认 `1`）。
  - `expires_at`（`i64`，默认 `0`，微秒时间戳或 `0` 表示永不过期）。
  - `enabled`（`bool`，默认 `true`）。
- **请求体示例**：
  ```json
  {
    "code": "SOD-2026WINTER",
    "title": "Winter Gift",
    "description": "Free jewels for players",
    "rewards": [
      {
        "thing_type": 13,
        "thing_id": 0,
        "thing_quantity": 1000
      }
    ],
    "max_uses": 100,
    "per_user_limit": 1,
    "expires_at": 0,
    "enabled": true
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "code": "SOD-2026WINTER",
    "cdkey": {
      "code": "SOD-2026WINTER",
      "title": "Winter Gift",
      "description": "Free jewels for players",
      "rewards": [
        {
          "thing_type": 13,
          "thing_id": 0,
          "thing_quantity": 1000
        }
      ],
      "max_uses": 100,
      "used_count": 0,
      "per_user_limit": 1,
      "expires_at": 0,
      "enabled": true,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000
    }
  }
  ```
- **错误状态**：`500 Internal Server Error`。

### `DELETE /_sod/cdkeys/:code`

删除指定兑换码。

- **鉴权**：Admin 鉴权
- **Path 参数**：`code`（`string`，自动 `trim()`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

---

## 7. Web 商店（Web Shop）管理（`ops_admin.rs`）

路由 `/_sod/web-shop` 为多方法路由（`get(list_web_shop_offers).post(upsert_web_shop_offer)`）。

### `GET /_sod/web-shop`

列出所有 Web Shop 商品（含未启用商品）。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "offers": [
      {
        "id": 1,
        "offer_id": 1,
        "title": "Starter Pack",
        "description": "Free starter gift",
        "category": "general",
        "price_label": "Free",
        "jewel_shop_item_master_id": 0,
        "rewards": [
          {
            "thing_type": 13,
            "thing_id": 0,
            "thing_quantity": 1500
          }
        ],
        "max_claims": 1,
        "max_claims_per_user": 1,
        "enabled": true,
        "sort_order": 0,
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000
      }
    ]
  }
  ```

### `POST /_sod/web-shop`

创建或更新 Web Shop 商品。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体字段（`JsonValue`）**：
  - `offer_id`（`i64`，别名 `id`，默认 `0`）：`> 0` 时更新已有商品。
  - `title`（`string`，必填，不可为空白）。
  - `description`（`string`，默认 `""`）。
  - `category`（`string`，默认 `"general"`）。
  - `price_label`（`string`，默认 `"Free"`）。
  - `jewel_shop_item_master_id`（`i64`，默认 `0`）。
  - `rewards`（`array | JSON string`，别名 `rewards_json`，默认 `[]`）。
  - `max_claims_per_user`（`i64`，别名 `max_claims`，默认 `1`）。
  - `enabled`（`bool`，默认 `true`）。
  - `sort_order`（`i64`，默认 `0`）。
- **请求体示例**：
  ```json
  {
    "offer_id": 0,
    "id": 0,
    "title": "Starter Pack",
    "description": "Free starter gift",
    "category": "general",
    "price_label": "Free",
    "jewel_shop_item_master_id": 0,
    "rewards": [
      {
        "thing_type": 13,
        "thing_id": 0,
        "thing_quantity": 1500
      }
    ],
    "max_claims_per_user": 1,
    "max_claims": 1,
    "enabled": true,
    "sort_order": 0
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "offer_id": 1,
    "offer": {
      "id": 1,
      "offer_id": 1,
      "title": "Starter Pack",
      "description": "Free starter gift",
      "category": "general",
      "price_label": "Free",
      "jewel_shop_item_master_id": 0,
      "rewards": [
        {
          "thing_type": 13,
          "thing_id": 0,
          "thing_quantity": 1500
        }
      ],
      "max_claims": 1,
      "max_claims_per_user": 1,
      "enabled": true,
      "sort_order": 0,
      "created_at": 1734000000000000,
      "updated_at": 1734000000000000
    }
  }
  ```
- **错误状态**：`400 Bad Request`（`title` 为空）、`500 Internal Server Error`。

### `DELETE /_sod/web-shop/:id`

删除指定 Web Shop 商品。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

---

## 8. 静态媒体资源管理（`ops_admin.rs`）

路由 `/_sod/static-media` 为多方法路由（`get(list_static_media).post(upload_static_media)`），并挂载 `DefaultBodyLimit::max(32 * 1024 * 1024)`（**32 MB**）。

### `GET /_sod/static-media`

列出 `static_uploads_dir` 下已上传的静态媒体文件（自动跳过隐藏文件及 `.gz` / `.astc` 伴随文件，按修改时间倒序排列）。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "files": [
      {
        "name": "banner_01.png",
        "size": 102400,
        "size_bytes": 102400,
        "has_gz": true,
        "url": "/static/banner_01.png",
        "modified_at": 1734000000
      }
    ]
  }
  ```

### `POST /_sod/static-media`

上传静态媒体文件，自动生成 `<name>.gz`；若为 `.png`/`.jpg`/`.jpeg`/`.webp` 图片，还会尝试预编码生成 `<stem>.astc.gz` 供移动端加载，并异步推送至 UGC 存储。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **Body 限制**：`DefaultBodyLimit` **32 MB**（`32 * 1024 * 1024`）
- **请求体（`UploadStaticMediaReq`）**：
  - `name`（`string`，必填，文件名不可为空、不可包含 `..` 或以 `.gz` 结尾）
  - `data_base64`（`string`，必填，标准 Base64 编码）
  ```json
  {
    "name": "banner_01.png",
    "data_base64": "iVBORw0KGgoAAAANSUhEUg..."
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "name": "banner_01.png",
    "size_bytes": 102400,
    "gz_size_bytes": 98304,
    "astc_gz_size_bytes": 65536,
    "url": "/static/banner_01.png"
  }
  ```
- **错误状态**：`400 Bad Request`（文件名或 Base64 非法）、`500 Internal Server Error`。

### `DELETE /_sod/static-media/:name`

删除指定静态媒体及其伴随 `.gz`、`.astc.gz`、`.astc` 文件（并触发 UGC 存储删除）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`name`（`string`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`400 Bad Request`（文件名非法）、`404 Not Found`（本地文件不存在且未启用 `ugc_storage`）。

---

## 9. 敏感词过滤自维护（`ops_admin.rs`）

### `GET /_sod/sensitive-words`

获取敏感词引擎当前配置、运行时统计、自定义词库、白名单及外挂词库文件前 200 条预览。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "config": {
      "enabled": true,
      "action": "reject",
      "enable_builtin_cn_lexicon": true,
      "extra_words_file": "/data/sensitive_words.txt",
      "custom_words": ["badword1"],
      "whitelist_words": ["goodword1"]
    },
    "stats": {
      "enabled": true,
      "action": "reject",
      "enable_builtin_cn_lexicon": true,
      "builtin_count": 1200,
      "custom_count": 1,
      "file_count": 500,
      "whitelist_count": 1,
      "total_active_count": 1700,
      "active_file_path": "/data/sensitive_words.txt",
      "lexicon_source": "builtin+custom+file"
    },
    "custom_words": ["badword1"],
    "whitelist_words": ["goodword1"],
    "file_path": "/data/sensitive_words.txt",
    "file_words_preview": ["word1", "word2"],
    "file_words_count": 500
  }
  ```

### `POST /_sod/sensitive-words/words`

增删或替换 `custom_words` 或 `whitelist_words`，保存 `config.json` 并热重建敏感词 Trie。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体（`MutateWordsReq`）**：
  - `list`（`string`，必填）：`"whitelist"`（操作白名单，不区分大小写）或其他值（操作 `custom_words`）。
  - `mode`（`string`，必填）：`"add"` / `"remove"` / `"replace"`（不区分大小写）。
  - `words`（`string[]`，默认 `[]`）：每项按 `\n`、`\r`、`,`、`，` 自动拆分并去重。
  ```json
  {
    "list": "custom",
    "mode": "add",
    "words": ["spam_word_1", "spam_word_2"]
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "list": "custom",
    "words": ["badword1", "spam_word_1", "spam_word_2"],
    "custom_words": ["badword1", "spam_word_1", "spam_word_2"],
    "whitelist_words": ["goodword1"],
    "stats": {
      "enabled": true,
      "action": "reject",
      "enable_builtin_cn_lexicon": true,
      "builtin_count": 1200,
      "custom_count": 3,
      "file_count": 500,
      "whitelist_count": 1,
      "total_active_count": 1702,
      "active_file_path": "/data/sensitive_words.txt",
      "lexicon_source": "builtin+custom+file"
    }
  }
  ```
- **错误状态**：`400 Bad Request`（未知 `mode`）、`500 Internal Server Error`。

### `POST /_sod/sensitive-words/import-file`

将文本词库写入外挂敏感词文件（要求路径位于 `data_dir` 内或等于当前已配置的 `extra_words_file`），保存配置并热重建引擎。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **Body 限制**：`DefaultBodyLimit` **16 MB**（`16 * 1024 * 1024`）
- **请求体（`ImportWordsFileReq`）**：
  - `content`（`string`，必填）：逐行词库文本（自动忽略空行与 `#` 注释行并去重）。
  - `append`（`bool`，默认 `true`）：`true` 时与原文件合并去重，`false` 时覆盖。
  - `file_path`（`string?`，默认 `null`）：自定义保存路径，须位于 `data_dir` 内。
  ```json
  {
    "content": "# extra words\nword_a\nword_b\n!whitelist_word",
    "append": true,
    "file_path": "sensitive_words.txt"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "file_path": "/data/sensitive_words.txt",
    "file_words_count": 503,
    "imported_words_count": 502,
    "stats": {
      "enabled": true,
      "action": "reject",
      "enable_builtin_cn_lexicon": true,
      "builtin_count": 1200,
      "custom_count": 3,
      "file_count": 502,
      "whitelist_count": 2,
      "total_active_count": 1705,
      "active_file_path": "/data/sensitive_words.txt",
      "lexicon_source": "builtin+custom+file"
    }
  }
  ```
- **错误状态**：`400 Bad Request`（`file_path` 超出 `data_dir`）、`500 Internal Server Error`。

### `GET /_sod/sensitive-words/export-file`

导出整合后的纯文本敏感词库（含 `!` 前缀白名单、`custom_words` 与外挂词库文件内容）。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：`Content-Type: text/plain; charset=utf-8`，`Content-Disposition: attachment; filename="sensitive_words.txt"`，Body 为词库文本。

### `POST /_sod/sensitive-words/test`

使用当前敏感词引擎对输入文本执行检测与脱敏预览（即使全局 `enabled = false` 也会强制构建临时 Trie 执行检测）。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体（`TestSensitiveReq`）**：
  - `text`（`string`，必填）
  ```json
  {
    "text": "这是一段包含测试敏感词的文本"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "enabled": true,
    "action": "reject",
    "hit": true,
    "matched": ["测试敏感词"],
    "masked": "这是一段包含*****的文本"
  }
  ```

### `POST /_sod/sensitive-words/reload`

从当前配置与磁盘词库文件重新构建敏感词 Trie 引擎。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "stats": {
      "enabled": true,
      "action": "reject",
      "enable_builtin_cn_lexicon": true,
      "builtin_count": 1200,
      "custom_count": 3,
      "file_count": 502,
      "whitelist_count": 2,
      "total_active_count": 1705,
      "active_file_path": "/data/sensitive_words.txt",
      "lexicon_source": "builtin+custom+file"
    }
  }
  ```

### `POST /_sod/sensitive-words/sync-github`

从上游仓库 `konsheng/Sensitive-lexicon`（支持 `config.github_mirror` 镜像）下载主分支 ZIP，提取 `Vocabulary/*.txt` 并写入外挂敏感词文件（保留已有文件中的 `!whitelist` 覆盖项）并重建引擎。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体（可选，`SyncGithubWordsReq`）**：
  - `include_tencent`（`bool`，默认 `false`）：是否包含体积较大的 `零时-Tencent.txt` 词表。
  ```json
  {
    "include_tencent": false
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "source": "konsheng/Sensitive-lexicon",
    "files_count": 12,
    "imported_words_count": 18420,
    "file_path": "/data/sensitive_words.txt",
    "stats": {
      "enabled": true,
      "action": "reject",
      "enable_builtin_cn_lexicon": true,
      "builtin_count": 1200,
      "custom_count": 3,
      "file_count": 18420,
      "whitelist_count": 2,
      "total_active_count": 19623,
      "active_file_path": "/data/sensitive_words.txt",
      "lexicon_source": "builtin+custom+file"
    }
  }
  ```
- **错误状态**：`500 Internal Server Error`、`502 Bad Gateway`（下载或 ZIP 解析失败）。

---

## 10. Web 门户用户与绑定管理（`ops_admin.rs`）

### `GET /_sod/web-users`

列出所有 Web Portal 账号及其已绑定的游戏账号详情。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "web_users": [
      {
        "web_user_id": 1,
        "username": "alice",
        "display_name": "Alice",
        "email": "alice@example.com",
        "email_verified": true,
        "disabled": false,
        "active_game_user_id": 10001,
        "role": "admin",
        "created_at": 1734000000000000,
        "updated_at": 1734000000000000,
        "bindings": [
          {
            "game_user_id": 10001,
            "name": "PlayerOne",
            "bound_at": 1734000000000000,
            "is_active": true
          }
        ]
      }
    ]
  }
  ```

### `POST /_sod/web-users/:id/toggle-disable`

禁用或启用指定 Web Portal 账号。禁止禁用当前调用者自身，且至少须保留 1 个未禁用的 `admin` 账号。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`，`web_user_id`）
- **Query 参数**：无
- **请求体（可选，`ToggleDisableReq`）**：
  - `disabled`（`bool?`，可选）：省略或为 `null` 时按 `!u.disabled` 翻转。
  ```json
  {
    "disabled": true
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "web_user_id": 2,
    "disabled": true
  }
  ```
- **错误状态**：`400 Bad Request`（禁用自己或最后一个活跃管理员）、`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/web-users/:id/reset-password`

管理员强制重置指定 Web 账号密码。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`，`web_user_id`）
- **Query 参数**：无
- **请求体（`ResetWebPasswordReq`）**：
  - `password`（`string`，必填，去空白后至少 4 个字符）
  ```json
  {
    "password": "NewStrongPassword123"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`400 Bad Request`（密码少于 4 位）、`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/web-users/:id/role`

修改 Web 账号角色（`"admin"` 或 `"player"`）。禁止移除当前调用者自身的管理员角色，且至少须保留 1 个活跃 `admin`。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`，`web_user_id`）
- **Query 参数**：无
- **请求体（`SetWebUserRoleReq`）**：
  - `role`（`string`，必填，仅允许 `"admin"` 或 `"player"`，不区分大小写）
  ```json
  {
    "role": "admin"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "web_user_id": 2,
    "role": "admin"
  }
  ```
- **错误状态**：`400 Bad Request`、`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/web-users/:id/email`

设置、变更或清空 Web 账号绑定邮箱。传空字符串 `""` 时解绑邮箱（`email_verified: false`）；传有效邮箱时直接校验域白名单、查重并标记为已验证（`email_verified: true`）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`，`web_user_id`）
- **Query 参数**：无
- **请求体（`SetWebUserEmailReq`）**：
  - `email`（`string`，必填；空字符串表示解绑）
  ```json
  {
    "email": "player@example.com"
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "web_user_id": 2,
    "email": "player@example.com",
    "email_verified": true
  }
  ```
- **错误状态**：`400 Bad Request`（邮箱格式或域名不合法）、`404 Not Found`、`409 Conflict`（邮箱已被其他账号绑定）、`500 Internal Server Error`。

### `DELETE /_sod/web-users/:id/bindings/:game_user_id`

解除 Web 账号与指定游戏账号之间的绑定关系。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`，`web_user_id`）、`game_user_id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`（绑定不存在）、`500 Internal Server Error`。

---

## 11. 开发者应用与 API Key 审核（`ops_admin.rs`）

### `GET /_sod/developers/applications`

列出所有 Open API 开发者应用申请及申请人信息。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "applications": [
      {
        "id": 1,
        "web_user_id": 2,
        "username": "dev_user",
        "display_name": "DevUser",
        "app_name": "Sirius Stats Bot",
        "description": "Community leaderboard bot",
        "contact": "dev@example.com",
        "requested_scopes": "read:leaderboards,read:public",
        "status": "pending",
        "review_note": "",
        "rate_limit_per_min": 60,
        "created_at": 1734000000000000,
        "reviewed_at": 0
      }
    ]
  }
  ```

### `POST /_sod/developers/applications/:id/approve`

批准开发者应用申请（可选覆盖授权 `scopes` 与每分钟限流 `rate_limit_per_min`）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体（可选，`ReviewDeveloperAppReq`）**：
  - `review_note`（`string`，默认 `""`）
  - `scopes`（`string?`，默认 `null`，非空时覆盖申请的 `requested_scopes`）
  - `rate_limit_per_min`（`i64?`，默认 `null`，`> 0` 时覆盖限流值）
  ```json
  {
    "review_note": "Approved for community bot",
    "scopes": "read:leaderboards,read:public",
    "rate_limit_per_min": 120
  }
  ```
- **响应体（`200 OK`，`application` 为 `DeveloperApplicationRecord`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "status": "approved",
    "application": {
      "id": 1,
      "web_user_id": 2,
      "app_name": "Sirius Stats Bot",
      "description": "Community leaderboard bot",
      "contact": "dev@example.com",
      "requested_scopes": "read:leaderboards,read:public",
      "status": "approved",
      "review_note": "Approved for community bot",
      "rate_limit_per_min": 120,
      "created_at": 1734000000000000,
      "reviewed_at": 1734000100000000
    }
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/developers/applications/:id/reject`

驳回开发者应用申请（`status` 置为 `"rejected"`）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体（可选，`ReviewDeveloperAppReq`）**：
  ```json
  {
    "review_note": "Insufficient description",
    "scopes": null,
    "rate_limit_per_min": null
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "status": "rejected",
    "application": {
      "id": 1,
      "web_user_id": 2,
      "app_name": "Sirius Stats Bot",
      "description": "Community leaderboard bot",
      "contact": "dev@example.com",
      "requested_scopes": "read:leaderboards,read:public",
      "status": "rejected",
      "review_note": "Insufficient description",
      "rate_limit_per_min": 60,
      "created_at": 1734000000000000,
      "reviewed_at": 1734000100000000
    }
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/developers/applications/:id/revoke`

吊销已批准的开发者应用（`status` 置为 `"revoked"`，同时禁用关联 API Key）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`）
- **Query 参数**：无
- **请求体（可选，`ReviewDeveloperAppReq`）**：
  ```json
  {
    "review_note": "Policy violation",
    "scopes": null,
    "rate_limit_per_min": null
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "id": 1,
    "status": "revoked",
    "application": {
      "id": 1,
      "web_user_id": 2,
      "app_name": "Sirius Stats Bot",
      "description": "Community leaderboard bot",
      "contact": "dev@example.com",
      "requested_scopes": "read:leaderboards,read:public",
      "status": "revoked",
      "review_note": "Policy violation",
      "rate_limit_per_min": 120,
      "created_at": 1734000000000000,
      "reviewed_at": 1734000200000000
    }
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `GET /_sod/developers/keys`

列出全服所有开发者 API Key（仅展示 `key_prefix`，不返回完整密钥或哈希）。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "keys": [
      {
        "key_id": 10,
        "web_user_id": 2,
        "username": "dev_user",
        "app_id": 1,
        "app_name": "Sirius Stats Bot",
        "name": "Production Key",
        "key_prefix": "sod_dev_a1b2c3",
        "scopes": "read:leaderboards,read:public",
        "enabled": true,
        "rate_limit_per_min": 120,
        "request_count": 350,
        "last_used_at": 1734000300000000,
        "created_at": 1734000100000000
      }
    ]
  }
  ```

### `DELETE /_sod/developers/keys/:key_id`

管理员强制吊销指定的开发者 API Key。

- **鉴权**：Admin 鉴权
- **Path 参数**：`key_id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

---

## 12. 实时房间、剧团监控与联赛结算（`ops_admin.rs`）

### `GET /_sod/realtime/rooms`

合并当前内存 Realtime Hub 快照与数据库持久化的多人 Live 房间列表。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "rooms": [
      {
        "hall_id": 1001,
        "room_id": "1001",
        "key_code": "123456",
        "hall_type": 1,
        "live_setting_master_id": 101,
        "host_user_id": 10001,
        "host_name": "PlayerOne",
        "is_public": true,
        "status": 1,
        "selected_music_id": 20001,
        "member_count": 2,
        "max_members": 4,
        "members": [
          {
            "user_id": 10001,
            "member_id": 1,
            "user_name": "PlayerOne",
            "is_ready": true,
            "difficulty": 4,
            "score": 0
          }
        ]
      }
    ]
  }
  ```
  > 注：当房间仅来源于数据库快照时，`members` 数组元素为 `MultiRoomMemberRecord`（包含 `room_id`, `user_id`, `member_id`, `is_ready`, `difficulty`, `data_json`, `joined_at`）。

### `DELETE /_sod/realtime/rooms/:hall_id`

强制关闭指定多人房间（同时关闭 Realtime 内存会话并删除数据库记录）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`hall_id`（`string`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "hall_id": "1001",
    "closed": true
  }
  ```

### `GET /_sod/circles`

汇总全服玩家所属剧团（Circle）及其成员数量统计。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "circles": [
      {
        "circle_id": 5001,
        "id": 5001,
        "circle_id_str": "5001",
        "name": "Sirius Troupe",
        "description": "Welcome to Sirius Troupe",
        "member_count": 12,
        "data": {
          "name": "Sirius Troupe",
          "description": "Welcome to Sirius Troupe"
        }
      }
    ]
  }
  ```

### `GET /_sod/circles/:id/chats`

查看指定剧团的最近聊天记录（最多 200 条）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`string`，`circle_id`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "chats": [
      {
        "chat_id": 88,
        "id": 88,
        "circle_id": "5001",
        "user_id": 10001,
        "sender_name": "PlayerOne",
        "chat_type": 0,
        "message": "Hello everyone!",
        "content": "Hello everyone!",
        "stamp_master_id": 0,
        "created_at": 1734000000000000
      }
    ]
  }
  ```

### `DELETE /_sod/circles/:id/chats/:chat_id`

删除指定剧团内的某条聊天记录。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`string`，`circle_id`）、`chat_id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。

### `POST /_sod/leagues/:id/settle`

手动结算指定联赛赛季排行榜（Top 1000），按名次区间向玩家礼物箱发放宝石（`thing_type = 13`）与金币（`thing_type = 12`）（第 1 名 `3000`/`500000`，第 2~3 名 `2000`/`300000`，第 4~10 名 `1000`/`150000`，其余 `500`/`50000`，邮件有效期 30 天）。

- **鉴权**：Admin 鉴权
- **Path 参数**：`id`（`i64`，`season_id`，须为正整数）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "season_id": 1,
    "recipient_count": 25,
    "reward_count": 50
  }
  ```
- **错误状态**：`400 Bad Request`（`season_id <= 0`）。

---

## 13. MasterData 浏览器与热补丁（`ops_admin.rs`）

路由 `/_sod/masterdata/patches` 为多方法路由（`get(list_masterdata_patches).post(upsert_masterdata_patch)`）。

### `GET /_sod/masterdata/tables`

列出当前已加载的所有 MasterData 表名。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "tables": [
      "CharacterMaster",
      "MusicMaster",
      "LiveMaster",
      "PosterMaster"
    ]
  }
  ```

### `GET /_sod/masterdata/table/:name`

按关键字检索指定 MasterData 表中的行数据。

- **鉴权**：Admin 鉴权
- **Path 参数**：`name`（`string`，MasterData 表名）
- **Query 参数**（`MasterTableQuery`）：
  - `q`（`string`，默认 `""`）：关键字过滤串。
  - `limit`（`usize`，默认 `50`）：返回条数上限，服务端钳位至 `1..=2000`。
- **请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "table_name": "MusicMaster",
    "count": 1,
    "rows": [
      {
        "id": 1001,
        "title": "Sample Song"
      }
    ]
  }
  ```

### `GET /_sod/masterdata/patches`

列出当前全部 MasterData 行级热补丁记录。

- **鉴权**：Admin 鉴权
- **Path / Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "patches": [
      {
        "table_name": "MusicMaster",
        "row_id": 1001,
        "patch": {
          "title": "Patched Title"
        },
        "updated_at": 1734000000000000
      }
    ]
  }
  ```

### `POST /_sod/masterdata/patches`

新增或更新某张 MasterData 表指定 `row_id` 的行级热补丁，更新 `master_data_publish_timestamp` 并重建内存 MasterData 覆盖层。

- **鉴权**：Admin 鉴权
- **Path / Query 参数**：无
- **请求体（`UpsertMasterPatchReq`）**：
  - `table_name`（`string`，必填，去空白后不可为空）
  - `row_id`（`i64`，必填）
  - `patch`（`JSON Object`，必填，必须为 JSON 对象）
  ```json
  {
    "table_name": "MusicMaster",
    "row_id": 1001,
    "patch": {
      "title": "Patched Title"
    }
  }
  ```
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true,
    "table_name": "MusicMaster",
    "row_id": 1001
  }
  ```
- **错误状态**：`400 Bad Request`（`table_name` 为空或 `patch` 非 JSON 对象）、`500 Internal Server Error`。

### `DELETE /_sod/masterdata/patches/:table/:row_id`

删除指定的 MasterData 行级热补丁，更新发布时间戳并重建内存 MasterData。

- **鉴权**：Admin 鉴权
- **Path 参数**：`table`（`string`）、`row_id`（`i64`）
- **Query 参数 / 请求体**：无
- **响应体（`200 OK`）**：
  ```json
  {
    "ok": true
  }
  ```
- **错误状态**：`404 Not Found`、`500 Internal Server Error`。
