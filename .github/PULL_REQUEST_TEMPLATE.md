## Summary
Describe what this PR changes and why.

## Component(s) Touched
- [ ] `rust/sod-core` (Server / DB / Realtime / Assets / VPN)
- [ ] `app/` (Flutter Web Portal / Admin Console / Mobile / l10n)
- [ ] `deploy/` or `scripts/`
- [ ] Documentation (`README*.md`, `docs/`, etc.)

## Verification
Report the exact commands you ran after your final edit:
- [ ] `cd rust && cargo check --workspace`
- [ ] `cd rust && cargo check --workspace --no-default-features`
- [ ] `cd rust && cargo test --workspace`
- [ ] `cd app && flutter analyze`
- [ ] `cd app && flutter test`
- [ ] If UI text changed: verified key parity across `strings_zh.dart`, `strings_en.dart`, and `strings_ja.dart`

## License & Policy Checklist
- [ ] I confirm my contribution is submitted under **GPL-3.0** (matching `LICENSE`).
- [ ] No copyrighted game assets, master data dumps, secrets, or runtime data (`sod_data/`, `*.db`, `certs/`) are included.
