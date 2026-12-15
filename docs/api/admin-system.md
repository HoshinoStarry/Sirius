# Admin System & User Management API (`/_sod/*`)

> 返回 [API 总览](../API.md) · [Admin 总览](admin.md)

本文档为 Sirius (`server-of-dreams-mobile`) 管理后台系统与用户管理接口的完整参考文档，覆盖以下两个模块的路由定义：

- `rust/sod-core/src/server/admin.rs`（`router`）：**14 个路由路径 / 15 个 HTTP 端点**（系统鉴权、运行状态、日志总线、配置读写、邮件测试、资源同步与缓存、证书下载、SQLite 备份导入导出；不包含静态 Web 前端路由 `web_ui_router`）
- `rust/sod-core/src/server/user_admin.rs`（`router`）：**24 个路由路径 / 29 个 HTTP 端点**（游戏账号 CRUD、快捷维护、曲库全解、引继码与密码、设备会话吊销、礼物箱与直发邮件、`user_objects` 底层表编辑、单用户/全服存档导入导出与导出文件管理）

总计：**38 个路由路径 / 44 个 HTTP 端点**。

---

## 全局中间件与鉴权规则（`admin_cors_and_auth`）

`admin.rs::router` 对自身及其合并的子路由（含 `user_admin.rs`）统一挂载 `admin_cors_and_auth` 中间件。

### 1. CORS 响应头

- **预检请求**：所有 `OPTIONS` 请求直接返回 `204 No Content`。
- **响应头**：
  - `Access-Control-Allow-Origin: *`
  - `Access-Control-Allow-Methods: GET, POST, PATCH, DELETE, OPTIONS`
  - `Access-Control-Allow-Headers: Content-Type, Authorization, X-Admin-Token`
  - `Access-Control-Expose-Headers: Content-Disposition, Content-Length, X-Sod-Source`

### 2. 鉴权优先级与模式

Token 提取来源（按对应模式匹配）：
- 请求头 `X-Admin-Token: <token>`
- 请求头 `Authorization: Bearer <token>`（大小写不敏感匹配 `bearer ` 前缀）
- 查询参数 `?token=<url_encoded_token>`

按以下顺序判定调用者身份：

1. **Bootstrap 开放模式（`mode = "open"`）**：当 `config.admin_token.trim()` 为空 **且** 数据库中尚无任何 `web_users` 记录（`!has_any_web_user`）时无需凭据直接放行。
2. **静态管理员令牌（`mode = "admin_token"`）**：当 `config.admin_token` 非空，且上述任一位置提取到的 token 与之精确相等时放行。
3. **Web 管理员 JWT（`mode = "web_admin"`）**：通过 `decode_web_jwt(tok, &jwt_secret, true)` 校验 Web JWT 并在数据库中实时校验用户状态：
   - Token 缺失、无效或对应 `web_user_id` 不存在：`401 Unauthorized`
     ```json
     {
       "ok": false,
       "error": "unauthorized: admin login required",
       "error_code": "ADMIN_AUTH_REQUIRED"
     }
     ```
   - `web_users.disabled == true`：`403 Forbidden`
     ```json
     {
       "ok": false,
       "error": "web user disabled",
       "error_code": "WEB_USER_DISABLED",
       "username": "alice",
       "role": "admin"
     }
     ```
   - `web_users.role != "admin"`：`403 Forbidden`
     ```json
     {
       "ok": false,
       "error": "admin role required",
       "error_code": "ADMIN_ROLE_REQUIRED",
       "username": "alice",
       "role": "player"
     }
     ```

---

## 第一部分：系统与运维接口（`admin.rs`）

### 1. 检查管理鉴权状态

- **方法与路径**：`GET /_sod/auth/check`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "mode": "web_admin",
  "web_user": {
    "web_user_id": 1,
    "username": "admin",
    "display_name": "管理员",
    "role": "admin"
  }
}
```

> 说明：当鉴权模式为 `"open"` 或 `"admin_token"` 时，`web_user` 字段省略不返回。

---

### 2. 获取服务端运行时状态

- **方法与路径**：`GET /_sod/status`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "server_running": true,
  "vpn_running": false,
  "per_app_vpn": true,
  "lan_enabled": false,
  "live_notifications_enabled": true,
  "auto_start_vpn": false,
  "unlock_all_music": false,
  "admin_auth_required": true,
  "web_ui_available": true,
  "custom_chart_count": 3,
  "custom_event_count": 1,
  "http_port": 18080,
  "https_port": 18443,
  "realtime_port": 18444,
  "proxy_port": 18888,
  "github_mirror": "https://gh-proxy.com/",
  "server_version": "2.31.3",
  "asset_version": "1.96.0",
  "total_indexed_assets": 45210,
  "index_stats": [
    {
      "category": "2d-assets",
      "platform": "ios",
      "count": 18420
    }
  ],
  "cache_bytes": 10485760,
  "cache_max_mb": 512,
  "catalog_cached": [
    "ios",
    "android"
  ],
  "catalog_cached_count": 2,
  "master_tables_loaded": 215,
  "account_count": 12,
  "sync": {
    "running": false,
    "total_zips": 14,
    "done_zips": 14,
    "indexed_entries": 45210,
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
    "api_requests": 42,
    "dns_intercepted": 0,
    "lan_dns_running": false,
    "lan_ip": "",
    "lan_dns_port": 5353
  },
  "upstream_api_url": null
}
```

> 说明：当 `lan_enabled == true` 时，`http_port`、`https_port`、`realtime_port` 分别返回 `lan_http_port`、`lan_https_port`、`lan_realtime_port`。

---

### 3. 增量拉取服务端内存日志

- **方法与路径**：`GET /_sod/logs`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**（`LogsQuery`）：

| 参数名 | 类型 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- | --- |
| `category` | `string` | 否 | `null`（不过滤） | 按日志分类过滤；传 `"all"` 或不传返回全部分类 |
| `since_id` | `u64` | 否 | `0` | 仅返回 `id > since_id` 的日志条目（内存环形队列上限 `500` 条） |

- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "logs": [
    {
      "id": 101,
      "timestamp": "08:30:16.123",
      "level": "INFO",
      "category": "admin",
      "message": "配置已保存更新"
    }
  ]
}
```

---

### 4. 清空服务端内存日志

- **方法与路径**：`POST /_sod/logs/clear`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true
}
```

---

### 5. 读取当前配置

- **方法与路径**：`GET /_sod/config`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**脱敏规则（`redacted_config`）**：
- `database_url` 中的密码部分替换为 `***`（如 `mysql://user:***@host:3306/sod`）
- 以下字段非空时脱敏为 `"***"`：`webdav_assets.password`、`s3_assets.secret_access_key`、`ugc_storage.auth_token`、`email_verification.smtp_password`、`email_verification.http_api_key`、`turnstile.secret_key`

**响应示例（`200 OK`，直接序列化 `AppConfig`）**：

```json
{
  "data_dir": "/opt/sirius/data",
  "bind_addr": "127.0.0.1",
  "http_port": 18080,
  "https_port": 18443,
  "realtime_port": 18444,
  "proxy_port": 18888,
  "server_version": "2.31.3",
  "asset_version": "1.96.0",
  "master_data_publish_timestamp": 1790650219,
  "feature_maintenance_flags": "0",
  "maintenance": false,
  "maintenance_message": "",
  "stamina_recovery_seconds": 80,
  "grant_music_tickets": true,
  "jwt_secret": "sod-mobile-local-jwt-secret-change-me",
  "realtime_mode": {
    "mode": "h2c"
  },
  "database_url": "",
  "upstream_api_url": null,
  "asset_sources": [
    {
      "type": "local_zip_dir",
      "id": "local-zips",
      "name": "本地 ZIP 目录",
      "path": "/opt/sirius/data/zips",
      "enabled": true
    },
    {
      "type": "github_release",
      "id": "github-asset-of-dreams",
      "name": "asset-of-dreams (GitHub Release)",
      "repo": "Ryota537/asset-of-dreams",
      "tag": "1.96.0-7",
      "mirror_prefix": "",
      "token": "",
      "platforms": ["android", "ios"],
      "enabled": true
    }
  ],
  "asset_cache_max_mb": 512,
  "dns_upstream": "223.5.5.5:53",
  "custom_domains": {},
  "per_app_vpn": true,
  "lan_enabled": false,
  "lan_ip_override": "",
  "lan_dns_port": 5353,
  "lan_http_port": 18080,
  "lan_https_port": 18443,
  "lan_realtime_port": 18444,
  "live_notifications_enabled": true,
  "auto_start_vpn": false,
  "unlock_all_music": false,
  "admin_token": "",
  "web_dir": "",
  "local_assets_dir": "",
  "public_asset_url": "",
  "public_static_content_url": "",
  "disable_zip_streaming": false,
  "webdav_assets": {
    "enabled": false,
    "base_url": "",
    "username": "",
    "password": "",
    "root_prefix": "",
    "allow_insecure_tls": false,
    "redirect_client": false
  },
  "s3_assets": {
    "enabled": false,
    "endpoint": "",
    "region": "auto",
    "bucket": "",
    "prefix": "",
    "access_key_id": "",
    "secret_access_key": "",
    "path_style": true,
    "public_base_url": "",
    "allow_insecure_tls": false
  },
  "ugc_storage": {
    "enabled": false,
    "endpoint": "",
    "auth_token": "",
    "public_base_url": "",
    "allow_insecure_tls": false
  },
  "criware_converter_cmd": "",
  "require_web_takeover_login": false,
  "github_mirror": "https://gh-proxy.com/",
  "constants": {
    "rank_xp_per_stamina": 4.5,
    "lesson_star_points": 250,
    "lesson_rank_xp": 1500,
    "course_free_attempts": 2,
    "waive_missing_course_tickets": true,
    "unlimited_attempts": false
  },
  "player_portal": {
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
  "remote_forward": {
    "enabled": false,
    "api_url": "",
    "asset_url": "",
    "realtime_target": "",
    "forward_assets": true,
    "forward_realtime": true,
    "allow_insecure_tls": true
  },
  "sensitive_word_filter": {
    "enabled": false,
    "action": "reject",
    "enable_builtin_cn_lexicon": true,
    "extra_words_file": "",
    "custom_words": [],
    "whitelist_words": []
  },
  "email_verification": {
    "enabled": false,
    "require_on_register": true,
    "allowed_domains": ["qq.com", "gmail.com"],
    "provider": "smtp",
    "smtp_host": "",
    "smtp_port": 465,
    "smtp_tls": "tls",
    "smtp_username": "",
    "smtp_password": "",
    "http_endpoint": "",
    "http_api_key": "",
    "from_email": "",
    "from_name": "Sirius",
    "code_ttl_seconds": 600,
    "resend_cooldown_seconds": 60,
    "max_per_email_per_hour": 5,
    "max_per_ip_per_hour": 10,
    "max_verify_attempts": 5
  },
  "turnstile": {
    "enabled": false,
    "site_key": "",
    "secret_key": "",
    "expected_hostnames": []
  }
}
```

---

### 6. 局部更新并持久化配置

- **方法与路径**：`POST /_sod/config`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无

**合并与持久化行为**：
- 请求体必须为 JSON 对象（可仅传入需要修改的字段），否则返回 `400 Bad Request`。
- 嵌套对象 `webdav_assets`、`s3_assets`、`ugc_storage`、`email_verification`、`turnstile`、`player_portal`、`remote_forward`、`constants`、`sensitive_word_filter` 采用字段级浅合并（`merge_json_object`），保留未传字段。
- 若传入脱敏占位符（`database_url` 等于当前脱敏串，或上述密钥字段为 `"***"`），则保留原值不被覆盖。
- 反序列化为 `AppConfig` 后写入 `data_dir/config.json`，实时更新内存配置 `st.config` 与敏感词过滤器 `st.sensitive_words`。

**请求体示例（`serde_json::Value`，任意 `AppConfig` 字段子集）**：

```json
{
  "maintenance": false,
  "maintenance_message": "",
  "feature_maintenance_flags": "0",
  "unlock_all_music": true,
  "require_web_takeover_login": false,
  "constants": {
    "rank_xp_per_stamina": 4.5,
    "lesson_star_points": 250,
    "lesson_rank_xp": 1500,
    "course_free_attempts": 2,
    "waive_missing_course_tickets": true,
    "unlimited_attempts": false
  },
  "player_portal": {
    "enabled": true,
    "site_title": "Sirius",
    "allow_self_unlock_all_music": true
  },
  "sensitive_word_filter": {
    "enabled": true,
    "action": "reject",
    "enable_builtin_cn_lexicon": true
  }
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "config": {
    "data_dir": "/opt/sirius/data",
    "maintenance": false,
    "unlock_all_music": true
  }
}
```

> 错误响应：`400 Bad Request`（非 JSON 对象或反序列化 `AppConfig` 失败）或 `500 Internal Server Error`（写文件失败），格式 `{ "ok": false, "error": "..." }`。

---

### 7. 发送测试邮件

- **方法与路径**：`POST /_sod/email/test`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无

**请求体示例（`AdminTestEmailReq`）**：

```json
{
  "to_email": "admin@example.com"
}
```

**响应示例**：
- 成功（`200 OK`）：
  ```json
  {
    "ok": true
  }
  ```
- 邮箱格式无效（`400 Bad Request`）：
  ```json
  {
    "ok": false,
    "error": "invalid to_email"
  }
  ```
- 发送失败（`502 Bad Gateway`）：
  ```json
  {
    "ok": false,
    "error": "smtp connection failed"
  }
  ```

---

### 8. 触发资源索引同步

- **方法与路径**：`POST /_sod/assets/sync`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**行为说明**：在后台异步执行 `sync_all_sources_pipelined`，并联动预构建 Catalog 与 MasterData。

**响应示例（`200 OK`）**：
- 成功启动新任务：
  ```json
  {
    "ok": true,
    "started": true
  }
  ```
- 已有任务正在运行：
  ```json
  {
    "ok": true,
    "started": false,
    "message": "已有同步任务运行中"
  }
  ```

---

### 9. 查询资源同步进度

- **方法与路径**：`GET /_sod/assets/sync/progress`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`，`SyncProgress`）**：

```json
{
  "running": true,
  "total_zips": 14,
  "done_zips": 6,
  "indexed_entries": 21340,
  "current_zip": "2d-assets-ios-1.zip",
  "last_error": null
}
```

---

### 10. 预构建 Catalog 与 MasterData 缓存

- **方法与路径**：`POST /_sod/assets/prebuild-catalog`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：
- 成功启动：
  ```json
  {
    "ok": true,
    "started": true
  }
  ```
- 已有同步/构建任务运行中：
  ```json
  {
    "ok": true,
    "started": false,
    "message": "已有构建/同步任务运行中"
  }
  ```

---

### 11. 清理本地资源与目录缓存

- **方法与路径**：`POST /_sod/assets/cache/clear`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**行为说明**：清空 `AssetCache` 磁盘缓存，并调用 `catalog.invalidate()` 与 `masterdata.clear_cache()`。

**响应示例（`200 OK`）**：

```json
{
  "ok": true
}
```

---

### 12. 下载 Root CA 证书

- **方法与路径**：`GET /_sod/certs/ca.crt`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应说明（`200 OK`）**：
- `Content-Type: application/x-x509-ca-cert`
- `Content-Disposition: attachment; filename="sod-root-ca.crt"`
- 响应体：PEM 格式 X.509 Root CA 证书文本。

---

### 13. 下载 iOS/macOS CA 描述文件

- **方法与路径**：`GET /_sod/certs/sod.mobileconfig`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应说明（`200 OK`）**：
- `Content-Type: application/x-apple-aspen-config`
- `Content-Disposition: attachment; filename="sod-root-ca.mobileconfig"`
- 响应体：XML 格式 `.mobileconfig` 描述文件。

---

### 14. 导出 SQLite 全库文件

- **方法与路径**：`GET /_sod/db/export`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应说明（`200 OK` / `404 Not Found`）**：
- 成功时返回 `Content-Type: application/octet-stream`、`Content-Disposition: attachment; filename="sod.db"`，响应体为 SQLite 数据库二进制快照（快照失败时回退读取 `db_path()` 文件）。
- 无法读取数据库文件时返回 `404 Not Found`（空响应体）。

---

### 15. 导入 SQLite 全库文件

- **方法与路径**：`POST /_sod/db/import`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体大小限制**：`DefaultBodyLimit::max(128 * 1024 * 1024)`（**128 MB**）
- **请求体**：原始 SQLite 数据库二进制字节流（`Bytes`），必须以 `"SQLite format 3\0"` 魔数开头。

**响应示例**：
- 成功（`200 OK`）：
  ```json
  {
    "ok": true,
    "bytes": 2097152
  }
  ```
- 文件头无效或导入失败（`400 Bad Request`）：
  ```json
  {
    "ok": false,
    "error": "无效的 SQLite 文件"
  }
  ```

---

## 第二部分：游戏用户与存档管理接口（`user_admin.rs`）

### 16. 列出所有游戏账号摘要

- **方法与路径**：`GET /_sod/users`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "users": [
    {
      "user_id": 100001,
      "hash_user_id": "A1B2C3D4",
      "name": "Actor",
      "introduction": "Hello!",
      "platform": "Android",
      "player_rank": 50,
      "current_rank_point": 1200,
      "player_rank_limit": 50,
      "current_stamina": 120,
      "player_rate": 105.6,
      "league_class": 3,
      "main_character_master_id": 10101,
      "coin": 500000,
      "free_jewel": 12000,
      "paid_jewel": 0,
      "ban_level": 0,
      "warned_until": null,
      "tutorial_status": 99,
      "registered_at": 1730000000,
      "last_login_at": 1730100000,
      "friends_count": 2,
      "circle_id": "circle_1",
      "circle_name": "Sirius",
      "bound_web_user_id": 1,
      "bound_web_username": "player1",
      "score_stats": {
        "ap_count": 10,
        "fc_count": 25,
        "clear_count": 40,
        "played_charts": 42,
        "total_plays": 120
      },
      "counts": {
        "characters": 24,
        "character_bases": 20,
        "posters": 15,
        "accessories": 12,
        "costumes": 30,
        "musics": 180,
        "music_videos": 40,
        "items": 18,
        "parties": 5,
        "lives": 42,
        "missions": 85,
        "inbox_unclaimed": 2,
        "inbox_total": 10
      }
    }
  ]
}
```

---

### 17. 创建新游戏账号

- **方法与路径**：`POST /_sod/users`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**（`Option<Json<CreateUserReq>>`，可选；不传或空字符串时默认 `"Actor"`）：

```json
{
  "name": "Actor"
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "user": {
    "user_id": 100002,
    "hash_user_id": "E5F6G7H8",
    "name": "Actor",
    "introduction": "",
    "platform": "Android",
    "player_rank": 1,
    "current_rank_point": 0,
    "player_rank_limit": 50,
    "current_stamina": 50,
    "player_rate": 0.0,
    "league_class": 0,
    "main_character_master_id": null,
    "coin": 0,
    "free_jewel": 0,
    "paid_jewel": 0,
    "ban_level": 0,
    "warned_until": null,
    "tutorial_status": 0,
    "registered_at": 1730100000,
    "last_login_at": 0,
    "friends_count": 0,
    "circle_id": null,
    "circle_name": null,
    "bound_web_user_id": null,
    "bound_web_username": null,
    "score_stats": {
      "ap_count": 0,
      "fc_count": 0,
      "clear_count": 0,
      "played_charts": 0,
      "total_plays": 0
    },
    "counts": {
      "characters": 0,
      "character_bases": 0,
      "posters": 0,
      "accessories": 0,
      "costumes": 0,
      "musics": 0,
      "music_videos": 0,
      "items": 0,
      "parties": 0,
      "lives": 0,
      "missions": 0,
      "inbox_unclaimed": 0,
      "inbox_total": 0
    }
  }
}
```

---

### 18. 为全服所有用户解锁全部乐曲

- **方法与路径**：`POST /_sod/users/unlock-all-music-all`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**（`Option<Json<UnlockMusicReq>>`，可选，两字段默认值均为 `true`）：

```json
{
  "unlock_difficulties": true,
  "unlock_videos": true
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "account_count": 2,
  "total_added": 120,
  "total_updated": 10,
  "results": [
    {
      "user_id": 100001,
      "report": {
        "added": 60,
        "updated": 5,
        "total_music": 180,
        "videos_added": 20,
        "source": "masterdata"
      }
    }
  ]
}
```

> 说明：会对所有已处理的用户触发在线设备定向维护通知。

---

### 19. 全服群发礼物箱邮件或直发物品

- **方法与路径**：`POST /_sod/users/broadcast-mail`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**（`SendMailReq` + `MailAttachment`）：
  - `items`（可选，默认 `[]`）：附件数组；每项含 `thing_type` (`i64`, 必填)、`thing_id` (`i64`, 默认 `0`)、`quantity` (`i64`, 默认 `1`)
  - `thing_type` (`i64?`)、`thing_id` (`i64?`)、`quantity` (`i64?`)：当 `items` 为空时作为单附件回退参数（`quantity` 默认 `1`）
  - `title` (`string?`)、`description` (`string?`)：邮件标题与正文
  - `expire_days` (`i64`, 默认 `30`)：过期天数（`<= 0` 表示无期限）
  - `direct` (`bool`, 默认 `false`)：`true` 直接发放到账（调用 `grant_things`），`false` 发送到玩家礼物箱（`Inbox`）

```json
{
  "items": [
    {
      "thing_type": 1,
      "thing_id": 130001,
      "quantity": 100
    }
  ],
  "thing_type": null,
  "thing_id": null,
  "quantity": null,
  "title": "全服维护补偿",
  "description": "感谢支持 Sirius",
  "expire_days": 30,
  "direct": false
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "recipient_count": 12,
  "sent_count": 12
}
```

> 若无有效附件（`items` 收集为空），返回 `400 Bad Request`：`{ "ok": false, "error": "no valid gift items specified" }`。

---

### 20. 从 JSON 存档导入用户

- **方法与路径**：`POST /_sod/users/import`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**（`ImportQuery`）：

| 参数名 | 类型 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- | --- |
| `mode` | `string` | 否 | `"new"` | `"new"` 新建游戏账号导入；`"overwrite"` 覆写指定账号数据 |
| `target_user_id` | `i64` | 否 | `null` | 当 `mode=overwrite` 时必填，指定目标游戏 `user_id` |

- **请求体**（`JsonValue`，支持单用户导出格式 `sod_user_export_v1` 或全服导出格式 `sod_full_export_v1` 中的 `users[0]`）：

```json
{
  "format": "sod_user_export_v1",
  "exported_at": "2026-12-15T08:00:00Z",
  "account": {
    "platform": "Android",
    "ban_level": 0,
    "warned_until": null
  },
  "kv": {
    "takeover_pw": ""
  },
  "friends": [],
  "circles": [],
  "objects": {
    "User": [
      {
        "id": 100001,
        "userId": 100001,
        "playerRank": 50
      }
    ],
    "UserProfile": [
      {
        "id": 100001,
        "userId": 100001,
        "name": "Actor"
      }
    ]
  }
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "mode": "new",
  "user_id": 100003,
  "summary": {
    "user_id": 100003,
    "hash_user_id": "K9L0M1N2",
    "name": "Actor",
    "platform": "Android",
    "player_rank": 50
  }
}
```

> 错误响应：`400 Bad Request`（缺少 `objects` 或 `mode=overwrite` 未传 `target_user_id`）、`404 Not Found`（目标账号不存在）。若 `mode=overwrite` 成功，将向在线设备发送维护踢出通知。

---

### 21. 获取指定游戏用户详情

- **方法与路径**：`GET /_sod/users/:id`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "summary": {
    "user_id": 100001,
    "hash_user_id": "A1B2C3D4",
    "name": "Actor"
  },
  "type_counts": [
    {
      "type_name": "Character",
      "count": 24
    },
    {
      "type_name": "Live",
      "count": 42
    }
  ],
  "user": {
    "id": 100001,
    "userId": 100001,
    "playerRank": 50
  },
  "profile": {
    "id": 100001,
    "userId": 100001,
    "name": "Actor"
  },
  "currency": {
    "id": 100001,
    "userId": 100001,
    "coin": 500000,
    "freeJewel": 12000,
    "paidJewel": 0
  },
  "scores": [],
  "score_stats": {
    "ap_count": 10,
    "fc_count": 25,
    "clear_count": 40,
    "played_charts": 42,
    "total_plays": 120,
    "by_difficulty": [
      { "difficulty": 1, "played": 5, "clear": 5, "fc": 5, "ap": 4 }
    ]
  },
  "parties": [],
  "top_characters": [],
  "friends": [],
  "circle": null,
  "master_totals": {
    "characters": 120,
    "posters": 80,
    "accessories": 60,
    "costumes": 150,
    "musics": 200,
    "items": 90
  },
  "bound_web_user": {
    "web_user_id": 1,
    "username": "player1",
    "display_name": "Player One",
    "role": "player"
  },
  "privacy": {
    "allow_third_party_read": false,
    "scopes": []
  }
}
```

> 若账号不存在，返回 `404 Not Found`：`{ "ok": false, "error": "user <id> not found" }`。

---

### 22. 修改游戏用户基础属性（PATCH / POST 兼容）

- **方法与路径**：
  - `PATCH /_sod/users/:id`
  - `POST /_sod/users/:id/update`（同一处理函数 `patch_user`，兼容仅支持 POST 的客户端）
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无

**请求体示例（`PatchUserReq`，全部字段可选）**：

```json
{
  "name": "NewActor",
  "introduction": "Updated bio",
  "player_rank": 60,
  "current_rank_point": 0,
  "player_rank_limit": 100,
  "current_stamina": 200,
  "tutorial_status": 99,
  "ban_level": 0,
  "warned_until": null,
  "coin": 1000000,
  "free_jewel": 50000,
  "paid_jewel": 1000
}
```

> 字段行为说明：
> - `player_rank` / `player_rank_limit` 最小钳位至 `1`；`current_rank_point` / `current_stamina` / `coin` / `free_jewel` / `paid_jewel` 最小钳位至 `0`。
> - `warned_until` 为 `JsonValue`：仅当生效的 `ban_level` 为 `1` 或 `2` 且传入正整数时保留，传入 `null` 或其他 `ban_level` 时清空为 `null`。
> - 更新成功后会同步 `User`、`UserProfile`、`Currency` 对象与账号表封禁状态，并通知在线设备维护重载。

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "summary": {
    "user_id": 100001,
    "name": "NewActor",
    "player_rank": 60,
    "coin": 1000000,
    "free_jewel": 50000,
    "paid_jewel": 1000
  }
}
```

---

### 23. 删除游戏用户及其全部数据

- **方法与路径**：`DELETE /_sod/users/:id`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**：无请求体

**响应示例**：
- 成功（`200 OK`）：
  ```json
  {
    "ok": true
  }
  ```
- 用户不存在（`404 Not Found`）：
  ```json
  {
    "ok": false,
    "error": "user 100001 not found"
  }
  ```

---

### 24. 对单个用户执行快捷维护操作

- **方法与路径**：`POST /_sod/users/:id/quick-action`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无

**请求体示例（`QuickActionReq`）**：

```json
{
  "action": "max_currency"
}
```

**`action` 支持的 14 个枚举值**：

| `action` | 作用说明 | `result` 附加字段 |
| --- | --- | --- |
| `max_currency` | 将 `coin` 设为 `99999999`、`freeJewel` 设为 `999999`、`paidJewel` 设为 `99999` | `message` |
| `refill_stamina` | 补满体力 `currentStamina` 至 `999` | `message` |
| `grant_music_tickets` | 赠送 `100000` 张曲目兑换券（`thing_type=1, thing_id=130001`） | `message` |
| `unlock_all_music` | 为该玩家解锁全部曲目（含全部难度与 MV） | `report`, `message` |
| `unlock_all_characters` | 按 `CharacterMaster` 解锁全部缺失角色 | `added`, `message` |
| `complete_tutorial` | 将 `tutorialStatus` 设为 `99` | `message` |
| `refresh_daily` | 重置 `DailyLimit` 每日次数限制 | `message` |
| `reset_account` | 删除全部 `user_objects` 并恢复初始存档（保留 UID 与登录凭据） | `message` |
| `max_all_characters` | 将全部角色升至 80 级 / 觉醒 2 / 天赋 5 / Sense 5 / 剧情全开 | `updated`, `message` |
| `max_all_posters` | 将全部海报升至 50 级 / 突破 4 / 故事全开 | `updated`, `message` |
| `max_all_accessories` | 将全部饰品升至 50 级 | `updated`, `message` |
| `grant_all_cosmetics` | 发放缺失的外观道具（服装、称号、名片、装饰、相册主题、表情、名字颜色、特效等） | `added`, `message` |
| `reset_daily_and_cooldowns` | 重置每日次数、宝石恢复体力次数、社团限制、活跃 Live 与抽卡每日免费冷却 | `message` |
| `recalc_player_rate` | 按当前成绩重算单曲 `notationRate`、总 `playerRate` 与 `totalSpCount` | `player_rate`, `total_sp_count`, `updated_lives`, `message` |

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "summary": {
    "user_id": 100001,
    "coin": 99999999,
    "free_jewel": 999999,
    "paid_jewel": 99999
  },
  "result": {
    "message": "已设置满货币"
  }
}
```

> 未知 `action` 返回 `400 Bad Request`：`{ "ok": false, "error": "unknown action: ..." }`。

---

### 25. 为指定用户解锁全部乐曲

- **方法与路径**：`POST /_sod/users/:id/unlock-all-music`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**（`Option<Json<UnlockMusicReq>>`，可选，两字段默认值均为 `true`）：

```json
{
  "unlock_difficulties": true,
  "unlock_videos": true
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "report": {
    "added": 45,
    "updated": 12,
    "total_music": 180,
    "videos_added": 20,
    "source": "masterdata"
  }
}
```

---

### 26. 获取用户引继码与动态 TOTP 密码

- **方法与路径**：`GET /_sod/users/:id/takeover-code`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "user_id": 100001,
  "linkage_code": "A1B2C3D4",
  "totp_code": "482910",
  "period_seconds": 600,
  "remaining_seconds": 342,
  "expires_at": 1730100600,
  "has_static_password": true
}
```

---

### 27. 设置或重置用户静态引继密码

- **方法与路径**：`POST /_sod/users/:id/takeover-password`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**（`Option<Json<SetTakeoverPwReq>>`，可选；省略或 `password` 为空时由服务端自动随机生成）：
  - 若提供自定义 `password`，必须为 **8–16 位 ASCII 字母或数字**（否则返回 `400 Bad Request`）。

```json
{
  "password": "Abc12345"
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "user_id": 100001,
  "linkage_code": "A1B2C3D4",
  "static_password": "Abc12345",
  "totp_code": "482910",
  "period_seconds": 600,
  "remaining_seconds": 342,
  "expires_at": 1730100600,
  "has_static_password": true
}
```

---

### 28. 列出游戏账号已授权设备

- **方法与路径**：`GET /_sod/users/:id/devices`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`，`devices` 元素为 `LoggedInDevice`）**：

```json
{
  "ok": true,
  "user_id": 100001,
  "devices": [
    {
      "device_id": "device-uuid-001",
      "label": "",
      "platform": "iOS",
      "user_agent": "UnityPlayer/2022.3",
      "first_ip": "192.168.1.20",
      "last_ip": "192.168.1.20",
      "login_method": "jwt",
      "first_login_at": 1730000000,
      "last_seen_at": 1730100000,
      "revoked": false,
      "revoked_at": null
    }
  ]
}
```

---

### 29. 吊销单个授权设备

- **方法与路径**：`POST /_sod/users/:id/devices/:device_id/revoke`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：
  - `id` (`i64`) — 游戏用户 `user_id`
  - `device_id` (`string`) — 目标设备 ID
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "devices": [
    {
      "device_id": "device-uuid-001",
      "label": "",
      "platform": "iOS",
      "user_agent": "UnityPlayer/2022.3",
      "first_ip": "192.168.1.20",
      "last_ip": "192.168.1.20",
      "login_method": "jwt",
      "first_login_at": 1730000000,
      "last_seen_at": 1730100000,
      "revoked": true,
      "revoked_at": 1730100500
    }
  ]
}
```

> 若设备不存在，返回 `404 Not Found`：`{ "ok": false, "error": "device not found" }`。

---

### 30. 吊销该用户所有设备

- **方法与路径**：`POST /_sod/users/:id/devices/revoke-all`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "revoked_count": 2,
  "devices": []
}
```

---

### 31. 列出用户礼物箱条目

- **方法与路径**：`GET /_sod/users/:id/inbox`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`，按 `sentAt` 降序）**：

```json
{
  "ok": true,
  "items": [
    {
      "id": 500000001,
      "userId": 100001,
      "thingType": 1,
      "thingId": 130001,
      "thingQuantity": 100,
      "isTimeLimited": true,
      "hasReceived": false,
      "checked": false,
      "title": "系统礼物",
      "description": "管理员发放",
      "sentAt": 1730100000000000,
      "receivedAt": null,
      "receiveLimitAt": 1732692000000000
    }
  ]
}
```

---

### 32. 向指定用户发送礼物箱邮件或直发物品

- **方法与路径**：`POST /_sod/users/:id/mail`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**（`SendMailReq` + `MailAttachment`，结构同 `POST /_sod/users/broadcast-mail`）：

```json
{
  "items": [
    {
      "thing_type": 1,
      "thing_id": 130001,
      "quantity": 50
    }
  ],
  "thing_type": null,
  "thing_id": null,
  "quantity": null,
  "title": "管理员赠送",
  "description": "请查收",
  "expire_days": 30,
  "direct": false
}
```

**响应示例（`200 OK`）**：
- `direct == false`（发送礼物箱邮件）：
  ```json
  {
    "ok": true,
    "sent_count": 1,
    "created": [
      {
        "id": 500000001,
        "userId": 100001,
        "thingType": 1,
        "thingId": 130001,
        "thingQuantity": 50,
        "isTimeLimited": true,
        "hasReceived": false,
        "checked": false,
        "title": "管理员赠送",
        "description": "请查收",
        "sentAt": 1730100000000000,
        "receivedAt": null,
        "receiveLimitAt": 1732692000000000
      }
    ]
  }
  ```
- `direct == true`（直接发放到账）：
  ```json
  {
    "ok": true,
    "direct": true,
    "sent_count": 1
  }
  ```

---

### 33. 删除用户指定礼物箱条目

- **方法与路径**：`DELETE /_sod/users/:id/inbox/:inbox_id`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：
  - `id` (`i64`) — 游戏用户 `user_id`
  - `inbox_id` (`i64`) — 礼物箱记录 `id`
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true
}
```

---

### 34. 读取或新增/覆写用户 `user_objects` 记录

#### 34.1 列出某类对象记录

- **方法与路径**：`GET /_sod/users/:id/objects/:type_name`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：
  - `id` (`i64`) — 游戏用户 `user_id`
  - `type_name` (`string`) — 对象表名（如 `User`、`Character`、`Poster`、`Live`、`Inbox` 等）
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "type_name": "Character",
  "rows": [
    {
      "id": 1,
      "userId": 100001,
      "characterMasterId": 10101,
      "level": 80
    }
  ]
}
```

#### 34.2 新增或覆写某条对象记录

- **方法与路径**：`POST /_sod/users/:id/objects/:type_name`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：
  - `id` (`i64`) — 游戏用户 `user_id`
  - `type_name` (`string`) — 对象表名
- **查询参数**：无

**`row_id` 决定规则**：
- 对于单例账号类型（`User`、`UserProfile`、`HomeDisplayPreference`、`UserPreference`、`UserBonus`、`Currency`、`Restriction`、`Notification`），`row_id` 强制设为路径参数 `uid`。
- 其他类型：若请求体包含正整数 `id`，则沿用该 `id`；否则自动调用 `next_user_object_id(uid, type_name)` 分配。
- 写入前自动注入/覆盖 `"userId": uid` 与 `"id": row_id`。

**请求体示例（`JsonValue`，对应对象字段集合）**：

```json
{
  "id": 1,
  "characterMasterId": 10101,
  "level": 80,
  "awakeningPhase": 2,
  "talentStage": 5,
  "senseLevel": 5
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "row_id": 1,
  "row": {
    "id": 1,
    "userId": 100001,
    "characterMasterId": 10101,
    "level": 80,
    "awakeningPhase": 2,
    "talentStage": 5,
    "senseLevel": 5
  }
}
```

---

### 35. 删除指定 `user_objects` 记录

- **方法与路径**：`DELETE /_sod/users/:id/objects/:type_name/:row_id`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：
  - `id` (`i64`) — 游戏用户 `user_id`
  - `type_name` (`string`) — 对象表名
  - `row_id` (`i64`) — 记录 `id`
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`）**：

```json
{
  "ok": true
}
```

---

### 36. 直接下载单个用户存档

- **方法与路径**：`GET /_sod/users/:id/export`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**（`ExportFormatQuery`）：

| 参数名 | 类型 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- | --- |
| `format` | `string` | 否 | `"json"` | `"zip"` 返回 ZIP 包（含 `manifest.json`, `account.json`, `kv.json`, `friends.json`, `circles.json`, `objects/<type>.json`）；其他值返回格式化 JSON |

- **请求体**：无请求体

**响应说明（`200 OK`）**：
- `format=zip`：`Content-Type: application/zip`，`Content-Disposition: attachment; filename="sod_user_<id>.zip"`
- 默认（JSON）：`Content-Type: application/json; charset=utf-8`，`Content-Disposition: attachment; filename="sod_user_<id>.json"`，内容结构同 `sod_user_export_v1`。

---

### 37. 导出单个用户存档到服务端磁盘

- **方法与路径**：`POST /_sod/users/:id/export-to-disk`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`id` (`i64`) — 游戏用户 `user_id`
- **查询参数**：无
- **请求体**（`Option<Json<ExportDiskReq>>`，可选，`format` 默认 `"json"`，可选 `"json"` 或 `"zip"`）：

```json
{
  "format": "zip"
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "filename": "sod_user_100001_20261215_083016.zip",
  "path": "/opt/sirius/data/exports/sod_user_100001_20261215_083016.zip",
  "size_bytes": 48120,
  "mime_type": "application/zip"
}
```

---

### 38. 直接下载全服用户存档

- **方法与路径**：`GET /_sod/export/all`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**（`ExportFormatQuery`）：

| 参数名 | 类型 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- | --- |
| `format` | `string` | 否 | `"json"` | `"sqlite"` / `"db"` 返回 SQLite 快照 `.db`；`"zip"` 返回含 `manifest.json`、`users/<uid>.json` 与 `sod.db` 的压缩包；其他值返回 `sod_full_export_v1` JSON |

- **请求体**：无请求体

**响应说明（`200 OK`）**：
- `sqlite`/`db`：`application/octet-stream`，`sod_full_<ts>.db`
- `zip`：`application/zip`，`sod_full_<ts>.zip`
- 默认：`application/json; charset=utf-8`，`sod_full_<ts>.json`

---

### 39. 导出全服用户存档到服务端磁盘

- **方法与路径**：`POST /_sod/export/all-to-disk`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**（`Option<Json<ExportDiskReq>>`，可选，`format` 默认 `"json"`，支持 `"json"` / `"zip"` / `"sqlite"` / `"db"`）：

```json
{
  "format": "zip"
}
```

**响应示例（`200 OK`）**：

```json
{
  "ok": true,
  "filename": "sod_full_20261215_083016.zip",
  "path": "/opt/sirius/data/exports/sod_full_20261215_083016.zip",
  "size_bytes": 1245184,
  "mime_type": "application/zip"
}
```

---

### 40. 列出磁盘导出目录文件

- **方法与路径**：`GET /_sod/exports`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：无
- **查询参数**：无
- **请求体**：无请求体

**响应示例（`200 OK`，按 `modified_at` 降序，自动忽略 `.` 开头临时文件）**：

```json
{
  "ok": true,
  "files": [
    {
      "filename": "sod_full_20261215_083016.zip",
      "path": "/opt/sirius/data/exports/sod_full_20261215_083016.zip",
      "size_bytes": 1245184,
      "modified_at": 1734251416
    }
  ]
}
```

---

### 41. 下载或删除指定磁盘导出文件

> 文件名校验（`sanitize_filename`）：禁止空名、`/`、`\`、`..`、`\0`，否则返回 `400 Bad Request` (`"invalid filename"`)。

#### 41.1 下载导出文件

- **方法与路径**：`GET /_sod/exports/:filename`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`filename` (`string`) — 导出文件名
- **查询参数**：无
- **请求体**：无请求体
- **响应说明**：`200 OK` 返回文件二进制下载（`.json` -> `application/json; charset=utf-8`，`.zip` -> `application/zip`，其他 -> `application/octet-stream`）；文件不存在返回 `404 Not Found` (`{ "ok": false, "error": "export file not found" }`)。

#### 41.2 删除导出文件

- **方法与路径**：`DELETE /_sod/exports/:filename`
- **鉴权**：需要管理员鉴权（`admin_cors_and_auth`）
- **路径参数**：`filename` (`string`) — 导出文件名
- **查询参数**：无
- **请求体**：无请求体
- **响应示例（`200 OK`）**：

```json
{
  "ok": true
}
```

> 文件不存在返回 `404 Not Found`：`{ "ok": false, "error": "export file not found" }`。
