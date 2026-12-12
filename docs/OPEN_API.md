# Sirius Developer Open API (`/open/v1/*`) & User Privacy Guide

Sirius exposes a read-only **Developer Open API** (`/open/v1/*`) for third-party bots, score trackers, and community tools, guarded by **per-application admin approval**, **SHA-256 hashed API keys**, **sliding-window rate limiting**, and **strict user privacy opt-in (default OFF)**.

---

## 1. Developer Application & Approval Flow

1. **Register & Bind on Player Portal (`/`)**
   - A developer logs into their Web Portal account (`web_users`).
2. **Submit Application (`POST /_player/developer/apply`)**
   - Provide `app_name`, `description`, `contact`, and `requested_scopes` (subset of `profile`, `scores`, `box`, `gacha`).
   - Initial application status is `pending`.
3. **Admin Review (`/admin/` → 开发者 / `/_sod/developers/applications/*`)**
   - An administrator reviews the application and may **Approve** (optionally adjusting allowed `scopes` and `rate_limit_per_min`, default `60` req/min), **Reject**, or later **Revoke** it.
   - Revoking an application automatically disables (`enabled = 0`) all API keys belonging to that application.
4. **Generate & Manage API Keys (`POST /_player/developer/keys`)**
   - Once approved, the developer generates API keys (`sod_dev_...`) in the Player Portal.
   - **One-time display**: The raw key is returned **only once** at creation time. The server stores only the `key_prefix` and the **SHA-256 hash** (`key_hash`) in `developer_api_keys`.
   - Developers can inspect application status & key usage (`GET /_player/developer/status`) or revoke keys (`DELETE /_player/developer/keys/{key_id}`).

---

## 2. Authentication & Rate Limiting

Pass your API key on every `/open/v1/*` request using any of the following headers:

```http
X-Api-Key: sod_dev_xxxxxxxxxxxxxxxx
```
or
```http
Authorization: ApiKey sod_dev_xxxxxxxxxxxxxxxx
```
or
```http
Authorization: Bearer sod_dev_xxxxxxxxxxxxxxxx
```

- **Sliding-Window Rate Limit**: Each key is throttled by its configured `rate_limit_per_min` (default `60` requests/minute). Exceeding the limit returns `429 Too Many Requests`.

---

## 3. User Privacy Opt-In (Default OFF)

Third-party read access is **disabled by default** for every game account.

- Players control consent per bound game account in the Player Portal (`GET` / `POST /_player/me/privacy`):
  - `allow_third_party_read`: `false` by default (stored in `user_kv`).
  - `third_party_scopes`: Fine-grained scope list (`profile`, `scores`, `box`, `gacha`).
- For a request to succeed, **both** conditions must hold:
  1. The developer's API key possesses the required scope (otherwise `403 INSUFFICIENT_SCOPE`).
  2. The target game user has `allow_third_party_read = true` **and** includes that scope in `third_party_scopes` (otherwise `403 THIRD_PARTY_ACCESS_DENIED`).

---

## 4. Endpoints Reference

### `GET /open/v1/ping`
Verifies your API key, active scopes, and rate-limit quota. Does not query any user data.

```bash
curl -H "X-Api-Key: sod_dev_your_key_here" http://localhost:18080/open/v1/ping
```

### `GET /open/v1/users/{target}/summary`
- **Required scope**: `profile`
- **`{target}`**: Numeric `user_id` or `hash_user_id`.
- Returns high-level account summary (display name, rank, player rate, etc.) for a consented user.

### `GET /open/v1/users/{target}/profile`
- **Required scope**: `profile`
- Returns consented player profile details.

### `GET /open/v1/users/{target}/scores?difficulty=`
- **Required scope**: `scores`
- **Query param**: `difficulty` (optional filter).
- Returns cleared music records, scores, and grades for a consented user.

### `GET /open/v1/users/{target}/box?category=characters|posters|accessories|photos|items`
- **Required scope**: `box`
- **Query param**: `category` — one of `characters`, `posters`, `accessories`, `photos`, `items`.
- Returns the consented user's inventory/collection for the requested category.

### `GET /open/v1/users/{target}/gacha-history`
- **Required scope**: `gacha`
- Returns gacha pull history for a consented user.

---

## 5. Error Codes

| HTTP Status | Error Code | Meaning |
| --- | --- | --- |
| `401` | `Unauthorized` | Missing, malformed, unknown, disabled, or revoked API key |
| `403` | `INSUFFICIENT_SCOPE` | The API key lacks the scope required by this endpoint |
| `403` | `THIRD_PARTY_ACCESS_DENIED` | Target user has `allow_third_party_read` OFF or has not granted the requested scope |
| `404` | `Not Found` | Target `user_id` / `hash_user_id` does not exist |
| `429` | `Too Many Requests` | Per-key sliding-window `rate_limit_per_min` exceeded |
