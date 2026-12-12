---
name: Bug Report
about: Report a bug in Sirius (Rust server, Flutter Web/Mobile UI, or deployment)
title: "[Bug]: "
labels: bug
---

## Describe the Bug
A clear and concise description of what happened.

## Environment
- **Mode**: Standalone Server (`sod-server`) / Docker Compose / Mobile Android / Mobile iOS / CLI (`sod-cli`)
- **Database Backend**: SQLite / MySQL 8.x
- **Asset Mode**: Unpacked (`local_assets_dir` / WebDAV / S3) / ZIP Streaming (`asset-of-dreams`) / Remote Forward
- **OS & Architecture**: (e.g., Ubuntu 24.04 x86_64, macOS arm64, Android 16, iOS 18)
- **Commit / Version**:

## Steps to Reproduce
1. ...
2. ...
3. ...

## Expected Behavior
What you expected to happen.

## Logs / Screenshots
Paste relevant `sod-server` logs, `/_sod/logs` output, or browser console errors (redact any tokens, passwords, or database URLs!).

## Checklist
- [ ] I have redacted any secrets (`SOD_ADMIN_TOKEN`, `SOD_JWT_SECRET`, `SOD_DATABASE_URL`, S3/WebDAV credentials).
- [ ] This report does not include copyrighted game assets or proprietary keys.
