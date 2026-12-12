# Sirius Architecture Overview

`Sirius` shares a single pure-Rust engine (`sod-core`) and a single Flutter codebase (`app/`) across two deployment modes:

1. **Standalone Server Mode (`sod-server` + Unified Web)** — Multi-user server for VPS / Docker / NAS with SQLite or MySQL, unpacked/WebDAV/S3 asset storage, Player Portal (`/`), and Admin Console (`/admin/`).
2. **Mobile Single-Player Mode (Android / iOS)** — Embedded local server inside the mobile app with a user-space split-tunnel VPN (`smoltcp`), HTTP Range ZIP streaming, Live Activity / Live Updates, and optional Remote Game Server Forwarding.

---

## 1. High-Level Component Topology

```
                        +-------------------------------------------+
                        |          Flutter App (`app/`)             |
                        |  - Mobile (!kIsWeb): Single-Player UI     |
                        |  - Web `/`         : Player Portal        |
                        |  - Web `/admin/`   : Admin Console        |
                        |  - i18n (`zh` / `en` / `ja`)              |
                        +---------------------+---------------------+
                                              |
                +-----------------------------+-----------------------------+
                | FFI / JNI / HTTP (`/_sod/*`, `/_player/*`)                |
                v                                                           |
+-------------------------------------------------------------------+       |
|                     Rust Core (`sod-core`)                        |       |
|                                                                   |       |
|  +-----------------------+    +--------------------------------+  |       |
|  | Axum HTTP/HTTPS       |    | MagicOnion HTTP/2 StreamingHub |  |       |
|  | - `/api/*` Game APIs  |    | - `IMultiLiveHub`              |  |       |
|  | - `/production/*`     |    | - `ICircleHub`                 |  |       |
|  | - `/master-data/*`    |    | - `ICommonHub`                 |  |       |
|  | - `/_player/*` Portal |    | (h2c / TLS / TCP Forward)      |  |       |
|  | - `/open/v1/*` OpenAPI|    +--------------------------------+  |       |
|  | - `/_sod/*` Admin     |                                        |       |
|  | - `/` & `/admin/` SPA |                                        |       |
|  +-----------+-----------+    +--------------------------------+  |       |
|              |                | Persistence (`db.rs`)          |  |       |
|              +--------------->| - `DbBackend::Sqlite` (default)|  |       |
|              |                | - `DbBackend::Mysql` (feature) |  |       |
|              |                +--------------------------------+  |       |
|              |                                                    |       |
|              |                +--------------------------------+  |       |
|              +--------------->| Asset Engine (`assets/`)       |  |       |
|                               | - Custom Charts & Static Media |  |       |
|                               | - Unpacked: Local / WebDAV / S3|  |       |
|                               | - ZIP Range Stream + LRU Cache |  |       |
|                               +--------------------------------+  |       |
+-------------------------------------------------------------------+       |
                ^                                                           |
                | Split-Tunnel TUN (`smoltcp` + Fake DNS) / LAN DNS         |
+---------------+-----------------------------------------------------------+
|             Game Client                                                 |
+---------------------------------------------------------------------------+
```

---

## 2. Core Rust Modules (`rust/sod-core/src/`)

| Module | Responsibility |
| --- | --- |
| `config.rs` | `AppConfig`, `PlayerPortalConfig` (incl. `chart_viewer_url`), `RemoteForwardConfig`, `WebDavAssetConfig`, `S3AssetConfig`, `GameConstants`, `RealtimeMode`, `AssetSourceConfig`, `criware_converter_cmd`. Persisted to `<data_dir>/config.json`. |
| `engine.rs` | `SodEngine` lifecycle: initializes Tokio runtime (2 worker threads on iOS for NE 50 MB RAM budget, 4 elsewhere), DB, `AssetStreamer`, `CatalogService`, `MasterDataStore`, certs, and optional prebuilt ZIP index (skipped when `disable_zip_streaming = true`). |
| `db.rs` & `db_mysql.rs` | Unified `Db` wrapper over `DbBackend::Sqlite` (`rusqlite` bundled) and `DbBackend::Mysql` (optional pure-Rust `mysql` crate behind Cargo feature `mysql-backend`). Covers accounts, user objects, scores, gacha, friends, circles, multi-rooms, photos/albums, events/leagues, announcements, login bonuses, CDKeys, Web shop, `web_users`, `web_user_game_bindings`, `developer_applications`, `developer_api_keys`, `custom_charts` (incl. `.acb`/`.awb` audio metadata), `user_custom_chart_pushes`, and `masterdata_patches`. |
| `server/runtime.rs` | `build_combined_router` & `start_servers`: launches HTTP (`18080`), HTTPS (`18443`), MagicOnion Realtime (`18444`), internal HTTP proxy (`18888`), and optional LAN UDP DNS (`5353`). |
| `server/routes/*` | Game HTTP APIs (MessagePack-CSharp positional array encoding + LZ4/AES/Argon2): `core_routes`, `gameplay_routes`, `progression_routes`, `friends_routes`, `circles_routes`, `photo_routes`, `events_leagues_routes`, `social_and_extra_routes`. Supports `/api/*` upstream forwarding when `remote_forward.enabled` or `upstream_api_url` is set. |
| `realtime/*` | Pure-Rust `h2` HTTP/2 MagicOnion StreamingHub server (`IMultiLiveHub`, `ICircleHub`, `ICommonHub`) using FNV-1a 32-bit method IDs and 5-byte gRPC frames (`[0, len_be32, msgpack]`), plus TCP bidirectional relay when `remote_forward.forward_realtime` is active. |
| `server/player_portal.rs` | `/_player/*` endpoints with Web JWT authentication (`iss = "server-of-dreams-web"`, `aud = "sirius-web-portal"`), takeover-code (`linkage_code` + `takeover_password`) account binding, leaderboards, MultiLive room board, custom chart submission (with server-side Criware `.acb`/`.awb` conversion, `SiriusChartViewer` 3D preview URL config, and targeted per-account chart push/unpush), CDKey/Web Shop, config-gated sandbox actions, user privacy opt-in (`/_player/me/privacy`), developer application/key management (`/_player/developer/*`), and the rate-limited read-only Developer Open API (`/open/v1/*`, see [OPEN_API.md](OPEN_API.md)). |
| `server/admin.rs`, `user_admin.rs`, `content_admin.rs`, `ops_admin.rs` | `/_sod/*` admin APIs protected by `X-Admin-Token` / Bearer token, plus `web_ui_router` serving unified Flutter Web at `/` and `/admin/`. |
| `assets/*` | `streamer.rs` & `zip_parser.rs` (HTTP Range ZIP streaming), `cache.rs` (bounded LRU disk cache), `catalog.rs` (`.json.br` & `.hash`), `masterdata.rs` (MasterData blob builder + `masterdata_patches` row overlays), `remote_storage.rs` (WebDAV Basic Auth & AWS SigV4 S3/R2/MinIO/OSS), `criware_audio.rs` (`ffmpeg` CRI ADX + pure-Rust WAV→ADX + `AFS2`/CRI `@UTF` `.acb`/`.awb` packer + optional `criware_converter_cmd` hook), and `routes.rs` (with `remote_asset_forward_mw`). |
| `vpn/*` | `tun_stack.rs` (`smoltcp` user-space TCP/IP + Fake DNS `10.8.0.1:53` -> `198.18.0.1~3`), `dns.rs`, `lan_dns.rs`, `http_proxy.rs`, and `certs.rs` (on-demand CA/server cert + `.mobileconfig`). |

---

## 3. Authentication & Isolation Model

1. **Game Accounts (`accounts` table)**:
   - Authenticated by Game Session JWT (`aud = "github.com/UnknownSekai/server-of-dreams"`, `uid` claim).
   - Used by the mobile game client over `/api/*` and MagicOnion Realtime.
   - On standalone `sod-server`, `require_web_takeover_login` defaults to `true` (live-toggleable anytime in `/admin/` Settings, or via `--allow-guest-register` / `SOD_ALLOW_GUEST_REGISTER=true`), disabling guest `/api/Account/Register`: players register on the Web Portal (optionally migrating an existing guest account via `POST /_player/auth/register`, `POST /_player/auth/login-with-takeover`, or JSON save import `POST /_player/bindings/import-save`), create or link a game account, and sign in via Data Transfer (`/api/Account/GetTakeOverAccount`) using `linkage_code` + a rotating 10-minute (`600s`) 6-digit TOTP password (`/_player/bindings/:id/takeover-code`).
2. **Web Portal Accounts (`web_users` & `web_user_game_bindings`)**:
   - Strictly isolated from game accounts; passwords hashed with Argon2 + `OsRng` salt.
   - Authenticated by Web JWT (`aud = "sirius-web-portal"`, `wid` claim). Game JWTs cannot access `/_player/me/*` or `/_player/bindings/*`, and Web JWTs cannot access `/api/*`.
   - Linking requires verifying a valid `linkage_code` (from `unhash_id`) and `takeover_password` against an existing game account; one game account can only be bound to one Web user at a time (`409` conflict guard).
3. **Admin Console (`/_sod/*`)**:
   - Protected by static `SOD_ADMIN_TOKEN` / `admin_token` (`X-Admin-Token` header, `Authorization: Bearer`, or `?token=` query param) for bootstrapping/CLI, **or** by an isolated Web Admin JWT (`web_users.role = 'admin'`, promoted/demoted via `POST /_sod/web-users/:id/role` and verified in real time against `role == 'admin'` and `!disabled`). Normal `player` Web accounts (`403`) and Game JWTs (`401`) are rejected.
4. **Developer Open API (`/open/v1/*`, see [OPEN_API.md](OPEN_API.md))**:
   - Authenticated via `X-Api-Key` / `Authorization: ApiKey` / `Authorization: Bearer` (`sod_dev_...`, stored as SHA-256 hash in `developer_api_keys`), gated by admin-approved applications, sliding-window rate limiting, and per-user `allow_third_party_read` + `third_party_scopes` consent (default OFF).

---

## 4. Asset Delivery Resolution Order

When serving `/production/*` or `/master-data/*`:
1. **Remote Asset Forwarding** (if `remote_forward.enabled && remote_forward.forward_assets`): proxies directly to `remote_forward.asset_url` (or `api_url`).
2. **Database Overrides**:
   - Enabled & admin-approved custom charts (`/production/Notations/:music_id/:filename`) and their converted Criware audio (`.acb` / `.awb`) served from `custom_charts` (supporting targeted per-account push via `user_custom_chart_pushes`).
   - Uploaded static media (`/production/static-assets/*`) served from `static_uploads_dir()`.
   - Photos (`/photos/*`, `/production/photos/*`) served from `photos_dir()`.
3. **Local Unpacked Directory** (`local_assets_dir`): reads unpacked files directly from disk.
4. **Remote Unpacked Storage** (`remote_storage.rs` via WebDAV / S3-compatible SigV4 when configured) and **HTTP Range ZIP Streamer** (`AssetStreamer` + `AssetCache`, skipped/disabled when `disable_zip_streaming = true`).

---

## 5. Unified Flutter Frontend (`app/`)

Built once with `flutter build web --release --base-href /`:
- On **Web (`kIsWeb`)**:
  - `/` (and fallback paths) -> `PlayerPortalShell` (6 tabs: Home, Profile/Bindings/Scores, Box/Gacha, Web Shop/CDKey, Community/Leaderboards/Rooms, Custom Charts).
  - `/web-shop` -> `PlayerPortalShell(initialTab: 3)` (matching `get_environment` `external_payment_url`).
  - `/admin` / `/admin/*` -> `HomeShell` (full Web Admin Console including Community Monitor, Content Studio 6 tabs, Feature Maintenance 12-scope flags, `GameConstants`, `PlayerPortalConfig`, MasterData browser/patches, and WebDAV/S3 storage settings).
- On **Mobile (`!kIsWeb`)**:
  - Opens the compact `HomeShell` single-player console with VPN/LAN controls, Remote Forward switch, compact User/Content/Assets/Settings/Logs views, and native bridges (`VpnService` + Android Live Updates, `NEPacketTunnelProvider` + iOS Dynamic Island).
- **Trilingual i18n (`app/lib/l10n/`)**:
  - Runtime switcher (`中文` / `English` / `日本語`) persisted in `sod_lang`, wrapping `MaterialApp` via `AppL10nScope`.
