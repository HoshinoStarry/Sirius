# Admin Console API (`/_sod/*`)

> 返回 [API 总览](../API.md)

Admin Console API 供运维脚本及统一 Web 管理后台（`/admin/`）调用，共包含 **97 个 Axum 路由路径（111 个 HTTP 方法端点）**，按职责拆分为两份子文档（均包含完整请求体与响应体 JSON 示例）。

---

## 1. 子文档导航

| 模块文档 | 源码文件 | 路由数 | HTTP 端点数 | 主要覆盖范围 |
| --- | --- | ---: | ---: | --- |
| [系统与游戏用户管理 (admin-system.md)](admin-system.md) | `admin.rs`, `user_admin.rs` | 38 | 44 | 鉴权校验、运行状态、日志、动态配置、邮件测试、资源同步与缓存、证书、数据库导入导出、游戏账号 CRUD、快捷维护、引继码、设备管理、礼物箱与邮件、存档导出/导入 |
| [内容、运营与后台管理 (admin-ops.md)](admin-ops.md) | `content_admin.rs`, `ops_admin.rs` | 59 | 67 | 自制谱 CRUD/审核/转码、自定义活动与排行结算、远端转发与存储测试、公告、登录奖励、CDKey、Web 商店、静态媒体、敏感词库、Web 用户、开发者审核、实时房间、剧团监控、联赛与 MasterData 补丁 |

---

## 2. 全局中间件与鉴权规则（`admin_cors_and_auth`）

源码位置：`rust/sod-core/src/server/admin.rs`

### CORS 策略

- `Access-Control-Allow-Origin: *`
- `Access-Control-Allow-Methods: GET, POST, PATCH, DELETE, OPTIONS`
- `Access-Control-Allow-Headers: Content-Type, Authorization, X-Admin-Token`
- `Access-Control-Expose-Headers: Content-Disposition, Content-Length, X-Sod-Source`

### 三种鉴权模式（按优先级判定）

1. **Bootstrap 开放模式（`mode = "open"`）**：
   - 触发条件：`config.admin_token` 为空 **且** 数据库中尚无任何 `web_users` 记录（`!st.db.has_any_web_user()`）。
   - 用于首次部署初始化管理员账号。
2. **静态管理员令牌（`mode = "admin_token"`）**：
   - 当 `config.admin_token` 非空时，从以下任一位置提取并精确匹配：
     - 请求头 `X-Admin-Token: <token>`
     - 请求头 `Authorization: Bearer <token>`
     - 查询参数 `?token=<token>`
3. **Web Admin JWT（`mode = "web_admin"`）**：
   - 使用 `Authorization: Bearer <web_jwt>`（或 `X-Admin-Token` / `?token=`）传入有效 Web Portal JWT（`iss = "server-of-dreams-web"`, `aud = "sirius-web-portal"`）。
   - 服务端会实时查询数据库 `web_users` 校验账号状态与角色。

### 鉴权错误码

- **未提供或无效凭证**（`401 Unauthorized`）：
  ```json
  {
    "ok": false,
    "error": "unauthorized: admin login required",
    "error_code": "ADMIN_AUTH_REQUIRED"
  }
  ```
- **Web 管理员账号已被禁用**（`403 Forbidden`）：
  ```json
  {
    "ok": false,
    "error": "web user disabled",
    "error_code": "WEB_USER_DISABLED",
    "username": "admin",
    "role": "admin"
  }
  ```
- **Web 账号非管理员角色**（`403 Forbidden`）：
  ```json
  {
    "ok": false,
    "error": "admin role required",
    "error_code": "ADMIN_ROLE_REQUIRED",
    "username": "player1",
    "role": "player"
  }
  ```

---

## 3. 通用响应约定

- 成功响应：JSON 对象通常包含 `"ok": true` 及对应业务字段；文件下载类接口返回原始字节流与 `Content-Disposition` 附件头。
- 业务失败：返回对应 HTTP 状态码（`400` / `403` / `404` / `409` / `500`）及：
  ```json
  {
    "ok": false,
    "error": "<错误描述>"
  }
  ```
