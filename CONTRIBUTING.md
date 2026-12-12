# Contributing to Sirius

Thank you for considering contributing to **Sirius**!

## License Acceptance (GPL-3.0)

This repository is licensed under the **GNU General Public License v3.0 (GPL-3.0)**, matching upstream [UnknownSekai/server-of-dreams](https://github.com/UnknownSekai/server-of-dreams).

By submitting a pull request or patch, you agree that your contributions will be licensed under **GPL-3.0** and must not introduce:
- Copyrighted game assets, master data dumps, proprietary binaries, or proprietary keys.
- Dependencies incompatible with GPL-3.0 (or C/OpenSSL dependencies that break pure-Rust Android/iOS cross-compilation).

---

## Repository Layout

- `rust/sod-core/` — Pure-Rust game server, SQLite/MySQL DB layer, MagicOnion StreamingHubs, asset delivery (unpacked/WebDAV/S3 & Range ZIP streamer), VPN stack, C-FFI & Android JNI, and binaries (`sod-server`, `sod-cli`).
- `rust/sod-schema-gen/` — Build-time MessagePack schema converter (`rust/sod-core/assets/schema/*.json`).
- `app/` — Cross-platform Flutter app (`lib/player/` for Web Player Portal `/`, `lib/screens/` for Admin Console `/admin/` & Mobile UI, `lib/l10n/` for `zh` / `en` / `ja` strings, `android/` and `ios/` native wrappers).
- `deploy/` — Standalone `sod-server` deployment (`Dockerfile`, `docker-compose.yml`, `sod-server.service`, `run-server.sh`).
- `scripts/` — Cross-compilation & Xcode project setup scripts (`build_android_jni.sh`, `build_ios_xcframework.sh`, `setup_ios_xcode_project.rb`).

---

## Development & Verification Commands

### Rust Workspace
```bash
cd rust
# Full check (including default mysql-backend feature)
cargo check --workspace

# Mobile minimal check (without mysql-backend)
cargo check --workspace --no-default-features

# Run unit & integration tests
cargo test --workspace
```

### Flutter Frontend (Web & Mobile)
```bash
cd app
flutter pub get
flutter analyze
flutter test

# Unified Web build (serves Player Portal at / and Admin Console at /admin/)
flutter build web --release --base-href /
```

### Internationalization (`app/lib/l10n/`)
If you add or modify UI strings in `app/lib/`, update **all three** locale maps (`strings_zh.dart`, `strings_en.dart`, `strings_ja.dart`) to keep 100% key parity.

---

## Pull Request Guidelines

1. Keep changes focused and well-scoped; avoid mixing unrelated refactors.
2. Ensure `cargo check --workspace`, `cargo check --workspace --no-default-features`, `cargo test --workspace`, and `flutter analyze` pass before opening a PR.
3. Never commit runtime data (`sod_data/`, `*.db`, `certs/`, `asset_cache/`), secrets, or copyrighted assets.
4. Update `README.md`, `README.en.md`, `README.ja.md`, or `docs/ARCHITECTURE.md` if you change CLI flags, environment variables, or public APIs.
