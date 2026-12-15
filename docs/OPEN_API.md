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

## 2. Authentication, CORS & Rate Limiting

### Authentication Headers

Pass your API key on every `/open/v1/*` request using any of the following headers (`X-Api-Key` takes precedence if multiple are supplied):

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

### CORS Headers

All `/open/v1/*` responses (including errors and `OPTIONS` preflight `204 No Content`) include:

```http
Access-Control-Allow-Origin: *
Access-Control-Allow-Methods: GET, OPTIONS
Access-Control-Allow-Headers: Content-Type, Authorization, X-Api-Key
```

### Sliding-Window Rate Limiting

- Each key is throttled over a **60-second sliding window** by `key.rate_limit_per_min` (minimum effective limit `1`, default `60` requests/minute).
- Exceeding the limit returns `429 Too Many Requests` with `code: "RATE_LIMIT_EXCEEDED"` and `rate_limit_per_min`.

---

## 3. User Privacy Opt-In (Default OFF)

Third-party read access is **disabled by default** for every game account.

- Players control consent per bound game account in the Player Portal (`GET` / `POST /_player/me/privacy`):
  - `allow_third_party_read`: `false` by default (`"1"` in `user_kv` when enabled).
  - `third_party_scopes`: Comma-separated, case-insensitive scope list (`profile`, `scores`, `box`, `gacha`).
- For a user-scoped request to succeed, **both** conditions must hold:
  1. The developer's API key possesses the required scope (otherwise `403 INSUFFICIENT_SCOPE`).
  2. The target game user has `allow_third_party_read = true` **and** includes that scope in `third_party_scopes` (otherwise `403 THIRD_PARTY_ACCESS_DENIED`).

---

## 4. Endpoints Reference

All endpoints are read-only `GET` routes. `{target}` accepts either a numeric `user_id` (`i64`) or a `hash_user_id` string.

### `GET /open/v1/ping`
Verifies your API key, sorted active scopes, and rate-limit quota. Does not query any user data.

```bash
curl -H "X-Api-Key: sod_dev_your_key_here" http://localhost:18080/open/v1/ping
```

**Response (`200 OK`):**
```json
{
  "ok": true,
  "app_id": 1,
  "key_id": 12,
  "key_prefix": "sod_dev_ab12",
  "scopes": ["box", "gacha", "profile", "scores"],
  "rate_limit_per_min": 60
}
```

### `GET /open/v1/users/{target}/summary`
- **Required scope**: `profile`
- **Path param**: `{target}` — numeric `user_id` or `hash_user_id`.
- Returns high-level account summary and clear/play statistics (`ap_count`: `clearLamp >= 6`, `fc_count`: `clearLamp >= 2`, `clear_count`: `clearLamp >= 1`, `total_plays`: total `Live` records).

**Response (`200 OK`):**
```json
{
  "ok": true,
  "user_id": 1001,
  "hash_user_id": "A1B2C3D4E5",
  "platform": "ios",
  "name": "Kokona",
  "introduction": "Sirius actor",
  "player_rank": 42,
  "player_rate": 16.25,
  "total_sp_count": 120,
  "score_stats": {
    "ap_count": 18,
    "fc_count": 45,
    "clear_count": 60,
    "total_plays": 64
  }
}
```

### `GET /open/v1/users/{target}/profile`
- **Required scope**: `profile`
- **Path param**: `{target}` — numeric `user_id` or `hash_user_id`.
- Returns consented player profile details.

**Response (`200 OK`):**
```json
{
  "ok": true,
  "user_id": 1001,
  "hash_user_id": "A1B2C3D4E5",
  "profile": {
    "name": "Kokona",
    "introduction": "Sirius actor",
    "rank": 42,
    "player_rate": 16.25,
    "total_sp_count": 120,
    "is_public_player_rate": true,
    "main_character_master_id": 110010,
    "trophy_id1": 20001,
    "trophy_id2": null,
    "trophy_id3": null
  }
}
```

### `GET /open/v1/users/{target}/scores?difficulty=`
- **Required scope**: `scores`
- **Path param**: `{target}` — numeric `user_id` or `hash_user_id`.
- **Query param**: `difficulty` (optional `i64` filter).
- Returns cleared/played music records sorted descending by `notation_rate` (`clear_lamp`: `"AP"` for `>= 6`, `"FC"` for `2..=5`, `"Clear"` for `1`, `"Played"` otherwise).

**Response (`200 OK`):**
```json
{
  "ok": true,
  "user_id": 1001,
  "scores": [
    {
      "live_master_id": 100014,
      "music_id": 10001,
      "difficulty": 4,
      "level": 28,
      "music_title": "Wanna Be Your Star",
      "score": "100.85%",
      "achievement_rate": "100.85%",
      "notation_rate": 16.42,
      "clear_lamp": "AP",
      "clear_lamp_code": 6,
      "times_completed": 5
    }
  ]
}
```

### `GET /open/v1/users/{target}/box?category=characters|posters|accessories|costumes|musics|photos|items`
- **Required scope**: `box`
- **Path param**: `{target}` — numeric `user_id` or `hash_user_id`.
- **Query param**: `category` (optional, defaults to `"characters"`; case-insensitive) — supported values: `characters`, `posters`, `accessories`, `costumes`, `musics`, `photos`, `items`. Unknown categories return `owned_count: 0`, `total_master: 0`, `items: []`.
- Returns the consented user's inventory/collection for the requested category. Item fields depend on `category`.

**Response (`200 OK`, `category=characters`):**
```json
{
  "ok": true,
  "user_id": 1001,
  "category": "characters",
  "owned_count": 1,
  "total_master": 140,
  "items": [
    {
      "id": 10001,
      "master_id": 110010,
      "name": "鳳ここな【夢の始まり】",
      "actor_name": "鳳ここな",
      "card_name": "夢の始まり",
      "level": 80,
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

### `GET /open/v1/users/{target}/gacha-history`
- **Required scope**: `gacha`
- **Path param**: `{target}` — numeric `user_id` or `hash_user_id`.
- Returns up to the latest 100 gacha pull history records for a consented user (`thing_type`: `1`=Item, `2`=Character, `3`=Poster, `4`=Accessory, `5`=Costume; `asset_kind` is `"character"`, `"poster"`, or `null`).

**Response (`200 OK`):**
```json
{
  "ok": true,
  "user_id": 1001,
  "histories": [
    {
      "id": 88,
      "gacha_master_id": 50001,
      "gacha_name": "Starlight Step-Up Gacha",
      "draw_count": 10,
      "results": [
        {
          "thing_type": 2,
          "thing_id": 110010,
          "name": "鳳ここな【夢の始まり】",
          "rarity": 4,
          "quantity": 1,
          "asset_kind": "character"
        }
      ],
      "summary": "10 抽",
      "created_at": 1765787416
    }
  ]
}
```

---

## 5. Error Envelope & Error Codes

All error responses return a JSON object with `ok: false`, `code`, and `error`:

```json
{
  "ok": false,
  "code": "INSUFFICIENT_SCOPE",
  "error": "api key lacks required scope 'scores'"
}
```

On **`429 Too Many Requests`**, the response also includes `rate_limit_per_min`:

```json
{
  "ok": false,
  "code": "RATE_LIMIT_EXCEEDED",
  "error": "rate limit exceeded",
  "rate_limit_per_min": 60
}
```

| HTTP Status | `code` | Meaning |
| --- | --- | --- |
| `401` | `UNAUTHORIZED` | Missing API key, invalid API key, disabled/revoked API key, developer application missing or not `approved`, or developer owner not found |
| `403` | `FORBIDDEN` | Developer owner account (`web_users`) is disabled (`owner.disabled`) |
| `403` | `INSUFFICIENT_SCOPE` | The API key lacks the scope required by this endpoint |
| `403` | `THIRD_PARTY_ACCESS_DENIED` | Target user has `allow_third_party_read` OFF (`!= "1"`) or has not consented to the requested scope in `third_party_scopes` |
| `404` | `NOT_FOUND` | Target `user_id` / `hash_user_id` does not exist |
| `429` | `RATE_LIMIT_EXCEEDED` | Per-key 60-second sliding-window `rate_limit_per_min` exceeded (response includes `"rate_limit_per_min"`) |
| `500` | `INTERNAL_ERROR` | Internal database error while looking up the API key, developer application, or owner |
