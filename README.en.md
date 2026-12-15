# Sirius

[中文](README.md) · [English](README.en.md) · [日本語](README.ja.md)

Private server (`sod-core` in Rust), Web Portal / Admin Console, and mobile app (Flutter) for a certain EOSed mobile theatre idol rhythm game.

## Setup

Linux / macOS recommended for hosting; requires Rust and Flutter SDK (for building the Web UI).

```bash
cd rust
cargo build --release --bin sod-server

cd ../app
flutter pub get
flutter build web --release --base-href /
```

Or deploy via Docker Compose (SQLite by default):

```bash
cd deploy
docker compose up -d --build
# With bundled MySQL 8.4 (configure SOD_DATABASE_URL in deploy/docker-compose.yml):
# docker compose --profile mysql up -d --build
```

Mobile builds (`host.hoshino.sirius.mobileserver`):

```bash
# Android (requires Android NDK + cargo-ndk)
./scripts/build_android_jni.sh
cd app && flutter pub get && flutter build apk --release

# iOS (macOS + Xcode with Network Extensions & App Groups)
./scripts/build_ios_xcframework.sh
```

## Run

```bash
./rust/target/release/sod-server \
  --data-dir /var/lib/server-of-dreams \
  --web-dir ./app/build/web \
  --local-assets-dir /opt/server-of-dreams/_data/assets
```

Open `http://<IP>:18080/` for the Player Portal and `http://<IP>:18080/admin/` for the Admin Console.

| Reference | Link |
|---|---|
| Architecture | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Full API Reference | [docs/API.md](docs/API.md) |
| Developer Open API | [docs/OPEN_API.md](docs/OPEN_API.md) |
| Security checklist | [SECURITY.md](SECURITY.md) |
| Attribution & notice | [NOTICE](NOTICE) |
| Contributing | [CONTRIBUTING.md](CONTRIBUTING.md) |
| Game assets | [asset-of-dreams](https://github.com/Ryota537/asset-of-dreams) |

## Config

Key CLI flags and environment variables (runtime settings can also be edited in the Admin Console):

| Flag | Env | Default | Notes |
|---|---|---|---|
| `--data-dir <DIR>` | `SOD_DATA_DIR` | `./sod_data` | DB, custom charts, caches & certs |
| `--http-port <PORT>` | `SOD_HTTP_PORT` | `18080` | Web Portal `/` & Admin `/admin/` port |
| `--https-port <PORT>` | `SOD_HTTPS_PORT` | `18443` | Game HTTPS API & asset CDN port |
| `--realtime-port <PORT>` | `SOD_REALTIME_PORT` | `18444` | MagicOnion Realtime (`h2c`) port |
| `--lan-dns` / `--no-dns` | `SOD_DNS_ENABLED` | enabled | Built-in LAN DNS (`--dns-port`, default `5353`) |
| `--public-ip <IP>` | `SOD_PUBLIC_IP` | auto | IP returned by built-in DNS |
| `--unlock-all-music` | `SOD_UNLOCK_ALL_MUSIC` | `false` | Unlock all songs & charts globally |
| `--allow-guest-register` | `SOD_ALLOW_GUEST_REGISTER` | `false` | Allow in-game registration (defaults to Web takeover login) |
| `--admin-token <TOK>` | `SOD_ADMIN_TOKEN` | empty | Auth token for `/_sod/*` admin endpoints |
| `--web-dir <DIR>` | `SOD_WEB_DIR` | auto | Flutter Web build directory |
| `--local-assets-dir <DIR>` | `SOD_LOCAL_ASSETS_DIR` | empty | Unpacked game assets root |
| `--enable-zip-streaming` | `SOD_ENABLE_ZIP_STREAMING` | `false` | Enable HTTP Range ZIP asset streaming |
| `--webdav-url` / `SOD_S3_ENDPOINT` | see `--help` | empty | WebDAV / S3-compatible remote storage |
| `player_portal.site_title` / `site_logo_url` | `config.json` | `"Sirius"` / `""` | Custom Web Portal title & website logo |

## Features

✅ Done · 🚧 WIP

| Feature | | Feature | |
|---|:--:|---|:--:|
| Web takeover login & device management | ✅ | Character upgrades (level/awaken/sense/talent) | ✅ |
| MasterData & multi-backend asset serving | ✅ | Star-rank rewards & accessory upgrades | ✅ |
| Friends, inbox & announcement banners | ✅ | Episodes, side stories & comics | ✅ |
| Gacha & pickup management | ✅ | Posters, photos & custom profiles | ✅ |
| Live play, scoring & leaderboards | ✅ | Lessons, courses, shops & markets | ✅ |
| SpRate math (incl. Stella / Olivier) | ✅ | Bookmarks & unlock-all toggle | ✅ |
| Custom charts: 3D preview, jacket & audio bundles | ✅ | Auto-bookmark on push & chart search | ✅ |
| Targeted online maintenance push on edits | ✅ | Unified Player Portal & Admin Console | ✅ |
| Custom site title & logo (+ browser favicon) | ✅ | Built-in `smoltcp` VPN / LAN DNS / Forwarder | ✅ |
| MagicOnion multiplayer & circle chat | 🚧 | Live events & rankings coverage | 🚧 |

## Credits

- [UnknownSekai/server-of-dreams](https://github.com/UnknownSekai/server-of-dreams): upstream server protocol reference (GPL-3.0)
- [Ryota537/asset-of-dreams](https://github.com/Ryota537/asset-of-dreams): archived HTTP Range ZIP game assets
- [TeamOpenSirius/SiriusChartViewer](https://github.com/TeamOpenSirius/SiriusChartViewer): 3D Web chart preview engine (GPL-3.0-only)
- Upstream credits: [t-wy](https://github.com/t-wy) (user ID hashing), [wds-sirius/Adv-Resource](https://github.com/wds-sirius/Adv-Resource) (episode data), [Alehero](https://github.com/Alehero/yumesute-preservation-server) / [ulong32](https://github.com/Alehero/yumesute-preservation-server/issues/1) (SpRate math)

## License

- **License**: Distributed under the **GNU General Public License v3.0 (GPL-3.0)** — see [LICENSE](LICENSE) and [NOTICE](NOTICE).
- **Branding & Attribution (GPL-3.0 §7(b))**: Customizing the site title and website logo is permitted; when redistributing, modifying, or publicly deploying this software, you **must not remove, hide, or disable the Credits / About page** or its author and upstream attributions.
- **Disclaimer**: Strictly for educational, technical research, and personal preservation purposes. Unaffiliated with the original game's rights holders or operators; contains no copyrighted assets or proprietary keys.
