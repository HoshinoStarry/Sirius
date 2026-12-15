# Sirius

[中文](README.md) · [English](README.en.md) · [日本語](README.ja.md)

某サービス終了済みモバイル演劇アイドルリズムゲーム向けのプライベートサーバー（Rust）・Webポータル・モバイルアプリ（Flutter）。

## セットアップ

Linux / macOS 環境を推奨（Rust ツールチェーンと、Web UI ビルド用の Flutter SDK が必要です）。

```bash
cd rust
cargo build --release --bin sod-server

cd ../app
flutter pub get
flutter build web --release --base-href /
```

Docker Compose（デフォルト SQLite）：

```bash
cd deploy
docker compose up -d --build
# MySQL 8.4 を有効にする場合（deploy/docker-compose.yml の SOD_DATABASE_URL を設定）：
# docker compose --profile mysql up -d --build
```

モバイルビルド（Bundle ID / Application ID: `host.hoshino.sirius.mobileserver`）：

```bash
# Android（Android NDK + cargo-ndk が必要）
./scripts/build_android_jni.sh
cd app && flutter pub get && flutter build apk --release

# iOS（macOS + Xcode、Network Extensions / App Groups 有効化）
./scripts/build_ios_xcframework.sh
```

## 起動

```bash
./rust/target/release/sod-server \
  --data-dir /var/lib/server-of-dreams \
  --web-dir ./app/build/web \
  --local-assets-dir /opt/server-of-dreams/_data/assets
```

起動後、`http://<IP>:18080/`（プレイヤーポータル）および `http://<IP>:18080/admin/`（管理コンソール）にアクセスします。

| 資料・参照 | リンク |
|---|---|
| アーキテクチャ | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| 完全 API ドキュメント | [docs/API.md](docs/API.md) |
| Open API 仕様 | [docs/OPEN_API.md](docs/OPEN_API.md) |
| セキュリティチェックリスト | [SECURITY.md](SECURITY.md) |
| 帰属表示・変更通知 | [NOTICE](NOTICE) |
| コントリビュートガイド | [CONTRIBUTING.md](CONTRIBUTING.md) |
| アセットソース | [asset-of-dreams](https://github.com/Ryota537/asset-of-dreams) |

## 設定

主な CLI 引数と環境変数（実行時設定は管理コンソールからも保存可能）：

| 引数 | 環境変数 | デフォルト | 説明 |
|---|---|---|---|
| `--data-dir <DIR>` | `SOD_DATA_DIR` | `./sod_data` | DB・自作譜面・キャッシュ・証明書ディレクトリ |
| `--http-port <PORT>` | `SOD_HTTP_PORT` | `18080` | Webポータル `/`・管理 `/admin/` ポート |
| `--https-port <PORT>` | `SOD_HTTPS_PORT` | `18443` | ゲーム HTTPS API・アセット配信ポート |
| `--realtime-port <PORT>` | `SOD_REALTIME_PORT` | `18444` | MagicOnion Realtime (`h2c`) ポート |
| `--lan-dns` / `--no-dns` | `SOD_DNS_ENABLED` | 有効 | 内蔵 LAN DNS（`--dns-port`、既定 `5353`） |
| `--public-ip <IP>` | `SOD_PUBLIC_IP` | 自動検出 | 内蔵 DNS が返す IP アドレス |
| `--unlock-all-music` | `SOD_UNLOCK_ALL_MUSIC` | `false` | 全楽曲・譜面の解放 |
| `--allow-guest-register` | `SOD_ALLOW_GUEST_REGISTER` | `false` | ゲーム内新規登録（既定は Web 引き継ぎログイン） |
| `--admin-token <TOK>` | `SOD_ADMIN_TOKEN` | 空 | `/_sod/*` 管理 API トークン |
| `--web-dir <DIR>` | `SOD_WEB_DIR` | 自動検出 | Flutter Web ビルドディレクトリ |
| `--local-assets-dir <DIR>` | `SOD_LOCAL_ASSETS_DIR` | 空 | 展開済みローカルアセットルート |
| `--enable-zip-streaming` | `SOD_ENABLE_ZIP_STREAMING` | `false` | HTTP Range ZIP ストリーミング有効化 |
| `--webdav-url` / `SOD_S3_ENDPOINT` | `--help` 参照 | 空 | WebDAV / S3 互換ストレージ |
| `player_portal.site_title` / `site_logo_url` | `config.json` | `"Sirius"` / `""` | ポータルタイトル・カスタムロゴ URL |

## 機能

✅ 実装済み · 🚧 開発中

| 機能 | | 機能 | |
|---|:--:|---|:--:|
| 引き継ぎコード＋ワンタイムパスログイン | ✅ | キャラ育成（Lv / 覚醒 / センス / 才能開花） | ✅ |
| MasterData・複数ストレージ対応アセット配信 | ✅ | スターランク報酬・アクセサリー強化 | ✅ |
| フレンド・プレゼントボックス・お知らせ | ✅ | ストーリー・個別シナリオ・4コマ漫画 | ✅ |
| ガチャ・ピックアップ管理 | ✅ | ポスター・フォト・プロフィール編集 | ✅ |
| ライブプレイ・スコア・ランキング | ✅ | レッスン・公演・ショップ・交換所 | ✅ |
| SpRate 計算（Stella / Olivier 対応） | ✅ | お気に入り登録・全曲解放切替 | ✅ |
| 自作譜面審査・3Dプレビュー・ジャケット/音声生成 | ✅ | 自作譜面プッシュ時自動お気に入り・検索 | ✅ |
| アカウント編集後のオンライン端末メンテナンス通知 | ✅ | プレイヤーポータル＆管理コンソール | ✅ |
| サイトタイトル＆ロゴ（ファビコン含む）カスタマイズ | ✅ | 内蔵 `smoltcp` VPN・LAN DNS・リモート転送 | ✅ |
| MagicOnion マルチライブ・劇団チャット | 🚧 | イベント・ランキング機能 | 🚧 |

## 謝辞

- [UnknownSekai/server-of-dreams](https://github.com/UnknownSekai/server-of-dreams)：上流サーバープロトコル設計参照 (GPL-3.0)
- [Ryota537/asset-of-dreams](https://github.com/Ryota537/asset-of-dreams)：アーカイブ済みゲームアセットソース
- [TeamOpenSirius/SiriusChartViewer](https://github.com/TeamOpenSirius/SiriusChartViewer)：ブラウザ 3D 譜面プレビューエンジン (GPL-3.0-only)
- 上流謝辞：[t-wy](https://github.com/t-wy)（ユーザーIDハッシュ）、[wds-sirius/Adv-Resource](https://github.com/wds-sirius/Adv-Resource)（エピソードデータ）、[Alehero](https://github.com/Alehero/yumesute-preservation-server) / [ulong32](https://github.com/Alehero/yumesute-preservation-server/issues/1)（SpRate計算）

## ライセンス・免責事項

- **ライセンス**：**GNU General Public License v3.0 (GPL-3.0)** で公開されています。詳細は [LICENSE](LICENSE) および [NOTICE](NOTICE) をご参照ください。
- **ブランドカスタマイズと帰属表示（GPL-3.0 第7条(b)）**：サイトタイトルおよびロゴのカスタマイズは自由ですが、再配布・改変・公開運用時に **Credits（クレジット／このプロジェクトについて）ページ**および作者・上流プロジェクト表記を削除・非表示・無効化することは禁止されています。
- **免責事項**：技術研究・学習・個人データ保存のみを目的としており、原ゲームの権利元および公式運営とは一切関係ありません。著作物であるアセットや秘密鍵は含まれていません。
