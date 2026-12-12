# Security Policy

## Supported Scope

Security reports are welcomed for the pure-Rust server (`rust/sod-core`), the Flutter Web / Mobile frontend (`app/`), and the deployment manifests (`deploy/`).

---

## Security Architecture Highlights

1. **Web / Game JWT Isolation & No-Guest TOTP Takeover (`rust/sod-core/src/server/helpers/auth.rs`)**
   - Game session JWTs use `iss = "server-of-dreams"`, `aud = "github.com/UnknownSekai/server-of-dreams"`.
   - Web Player Portal JWTs use `iss = "server-of-dreams-web"`, `aud = "sirius-web-portal"` and a distinct `wid` claim.
   - `decode_jwt` rejects Web JWTs and `decode_web_jwt` rejects Game JWTs.
   - Web passwords (`web_users.password_hash`) are hashed with **Argon2** and per-user `OsRng` salts (`password.rs`).
   - Standalone `sod-server` defaults `require_web_takeover_login = true` (live-toggleable anytime in `/admin/` Settings), disabling anonymous in-game guest registration (`/api/Account/Register`, unless `--allow-guest-register` / `SOD_ALLOW_GUEST_REGISTER=true` is explicitly enabled) and requiring players to onboard via the Web Portal using `linkage_code` + rotating 10-minute (`600s`) 6-digit HMAC-SHA256 TOTP passwords (`takeover_totp_secret`), or migrate existing guest saves via Takeover Code or JSON save import (`POST /_player/bindings/import-save`).
2. **Admin Token & Web Admin Role Protection (`/_sod/*`)**
   - All `/_sod/*` operational, user, content, and database endpoints are guarded by `admin_cors_and_auth`:
     - Static `admin_token` / `SOD_ADMIN_TOKEN` (`X-Admin-Token`, `Authorization: Bearer <token>`, or `?token=`) for bootstrapping and CLI/automation.
     - Promoted Web Admins (`web_users.role = 'admin'`, assigned via `POST /_sod/web-users/:id/role`) signing in with their isolated Web account + Web JWT: verified **in real time** against `web_users.role == 'admin'` and `!disabled` so demotion or account disabling revokes `/_sod/*` access immediately.
     - Normal `player` Web accounts (`403 Forbidden`) and Game Session JWTs (`401 Unauthorized`) remain strictly rejected on `/_sod/*`.
3. **Path Traversal Guards**
   - Static web serving (`sanitize_rel_web_path`), unpacked local asset resolution (`resolve_safe_rel` / `try_read_local_asset`), WebDAV/S3 key construction (`sanitize_rel_parts` in `remote_storage.rs`), static media filenames (`sanitize_media_filename`), and custom chart filenames (`sanitize_chart_filename`) reject `..`, `\`, NUL bytes, and root/prefix components.
4. **Secret Redaction**
   - `GET /_sod/config` redacts/preserves sensitive credentials (such as the `database_url` password, `webdav_assets.password`, and `s3_assets.secret_access_key`) rather than returning raw credentials to the admin UI.
5. **Developer Open API & User Privacy Opt-In (`docs/OPEN_API.md`)**
   - Third-party `/open/v1/*` read access is **opt-in and disabled by default** (`allow_third_party_read = false`) per game account (`/_player/me/privacy`), with per-scope consent (`profile`, `scores`, `box`, `gacha`).
   - Developer applications require admin approval (`/_sod/developers/applications/*`), raw API keys (`sod_dev_...`) are shown only once at creation, only **SHA-256 hashes** (`developer_api_keys.key_hash`) are stored in the database, and requests are rate-limited per key (`rate_limit_per_min`).

---

## Production Hardening Checklist

Before exposing `sod-server` to a public network or untrusted LAN:

- [ ] **Set a strong `SOD_ADMIN_TOKEN`** (`--admin-token`): Never leave `admin_token` empty on a public host, as `/_sod/*` grants full database, user, config, and masterdata control.
- [ ] **Change `SOD_JWT_SECRET`** (`--jwt-secret`): Replace the default development secret (`sod-mobile-local-jwt-secret-change-me`) with a high-entropy random string (at least 32 bytes).
- [ ] **Place `/` and `/admin/` behind a TLS reverse proxy** (e.g., Nginx, Caddy, Traefik) for browser traffic (`http_port`, default `18080`), so Web JWTs and `X-Admin-Token` are not transmitted over plaintext HTTP.
- [ ] **Keep `PlayerPortalConfig` sandbox flags disabled** on public servers unless intended: `allow_self_unlock_all_music`, `allow_self_grant_resources`, `allow_self_max_enhance`, and `auto_approve_custom_charts` default to `false`.
- [ ] **Keep `require_web_takeover_login` enabled** (`SOD_ALLOW_GUEST_REGISTER=false`, default on `sod-server`) on public servers to prevent automated/spam guest account creation.
- [ ] **Disable unused `allow_insecure_tls` flags** for WebDAV/S3 storage and remote forwarding when valid CA-signed certificates are available.
- [ ] **Restrict MySQL & DNS exposure**: Do not expose MySQL (`3306`) publicly, and consider `--no-dns` (`SOD_DNS_ENABLED=false`) if clients use VPN/hosts/external DNS instead of the built-in UDP DNS server.

---

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities (such as authentication bypass, JWT forgery, path traversal, or remote code execution).

Instead:
1. Use GitHub **Private Vulnerability Reporting** (Security Advisories) on this repository if enabled, or contact the repository maintainer privately.
2. Include a clear description of the affected component, reproduction steps or PoC, potential impact, and any suggested mitigation.
3. Allow reasonable time for triage and a fix before public disclosure.
