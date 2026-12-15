import 'dart:async';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/passkey_helper.dart';
import '../services/player_api.dart';
import '../ui/app_theme.dart';
import '../ui/app_widgets.dart';
import '../ui/credits_page.dart';
import '../widgets/turnstile_widget.dart';
import 'portal_profile_screen.dart' show kThirdPartyScopes;
import 'portal_shop_screen.dart';

class PortalAccountSettingsPage extends StatefulWidget {
  final PlayerApi api;
  final VoidCallback? onOpenAdmin;
  const PortalAccountSettingsPage({
    super.key,
    required this.api,
    this.onOpenAdmin,
  });

  @override
  State<PortalAccountSettingsPage> createState() =>
      _PortalAccountSettingsPageState();
}

class _PortalAccountSettingsPageState extends State<PortalAccountSettingsPage> {
  final _gameNameCtrl = TextEditingController();
  final _introCtrl = TextEditingController();
  final _mainCharCtrl = TextEditingController();
  final _trophy1Ctrl = TextEditingController();
  final _trophy2Ctrl = TextEditingController();
  final _trophy3Ctrl = TextEditingController();
  bool _isPublicRate = true;

  bool _allowThirdPartyRead = false;
  Set<String> _privacyScopes = {'profile', 'scores'};

  List<Map<String, dynamic>> _devApps = [];
  List<Map<String, dynamic>> _devKeys = [];
  final _devAppNameCtrl = TextEditingController();
  final _devAppDescCtrl = TextEditingController();
  final _devAppContactCtrl = TextEditingController();
  final Set<String> _devReqScopes = {'profile', 'scores', 'box'};

  List<Map<String, dynamic>> _devices = [];
  List<Map<String, dynamic>> _passkeys = [];
  bool _loadingDevices = false;
  bool _loading = true;
  bool _busy = false;

  Timer? _totpTimer;
  Map<String, dynamic>? _totpData;
  bool _loadingTotp = false;
  int _totpRemaining = 0;
  int _totpPeriod = 600;

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  @override
  void dispose() {
    _totpTimer?.cancel();
    _gameNameCtrl.dispose();
    _introCtrl.dispose();
    _mainCharCtrl.dispose();
    _trophy1Ctrl.dispose();
    _trophy2Ctrl.dispose();
    _trophy3Ctrl.dispose();
    _devAppNameCtrl.dispose();
    _devAppDescCtrl.dispose();
    _devAppContactCtrl.dispose();
    super.dispose();
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _refresh() async {
    if (!mounted) return;
    setState(() => _loading = true);
    final aid = widget.api.activeGameUserId;
    if (widget.api.isLoggedIn && aid != null) {
      final sum = await widget.api.fetchMySummary();
      final priv = await widget.api.fetchPrivacy();
      if (!mounted) return;
      setState(() {
        if (sum['ok'] == true) {
          final profile = (sum['profile'] as Map<String, dynamic>?) ?? {};
          final user = (sum['user'] as Map<String, dynamic>?) ?? {};
          _gameNameCtrl.text = (profile['name'] ?? user['name'] ?? '').toString();
          _introCtrl.text = (profile['introduction'] ?? '').toString();
          _isPublicRate = profile['is_public_player_rate'] != false;
          _mainCharCtrl.text = (profile['main_character_master_id'] ?? '').toString();
          _trophy1Ctrl.text = (profile['trophy_id1'] ?? '').toString();
          _trophy2Ctrl.text = (profile['trophy_id2'] ?? '').toString();
          _trophy3Ctrl.text = (profile['trophy_id3'] ?? '').toString();
        }
        if (priv['ok'] == true) {
          _allowThirdPartyRead = priv['allow_third_party_read'] == true;
          final rawScopes = priv['scopes'];
          if (rawScopes is List) {
            _privacyScopes = rawScopes.map((e) => e.toString()).toSet();
          } else if (rawScopes is String && rawScopes.trim().isNotEmpty) {
            _privacyScopes = rawScopes
                .split(',')
                .map((e) => e.trim())
                .where((e) => e.isNotEmpty)
                .toSet();
          }
        }
      });
      await _loadDevices();
      if (_totpData != null) {
        unawaited(_loadTakeoverTotp(aid));
      }
    } else {
      _totpTimer?.cancel();
      if (mounted) {
        setState(() {
          _totpData = null;
          _totpRemaining = 0;
        });
      }
    }
    await _loadDeveloperStatus();
    if (widget.api.isLoggedIn && PasskeyHelper.isSupported) {
      final pks = await widget.api.listPasskeys();
      if (mounted) setState(() => _passkeys = pks);
    }
    if (!mounted) return;
    setState(() => _loading = false);
  }

  Future<void> _loadTakeoverTotp(int gameUserId) async {
    _totpTimer?.cancel();
    if (!mounted || !widget.api.isLoggedIn) return;
    setState(() => _loadingTotp = true);
    final res = await widget.api.fetchTakeoverCode(gameUserId);
    if (!mounted || widget.api.activeGameUserId != gameUserId) return;
    if (res['ok'] == true) {
      final rem = (res['remaining_seconds'] as num?)?.toInt() ?? 600;
      final period = (res['period_seconds'] as num?)?.toInt() ?? 600;
      final effectivePeriod = period > 0 ? period : 600;
      setState(() {
        _totpData = res;
        _totpRemaining = rem.clamp(1, effectivePeriod);
        _totpPeriod = effectivePeriod;
        _loadingTotp = false;
      });
      _totpTimer = Timer.periodic(const Duration(seconds: 1), (t) {
        if (!mounted || widget.api.activeGameUserId != gameUserId) {
          t.cancel();
          return;
        }
        if (_totpRemaining <= 1) {
          t.cancel();
          _loadTakeoverTotp(gameUserId);
        } else {
          setState(() => _totpRemaining--);
        }
      });
    } else {
      setState(() => _loadingTotp = false);
    }
  }

  String _formatMmSs(int secs) {
    final s = secs < 0 ? 0 : secs;
    final m = s ~/ 60;
    final rem = s % 60;
    return '${m.toString().padLeft(2, '0')}:${rem.toString().padLeft(2, '0')}';
  }

  String _formatTotpSpaced(String code) {
    final clean = code.trim();
    if (clean.length == 8) {
      return '${clean.substring(0, 4)} ${clean.substring(4, 8)}';
    }
    if (clean.length == 6) {
      return '${clean.substring(0, 3)} ${clean.substring(3, 6)}';
    }
    return clean;
  }

  Future<void> _setTakeoverPasswordDialog(int gameUserId) async {
    final pwCtrl = TextEditingController();
    final failMsg = context.tr('common_op_failed');
    final ok = await showResponsiveSheet<bool>(
      context: context,
      title: context.tr('takeover_set_static_btn'),
      builder: (ctx) => TextField(
        controller: pwCtrl,
        decoration: InputDecoration(labelText: ctx.tr('takeover_static_pw_hint')),
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(false), child: Text(context.tr('common_cancel'))),
        FilledButton(onPressed: () => Navigator.of(context).pop(true), child: Text(context.tr('common_confirm'))),
      ],
    );
    final customPw = pwCtrl.text.trim();
    pwCtrl.dispose();
    if (ok != true) return;
    final res = await widget.api.setTakeoverPassword(
      gameUserId,
      password: customPw.isEmpty ? null : customPw,
    );
    if (!mounted) return;
    if (res['ok'] == true) {
      final staticPw = (res['static_password'] ?? '').toString();
      await _loadTakeoverTotp(gameUserId);
      if (!mounted) return;
      await showDialog<void>(
        context: context,
        builder: (ctx) => AlertDialog(
          title: Text(ctx.tr('takeover_static_result')),
          content: SelectableText(
            staticPw,
            style: const TextStyle(fontFamily: 'monospace', fontSize: 20, fontWeight: FontWeight.w700),
          ),
          actions: [
            TextButton.icon(
              onPressed: () async {
                final copiedMsg = ctx.tr('common_copied');
                final failCopyMsg = ctx.tr('common_op_failed');
                final okCopy = await copyTextToClipboard(staticPw);
                if (!mounted) return;
                _snack(okCopy ? copiedMsg : failCopyMsg);
              },
              icon: const Icon(Icons.copy, size: 16),
              label: Text(ctx.tr('common_copied')),
            ),
            FilledButton(onPressed: () => Navigator.of(ctx).pop(), child: Text(ctx.tr('common_close'))),
          ],
        ),
      );
    } else {
      _snack((res['error'] ?? failMsg).toString());
    }
  }

  void _showLanguageSheet() {
    final current = AppL10nScope.maybeOf(context)?.lang ?? AppLang.zh;
    showResponsiveSheet<void>(
      context: context,
      title: context.tr('common_language'),
      builder: (ctx) {
        final ccs = Theme.of(ctx).colorScheme;
        return ExpressiveListGroup(
          children: AppLang.values.map((lang) {
            return ListTile(
              title: Text(lang.nativeName),
              trailing: current == lang ? Icon(Icons.check, color: ccs.primary) : null,
              onTap: () {
                AppL10nScope.maybeOf(ctx)?.setLang(lang);
                Navigator.of(ctx).pop();
              },
            );
          }).toList(),
        );
      },
    );
  }

  Future<void> _loadDevices() async {
    if (!mounted || !widget.api.isLoggedIn || widget.api.activeGameUserId == null) {
      return;
    }
    setState(() => _loadingDevices = true);
    final res = await widget.api.fetchMyDevices();
    if (!mounted) return;
    setState(() {
      _loadingDevices = false;
      if (res['ok'] == true) {
        _devices = (res['devices'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
      }
    });
  }

  Future<void> _loadDeveloperStatus() async {
    if (!widget.api.isLoggedIn) {
      if (mounted) {
        setState(() {
          _devApps = [];
          _devKeys = [];
        });
      }
      return;
    }
    final res = await widget.api.fetchDeveloperStatus();
    if (!mounted) return;
    if (res['ok'] == true) {
      setState(() {
        _devApps = (res['applications'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _devKeys = (res['keys'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
      });
    }
  }

  String _fmtDeviceTs(dynamic raw) {
    final ts = (raw as num?)?.toInt() ?? 0;
    if (ts <= 0) return '-';
    final dt = DateTime.fromMillisecondsSinceEpoch(ts * 1000).toLocal();
    String p2(int n) => n.toString().padLeft(2, '0');
    return '${dt.year}-${p2(dt.month)}-${p2(dt.day)} ${p2(dt.hour)}:${p2(dt.minute)}';
  }

  IconData _devicePlatformIcon(String platform) {
    final lower = platform.toLowerCase();
    if (lower.contains('ios') || lower.contains('appstore')) return Icons.phone_iphone;
    if (lower.contains('android') || lower.contains('google')) return Icons.phone_android;
    return Icons.devices_other;
  }

  Future<void> _renameDeviceDialog(Map<String, dynamic> d) async {
    final did = (d['device_id'] ?? '').toString();
    final ctrl = TextEditingController(text: (d['label'] ?? '').toString());
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(ctx.tr('devices_rename_btn')),
        content: TextField(
          controller: ctrl,
          decoration: InputDecoration(labelText: ctx.tr('devices_label_hint')),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.of(ctx).pop(false), child: Text(ctx.tr('common_cancel'))),
          FilledButton(onPressed: () => Navigator.of(ctx).pop(true), child: Text(ctx.tr('common_save'))),
        ],
      ),
    );
    final label = ctrl.text.trim();
    ctrl.dispose();
    if (ok != true || label.isEmpty) return;
    final blocked = await widget.api.validateSensitiveInputs([label]);
    if (!mounted) return;
    if (blocked != null) {
      _snack(context.tr('sw_blocked_error'));
      return;
    }
    final res = await widget.api.renameMyDevice(did, label);
    if (!mounted) return;
    if (res['ok'] == true) {
      setState(() {
        _devices = (res['devices'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
      });
    } else {
      _snack((res['error'] ?? context.tr('common_op_failed')).toString());
    }
  }

  Future<void> _saveAccountSettings() async {
    final blockedMsg = context.tr('sw_blocked_error');
    final savedMsg = context.tr('common_saved');
    final saveFailedMsg = context.tr('common_save_failed');
    final blocked = await widget.api.validateSensitiveInputs([
      _gameNameCtrl.text.trim(),
      _introCtrl.text.trim(),
    ]);
    if (!mounted) return;
    if (blocked != null) {
      _snack(blockedMsg);
      return;
    }
    setState(() => _busy = true);
    final payload = <String, dynamic>{
      'name': _gameNameCtrl.text.trim(),
      'introduction': _introCtrl.text.trim(),
      'is_public_player_rate': _isPublicRate,
    };
    final mc = int.tryParse(_mainCharCtrl.text.trim());
    if (mc != null) payload['main_character_master_id'] = mc;
    final t1 = int.tryParse(_trophy1Ctrl.text.trim());
    if (t1 != null) payload['trophy_id1'] = t1;
    final t2 = int.tryParse(_trophy2Ctrl.text.trim());
    if (t2 != null) payload['trophy_id2'] = t2;
    final t3 = int.tryParse(_trophy3Ctrl.text.trim());
    if (t3 != null) payload['trophy_id3'] = t3;

    final profRes = await widget.api.updateMyProfile(payload);
    final privRes = await widget.api.updatePrivacy(
      allowThirdPartyRead: _allowThirdPartyRead,
      scopes: _privacyScopes.toList(),
    );
    if (!mounted) return;
    setState(() => _busy = false);
    if (profRes['ok'] == true && privRes['ok'] == true) {
      _snack(savedMsg);
      await widget.api.fetchMe();
    } else {
      final err = (profRes['error'] ?? privRes['error'] ?? saveFailedMsg).toString();
      _snack(err);
    }
  }

  Future<void> _submitDeveloperApp() async {
    final hasActiveApp = _devApps.any((a) => a['status'] == 'pending' || a['status'] == 'approved');
    if (hasActiveApp) {
      _snack(context.tr('dev_one_app_limit'));
      return;
    }
    final appName = _devAppNameCtrl.text.trim();
    if (appName.isEmpty) return;
    final blocked = await widget.api.validateSensitiveInputs([
      appName,
      _devAppDescCtrl.text.trim(),
    ]);
    if (!mounted) return;
    if (blocked != null) {
      _snack(context.tr('sw_blocked_error'));
      return;
    }
    setState(() => _busy = true);
    final res = await widget.api.applyDeveloper(
      appName: appName,
      description: _devAppDescCtrl.text.trim(),
      contact: _devAppContactCtrl.text.trim(),
      requestedScopes: _devReqScopes.toList(),
    );
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      _devAppNameCtrl.clear();
      _devAppDescCtrl.clear();
      _devAppContactCtrl.clear();
      _snack(context.tr('dev_apply_ok'));
      await _loadDeveloperStatus();
    } else {
      _snack((res['error'] ?? context.tr('common_op_failed')).toString());
    }
  }

  Future<void> _createDeveloperKeyDialog(int appId, String appName) async {
    final nameCtrl = TextEditingController(text: 'Default Key');
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text('${ctx.tr('dev_create_key')} · $appName'),
        content: TextField(
          controller: nameCtrl,
          decoration: InputDecoration(labelText: ctx.tr('dev_key_name')),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.of(ctx).pop(false), child: Text(ctx.tr('common_cancel'))),
          FilledButton(onPressed: () => Navigator.of(ctx).pop(true), child: Text(ctx.tr('common_create'))),
        ],
      ),
    );
    final keyName = nameCtrl.text.trim().isEmpty ? 'Default Key' : nameCtrl.text.trim();
    nameCtrl.dispose();
    if (ok != true) return;
    final res = await widget.api.createDeveloperKey(appId: appId, name: keyName);
    if (!mounted) return;
    if (res['ok'] == true) {
      final rawKey = (res['raw_key'] ?? res['api_key'] ?? res['key'] ?? '').toString();
      final curlCmd = 'curl -H "X-Api-Key: $rawKey" "${widget.api.baseUrl}/open/v1/ping"';
      await showResponsiveSheet<void>(
        context: context,
        title: context.tr('dev_key_once_title'),
        builder: (ctx) => Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            SelectableText(
              rawKey,
              style: const TextStyle(fontFamily: 'monospace', fontWeight: FontWeight.w700),
            ),
            const SizedBox(height: 12),
            Text(ctx.tr('dev_curl_sample'), style: Theme.of(ctx).textTheme.labelMedium),
            const SizedBox(height: 4),
            SelectableText(
              curlCmd,
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: () async {
              final copiedMsg = context.tr('common_copied');
              final failMsg = context.tr('common_op_failed');
              final ok = await copyTextToClipboard(rawKey);
              if (!mounted) return;
              _snack(ok ? copiedMsg : failMsg);
            },
            child: Text(context.tr('dev_copy_key')),
          ),
          TextButton(
            onPressed: () async {
              final copiedMsg = context.tr('common_copied');
              final failMsg = context.tr('common_op_failed');
              final ok = await copyTextToClipboard(curlCmd);
              if (!mounted) return;
              _snack(ok ? copiedMsg : failMsg);
            },
            child: Text(context.tr('dev_copy_curl')),
          ),
          FilledButton(onPressed: () => Navigator.of(context).pop(), child: Text(context.tr('common_close'))),
        ],
      );
      await _loadDeveloperStatus();
    } else {
      _snack((res['error'] ?? context.tr('common_op_failed')).toString());
    }
  }

  Future<void> _bindEmailDialog() async {
    final emailCtrl = TextEditingController(text: widget.api.webUserEmail);
    final codeCtrl = TextEditingController();
    String tsToken = '';
    String? errMsg;
    String? infoMsg;
    int cooldown = 0;
    bool sending = false;
    bool submitting = false;
    Timer? timer;

    final ok = await showResponsiveSheet<bool>(
      context: context,
      title: widget.api.webUserEmailVerified
          ? context.tr('portal_email_change_btn')
          : context.tr('portal_email_bind_btn'),
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setS) {
          Future<void> sendCode() async {
            final email = emailCtrl.text.trim();
            if (!email.contains('@') || !email.contains('.')) {
              setS(() => errMsg = ctx.tr('portal_enter_email'));
              return;
            }
            if (widget.api.turnstileEnabled && tsToken.isEmpty) {
              setS(() => errMsg = ctx.tr('portal_turnstile_required'));
              return;
            }
            setS(() {
              sending = true;
              errMsg = null;
              infoMsg = null;
            });
            final res = await widget.api.sendEmailCode(
              email: email,
              purpose: 'bind_email',
              turnstileToken: widget.api.turnstileEnabled ? tsToken : null,
            );
            if (!ctx.mounted) return;
            setS(() {
              sending = false;
              tsToken = '';
            });
            if (res['ok'] == true) {
              timer?.cancel();
              cooldown = (res['cooldown_seconds'] as num?)?.toInt() ??
                  widget.api.emailResendCooldown;
              timer = Timer.periodic(const Duration(seconds: 1), (t) {
                if (!ctx.mounted) {
                  t.cancel();
                  return;
                }
                if (cooldown <= 1) {
                  t.cancel();
                  setS(() => cooldown = 0);
                } else {
                  setS(() => cooldown--);
                }
              });
              setS(() => infoMsg = ctx.trFmt('portal_code_sent', {'email': email}));
            } else {
              setS(() => errMsg = (res['error'] ?? ctx.tr('portal_auth_fail')).toString());
            }
          }

          return Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              TextField(
                controller: emailCtrl,
                keyboardType: TextInputType.emailAddress,
                decoration: InputDecoration(labelText: ctx.tr('portal_email')),
              ),
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: codeCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(labelText: ctx.tr('portal_email_code')),
                    ),
                  ),
                  const SizedBox(width: 8),
                  OutlinedButton(
                    onPressed: (sending || cooldown > 0) ? null : sendCode,
                    child: Text(cooldown > 0
                        ? ctx.trFmt('portal_resend_wait', {'s': cooldown})
                        : ctx.tr('portal_send_code')),
                  ),
                ],
              ),
              if (widget.api.turnstileEnabled) ...[
                const SizedBox(height: 10),
                TurnstileWidget(
                  siteKey: widget.api.turnstileSiteKey,
                  action: 'send_email_code',
                  onToken: (t) => setS(() => tsToken = t),
                  onExpired: () => setS(() => tsToken = ''),
                ),
              ],
              if (infoMsg != null) ...[
                const SizedBox(height: 8),
                Text(infoMsg!, style: TextStyle(color: Theme.of(ctx).colorScheme.primary)),
              ],
              if (errMsg != null) ...[
                const SizedBox(height: 8),
                Text(errMsg!, style: TextStyle(color: Theme.of(ctx).colorScheme.error)),
              ],
              const SizedBox(height: 14),
              FilledButton(
                onPressed: submitting
                    ? null
                    : () async {
                        final email = emailCtrl.text.trim();
                        final code = codeCtrl.text.trim();
                        if (!email.contains('@') || code.isEmpty) {
                          setS(() => errMsg = ctx.tr('portal_enter_email_code'));
                          return;
                        }
                        setS(() {
                          submitting = true;
                          errMsg = null;
                        });
                        final res = await widget.api.bindEmail(email: email, emailCode: code);
                        if (!ctx.mounted) return;
                        setS(() => submitting = false);
                        if (res['ok'] == true) {
                          Navigator.of(ctx).pop(true);
                        } else {
                          setS(() => errMsg = (res['error'] ?? ctx.tr('portal_auth_fail')).toString());
                        }
                      },
                child: Text(ctx.tr('common_confirm')),
              ),
            ],
          );
        },
      ),
    );
    timer?.cancel();
    emailCtrl.dispose();
    codeCtrl.dispose();
    if (ok == true && mounted) {
      _snack(context.tr('portal_email_bind_ok'));
      setState(() {});
    }
  }

  Future<void> _openPasskeySheet() async {
    if (!PasskeyHelper.isSupported) {
      _snack(context.tr('portal_passkey_unsupported'));
      return;
    }
    final labelCtrl = TextEditingController();
    var items = List<Map<String, dynamic>>.from(_passkeys);
    var busy = false;
    await showResponsiveSheet<void>(
      context: context,
      title: context.tr('portal_passkey_section'),
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setS) {
          final ccs = Theme.of(ctx).colorScheme;
          return Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (items.isEmpty)
                EmptyStateBox(
                  message: ctx.tr('portal_passkey_empty'),
                  icon: Icons.fingerprint,
                )
              else
                ExpressiveListGroup(
                  itemColor: ccs.surfaceContainer,
                  children: items.map((pk) {
                    final id = (pk['id'] as num?)?.toInt() ?? 0;
                    final label = (pk['label'] ?? 'Passkey').toString();
                    final createdAt = (pk['created_at'] as num?)?.toInt() ?? 0;
                    String dateStr = '';
                    if (createdAt > 0) {
                      final dt = DateTime.fromMillisecondsSinceEpoch(createdAt ~/ 1000).toLocal();
                      dateStr = '${dt.year}-${dt.month.toString().padLeft(2, '0')}-${dt.day.toString().padLeft(2, '0')}';
                    }
                    return ListTile(
                      leading: const Icon(Icons.fingerprint, size: 20),
                      title: Text(label.isEmpty ? 'Passkey #$id' : label),
                      subtitle: dateStr.isNotEmpty ? Text(dateStr) : null,
                      trailing: IconButton(
                        icon: Icon(Icons.delete_outline, color: ccs.error, size: 20),
                        onPressed: busy
                            ? null
                            : () async {
                                setS(() => busy = true);
                                final delOkMsg = ctx.tr('portal_passkey_deleted');
                                final failMsg = ctx.tr('common_op_failed');
                                final res = await widget.api.deletePasskey(id);
                                if (!ctx.mounted) return;
                                if (res['ok'] == true) {
                                  items = items.where((e) => (e['id'] as num?)?.toInt() != id).toList();
                                  if (mounted) setState(() => _passkeys = items);
                                  setS(() => busy = false);
                                  _snack(delOkMsg);
                                } else {
                                  setS(() => busy = false);
                                  _snack((res['error'] ?? failMsg).toString());
                                }
                              },
                      ),
                    );
                  }).toList(),
                ),
              const SizedBox(height: 14),
              TextField(
                controller: labelCtrl,
                decoration: InputDecoration(
                  labelText: ctx.tr('portal_passkey_label'),
                  prefixIcon: const Icon(Icons.badge_outlined, size: 20),
                ),
              ),
              const SizedBox(height: 10),
              FilledButton.icon(
                onPressed: busy
                    ? null
                    : () async {
                        final addedMsg = ctx.tr('portal_passkey_added');
                        final failMsg = ctx.tr('common_op_failed');
                        setS(() => busy = true);
                        final res = await widget.api.registerPasskey(label: labelCtrl.text.trim());
                        if (!ctx.mounted) return;
                        if (res['ok'] == true) {
                          labelCtrl.clear();
                          final fresh = await widget.api.listPasskeys();
                          if (!ctx.mounted) return;
                          items = fresh;
                          if (mounted) setState(() => _passkeys = fresh);
                          setS(() => busy = false);
                          _snack(addedMsg);
                        } else {
                          setS(() => busy = false);
                          _snack((res['error'] ?? failMsg).toString());
                        }
                      },
                icon: busy
                    ? const SizedBox(
                        width: 16,
                        height: 16,
                        child: CircularProgressIndicator(strokeWidth: 2),
                      )
                    : const Icon(Icons.fingerprint, size: 18),
                label: Text(ctx.tr('portal_passkey_add')),
              ),
            ],
          );
        },
      ),
    );
    labelCtrl.dispose();
  }

  Future<void> _changePasswordDialog() async {
    final oldCtrl = TextEditingController();
    final newCtrl = TextEditingController();
    final ok = await showResponsiveSheet<bool>(
      context: context,
      title: context.tr('portal_change_pw_title'),
      builder: (ctx) => Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          TextField(controller: oldCtrl, obscureText: true, decoration: InputDecoration(labelText: ctx.tr('portal_old_pw'))),
          const SizedBox(height: 8),
          TextField(controller: newCtrl, obscureText: true, decoration: InputDecoration(labelText: ctx.tr('users_new_pw'))),
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(false), child: Text(context.tr('common_cancel'))),
        FilledButton(onPressed: () => Navigator.of(context).pop(true), child: Text(context.tr('common_confirm'))),
      ],
    );
    final o = oldCtrl.text;
    final n = newCtrl.text;
    oldCtrl.dispose();
    newCtrl.dispose();
    if (ok != true || o.isEmpty || n.isEmpty) return;
    final res = await widget.api.changePassword(oldPassword: o, newPassword: n);
    if (!mounted) return;
    _snack(res['ok'] == true ? context.tr('portal_pw_changed') : (res['error'] ?? context.tr('common_op_failed')).toString());
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final activeId = widget.api.activeGameUserId;
    final activeKeys = _devKeys.where((k) => k['enabled'] == true || k['enabled'] == 1).toList();
    final themeCtrl = AppThemeScope.maybeOf(context);
    final currentLang = AppL10nScope.maybeOf(context)?.lang ?? AppLang.zh;
    final isAdmin = (widget.api.webUser?['role'] ?? '').toString() == 'admin';

    return Scaffold(
      appBar: AppBar(
        title: Text(context.tr('nav_settings')),
        actions: [
          IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
        ],
      ),
      floatingActionButton: (!_loading && activeId != null)
          ? FloatingActionButton.extended(
              onPressed: _busy ? null : _saveAccountSettings,
              icon: const Icon(Icons.save),
              label: Text(context.tr('common_save')),
            )
          : null,
      body: _loading
          ? const Center(child: CircularProgressIndicator())
          : RefreshIndicator(
              onRefresh: _refresh,
              child: ResponsiveBody(
                padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
                children: [
                  ExpressiveListGroup(
                    children: [
                      ListTile(
                        leading: Icon(Icons.palette_outlined, size: 20, color: themeCtrl?.seedColor ?? cs.primary),
                        title: Text(context.tr('theme_monet_title')),
                        trailing: Container(
                          width: 18,
                          height: 18,
                          decoration: BoxDecoration(
                            color: themeCtrl?.seedColor ?? cs.primary,
                            shape: BoxShape.circle,
                          ),
                        ),
                        onTap: () => showMonetThemeSheet(context),
                      ),
                      ListTile(
                        leading: const Icon(Icons.translate, size: 20),
                        title: Text(context.tr('common_language')),
                        trailing: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Text(
                              currentLang.nativeName,
                              style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                            ),
                            const SizedBox(width: 4),
                            const Icon(Icons.chevron_right, size: 20),
                          ],
                        ),
                        onTap: _showLanguageSheet,
                      ),
                      if (isAdmin && widget.onOpenAdmin != null)
                        ListTile(
                          leading: const Icon(Icons.admin_panel_settings_outlined, size: 20),
                          title: Text(context.tr('nav_admin_title')),
                          trailing: const Icon(Icons.chevron_right, size: 20),
                          onTap: () {
                            Navigator.of(context).pop();
                            widget.onOpenAdmin!();
                          },
                        ),
                      ListTile(
                        leading: const Icon(Icons.info_outline, size: 20),
                        title: Text(context.tr('credits_title')),
                        trailing: const Icon(Icons.chevron_right, size: 20),
                        onTap: () {
                          Navigator.of(context).push<void>(
                            MaterialPageRoute(builder: (_) => const CreditsPage()),
                          );
                        },
                      ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  ExpressiveListGroup(
                    children: [
                      if (activeId != null) ...[
                        ListTile(
                          leading: const Icon(Icons.storefront_outlined, size: 20),
                          title: Text(context.tr('portal_tab_shop')),
                          subtitle: Text(context.tr('portal_cdkey_title')),
                          trailing: const Icon(Icons.chevron_right, size: 20),
                          onTap: () {
                            Navigator.of(context).push<void>(
                              MaterialPageRoute(
                                builder: (_) => Scaffold(
                                  appBar: AppBar(title: Text(context.tr('portal_tab_shop'))),
                                  body: PortalShopScreen(api: widget.api),
                                ),
                              ),
                            );
                          },
                        ),
                        ExpansionTile(
                          initiallyExpanded: false,
                          shape: const Border(),
                          collapsedShape: const Border(),
                          leading: const Icon(Icons.phonelink_lock, size: 20),
                          tilePadding: const EdgeInsets.symmetric(horizontal: 16),
                          title: Text(
                            context.tr('portal_totp_card_title'),
                            style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                          ),
                          onExpansionChanged: (expanded) {
                            if (expanded && _totpData == null && !_loadingTotp) {
                              _loadTakeoverTotp(activeId);
                            }
                          },
                          children: [
                            Align(
                              alignment: Alignment.centerRight,
                              child: TextButton.icon(
                                onPressed: _loadingTotp ? null : () => _loadTakeoverTotp(activeId),
                                icon: const Icon(Icons.refresh, size: 16),
                                label: Text(context.tr('portal_totp_refresh')),
                              ),
                            ),
                            if (_loadingTotp && _totpData == null)
                              const Padding(
                                padding: EdgeInsets.symmetric(vertical: 12),
                                child: LinearProgressIndicator(),
                              )
                            else if (_totpData != null) ...[
                              LayoutBuilder(
                                builder: (context, constraints) {
                                  final rawCode = (_totpData!['linkage_code'] ?? '').toString();
                                  final rawPw = (_totpData!['totp_code'] ?? '').toString();
                                  final codeTile = Material(
                                    color: cs.surface,
                                    borderRadius: BorderRadius.circular(18),
                                    clipBehavior: Clip.antiAlias,
                                    child: InkWell(
                                      onTap: () async {
                                        final copiedMsg = context.tr('common_copied');
                                        final failMsg = context.tr('common_op_failed');
                                        final ok = await copyTextToClipboard(rawCode);
                                        if (!mounted) return;
                                        _snack(ok ? copiedMsg : failMsg);
                                      },
                                      child: Padding(
                                        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
                                        child: Row(
                                          children: [
                                            Expanded(
                                              child: Column(
                                                crossAxisAlignment: CrossAxisAlignment.start,
                                                children: [
                                                  Text(
                                                    context.tr('portal_totp_linkage_code'),
                                                    style: Theme.of(context).textTheme.labelSmall?.copyWith(color: cs.onSurfaceVariant),
                                                  ),
                                                  const SizedBox(height: 2),
                                                  Text(
                                                    rawCode,
                                                    style: const TextStyle(fontFamily: 'monospace', fontSize: 18, fontWeight: FontWeight.w700),
                                                  ),
                                                ],
                                              ),
                                            ),
                                            Icon(Icons.copy, size: 18, color: cs.onSurfaceVariant),
                                          ],
                                        ),
                                      ),
                                    ),
                                  );

                                  final pwTile = Material(
                                    color: cs.primaryContainer.withValues(alpha: 0.78),
                                    borderRadius: BorderRadius.circular(18),
                                    clipBehavior: Clip.antiAlias,
                                    child: InkWell(
                                      onTap: () async {
                                        final copiedMsg = context.tr('common_copied');
                                        final failMsg = context.tr('common_op_failed');
                                        final ok = await copyTextToClipboard(rawPw);
                                        if (!mounted) return;
                                        _snack(ok ? copiedMsg : failMsg);
                                      },
                                      child: Padding(
                                        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
                                        child: Row(
                                          children: [
                                            Expanded(
                                              child: Column(
                                                crossAxisAlignment: CrossAxisAlignment.start,
                                                children: [
                                                  Text(
                                                    context.tr('portal_totp_dynamic_pw'),
                                                    style: Theme.of(context).textTheme.labelSmall?.copyWith(color: cs.onPrimaryContainer),
                                                  ),
                                                  const SizedBox(height: 2),
                                                  Text(
                                                    _formatTotpSpaced(rawPw),
                                                    style: TextStyle(
                                                      fontFamily: 'monospace',
                                                      fontSize: 24,
                                                      fontWeight: FontWeight.w900,
                                                      letterSpacing: 2,
                                                      color: cs.onPrimaryContainer,
                                                    ),
                                                  ),
                                                ],
                                              ),
                                            ),
                                            Icon(Icons.copy, size: 18, color: cs.onPrimaryContainer),
                                          ],
                                        ),
                                      ),
                                    ),
                                  );

                                  if (constraints.maxWidth < 520) {
                                    return Column(
                                      crossAxisAlignment: CrossAxisAlignment.stretch,
                                      children: [
                                        codeTile,
                                        const SizedBox(height: 10),
                                        pwTile,
                                      ],
                                    );
                                  }
                                  return Row(
                                    children: [
                                      Expanded(child: codeTile),
                                      const SizedBox(width: 12),
                                      Expanded(child: pwTile),
                                    ],
                                  );
                                },
                              ),
                              const SizedBox(height: 10),
                              Row(
                                children: [
                                  Expanded(
                                    child: ClipRRect(
                                      borderRadius: BorderRadius.circular(6),
                                      child: LinearProgressIndicator(
                                        value: _totpPeriod > 0 ? (_totpRemaining / _totpPeriod).clamp(0.0, 1.0) : 0.0,
                                        minHeight: 6,
                                      ),
                                    ),
                                  ),
                                  const SizedBox(width: 10),
                                  Text(
                                    context.trFmt('portal_totp_countdown', {'sec': _formatMmSs(_totpRemaining)}),
                                    style: Theme.of(context).textTheme.labelMedium?.copyWith(
                                          fontFeatures: const [FontFeature.tabularFigures()],
                                        ),
                                  ),
                                ],
                              ),
                              const SizedBox(height: 10),
                              Wrap(
                                spacing: 8,
                                runSpacing: 8,
                                crossAxisAlignment: WrapCrossAlignment.center,
                                children: [
                                  InlineBadge(
                                    icon: _totpData!['has_static_password'] == true ? Icons.verified_user_outlined : Icons.password_outlined,
                                    label: _totpData!['has_static_password'] == true
                                        ? context.tr('takeover_static_set')
                                        : context.tr('takeover_static_unset'),
                                    backgroundColor: cs.surface,
                                    foregroundColor: cs.onSurface,
                                  ),
                                  OutlinedButton.icon(
                                    onPressed: () => _setTakeoverPasswordDialog(activeId),
                                    icon: const Icon(Icons.key, size: 16),
                                    label: Text(context.tr('takeover_set_static_btn')),
                                  ),
                                ],
                              ),
                            ],
                          ],
                        ),
                        ExpansionTile(
                          initiallyExpanded: false,
                          shape: const Border(),
                          collapsedShape: const Border(),
                          leading: const Icon(Icons.edit_outlined, size: 20),
                          tilePadding: const EdgeInsets.symmetric(horizontal: 16),
                          title: Text(context.tr('portal_edit_profile'), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700)),
                          children: [
                            TextField(controller: _gameNameCtrl, decoration: InputDecoration(labelText: context.tr('portal_player_name'))),
                            const SizedBox(height: 8),
                            TextField(controller: _introCtrl, decoration: InputDecoration(labelText: context.tr('portal_player_intro'))),
                            const SizedBox(height: 8),
                            ResponsiveFormRow(
                              mobileColumns: 2,
                              children: [
                                TextField(controller: _mainCharCtrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: context.tr('portal_main_char'))),
                                TextField(controller: _trophy1Ctrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: context.tr('portal_trophy_1'))),
                                TextField(controller: _trophy2Ctrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: context.tr('portal_trophy_2'))),
                                TextField(controller: _trophy3Ctrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: context.tr('portal_trophy_3'))),
                              ],
                            ),
                            SwitchListTile(
                              contentPadding: EdgeInsets.zero,
                              title: Text(context.tr('portal_public_rate')),
                              value: _isPublicRate,
                              onChanged: (v) => setState(() => _isPublicRate = v),
                            ),
                          ],
                        ),
                        ExpansionTile(
                          initiallyExpanded: false,
                          shape: const Border(),
                          collapsedShape: const Border(),
                          leading: const Icon(Icons.devices_outlined, size: 20),
                          tilePadding: const EdgeInsets.symmetric(horizontal: 16),
                          title: Text(
                            '${context.tr('devices_title')} (${_devices.where((d) => d['revoked'] != true).length})',
                            style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                          ),
                          children: [
                            Align(
                              alignment: Alignment.centerLeft,
                              child: Wrap(
                                spacing: 8,
                                runSpacing: 8,
                                crossAxisAlignment: WrapCrossAlignment.center,
                                children: [
                                  if (_devices.any((d) => d['revoked'] != true))
                                    OutlinedButton.icon(
                                      onPressed: () async {
                                        final revMsg = context.tr('devices_revoked_ok');
                                        final yes = await showDialog<bool>(
                                          context: context,
                                          builder: (ctx) => AlertDialog(
                                            title: Text(ctx.tr('devices_revoke_all')),
                                            content: Text(ctx.tr('devices_revoke_all_confirm')),
                                            actions: [
                                              TextButton(onPressed: () => Navigator.of(ctx).pop(false), child: Text(ctx.tr('common_cancel'))),
                                              FilledButton(onPressed: () => Navigator.of(ctx).pop(true), child: Text(ctx.tr('common_confirm'))),
                                            ],
                                          ),
                                        );
                                        if (yes != true) return;
                                        final res = await widget.api.revokeAllMyDevices();
                                        if (!mounted) return;
                                        if (res['ok'] == true) {
                                          setState(() {
                                            _devices = (res['devices'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
                                          });
                                          _snack(revMsg);
                                        }
                                      },
                                      icon: const Icon(Icons.logout, size: 16),
                                      label: Text(context.tr('devices_revoke_all')),
                                    ),
                                  IconButton(
                                    tooltip: context.tr('common_refresh'),
                                    onPressed: _loadingDevices ? null : _loadDevices,
                                    icon: const Icon(Icons.refresh, size: 18),
                                  ),
                                ],
                              ),
                            ),
                            const SizedBox(height: 8),
                            if (_loadingDevices && _devices.isEmpty)
                              const LinearProgressIndicator()
                            else if (_devices.isEmpty)
                              EmptyStateBox(
                                message: context.tr('devices_empty'),
                                icon: Icons.devices_other_outlined,
                              )
                            else
                              ExpressiveListGroup(
                                itemColor: cs.surfaceContainer,
                                children: _devices.map((d) {
                                  final did = (d['device_id'] ?? '').toString();
                                  final label = (d['label'] ?? did).toString();
                                  final platform = (d['platform'] ?? 'Unknown').toString();
                                  final ip = (d['last_ip'] ?? '').toString();
                                  final method = (d['login_method'] ?? '').toString();
                                  final revoked = d['revoked'] == true;
                                  return Padding(
                                    padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
                                    child: Column(
                                      crossAxisAlignment: CrossAxisAlignment.start,
                                      children: [
                                        Row(
                                          children: [
                                            Icon(
                                              _devicePlatformIcon(platform),
                                              size: 20,
                                              color: revoked ? cs.onSurfaceVariant : cs.primary,
                                            ),
                                            const SizedBox(width: 10),
                                            Expanded(
                                              child: Text(
                                                label,
                                                maxLines: 1,
                                                overflow: TextOverflow.ellipsis,
                                                style: const TextStyle(fontWeight: FontWeight.w600),
                                              ),
                                            ),
                                            const SizedBox(width: 8),
                                            InlineBadge(
                                              label: revoked ? context.tr('devices_status_revoked') : context.tr('devices_status_active'),
                                              backgroundColor: revoked ? cs.surfaceContainerHigh : cs.secondaryContainer,
                                              foregroundColor: revoked ? cs.onSurfaceVariant : cs.onSecondaryContainer,
                                            ),
                                          ],
                                        ),
                                        const SizedBox(height: 4),
                                        Text(
                                          [
                                            if (platform.isNotEmpty) platform,
                                            if (method.isNotEmpty) method,
                                            if (ip.isNotEmpty) ip,
                                            _fmtDeviceTs(d['last_seen_at']),
                                          ].join(' · '),
                                          style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                        ),
                                        const SizedBox(height: 8),
                                        Wrap(
                                          spacing: 8,
                                          runSpacing: 6,
                                          children: [
                                            OutlinedButton.icon(
                                              onPressed: () => _renameDeviceDialog(d),
                                              icon: const Icon(Icons.edit_outlined, size: 16),
                                              label: Text(context.tr('devices_rename_btn')),
                                            ),
                                            if (!revoked)
                                              OutlinedButton(
                                                onPressed: () async {
                                                  final revMsg = context.tr('devices_revoked_ok');
                                                  final res = await widget.api.revokeMyDevice(did);
                                                  if (!mounted) return;
                                                  if (res['ok'] == true) {
                                                    setState(() {
                                                      _devices = (res['devices'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
                                                    });
                                                    _snack(revMsg);
                                                  }
                                                },
                                                child: Text(context.tr('devices_revoke_btn')),
                                              ),
                                          ],
                                        ),
                                      ],
                                    ),
                                  );
                                }).toList(),
                              ),
                          ],
                        ),
                        ExpansionTile(
                          initiallyExpanded: false,
                          shape: const Border(),
                          collapsedShape: const Border(),
                          leading: const Icon(Icons.privacy_tip_outlined, size: 20),
                          tilePadding: const EdgeInsets.symmetric(horizontal: 16),
                          title: Text(context.tr('privacy_title'), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700)),
                          children: [
                            SwitchListTile(
                              contentPadding: EdgeInsets.zero,
                              title: Text(context.tr('privacy_enable')),
                              value: _allowThirdPartyRead,
                              onChanged: (v) => setState(() => _allowThirdPartyRead = v),
                            ),
                            Align(
                              alignment: Alignment.centerLeft,
                              child: Text(context.tr('privacy_scopes'), style: Theme.of(context).textTheme.labelMedium),
                            ),
                            const SizedBox(height: 6),
                            Align(
                              alignment: Alignment.centerLeft,
                              child: Wrap(
                                spacing: 6,
                                runSpacing: 6,
                                children: kThirdPartyScopes.map((sc) {
                                  final selected = _privacyScopes.contains(sc);
                                  return FilterChip(
                                    label: Text(context.tr('dev_scope_$sc'), style: const TextStyle(fontSize: 12)),
                                    selected: selected,
                                    onSelected: (v) {
                                      setState(() {
                                        if (v) {
                                          _privacyScopes.add(sc);
                                        } else {
                                          _privacyScopes.remove(sc);
                                        }
                                      });
                                    },
                                  );
                                }).toList(),
                              ),
                            ),
                          ],
                        ),
                      ],
                      ExpansionTile(
                        initiallyExpanded: false,
                        shape: const Border(),
                        collapsedShape: const Border(),
                        leading: const Icon(Icons.developer_board_outlined, size: 20),
                        tilePadding: const EdgeInsets.symmetric(horizontal: 16),
                        title: Text(context.tr('dev_title'), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700)),
                        children: [
                          if (_devApps.any((a) => a['status'] == 'pending' || a['status'] == 'approved'))
                            Container(
                              width: double.infinity,
                              padding: const EdgeInsets.all(12),
                              decoration: BoxDecoration(
                                color: cs.secondaryContainer.withValues(alpha: 0.55),
                                borderRadius: BorderRadius.circular(14),
                              ),
                              child: Row(
                                children: [
                                  Icon(Icons.verified_outlined, size: 18, color: cs.onSecondaryContainer),
                                  const SizedBox(width: 8),
                                  Expanded(
                                    child: Text(
                                      context.tr('dev_one_app_limit'),
                                      style: TextStyle(fontSize: 13, color: cs.onSecondaryContainer),
                                    ),
                                  ),
                                ],
                              ),
                            )
                          else ...[
                            TextField(controller: _devAppNameCtrl, decoration: InputDecoration(labelText: context.tr('dev_app_name'))),
                            const SizedBox(height: 8),
                            TextField(controller: _devAppDescCtrl, decoration: InputDecoration(labelText: context.tr('dev_app_desc'))),
                            const SizedBox(height: 8),
                            TextField(controller: _devAppContactCtrl, decoration: InputDecoration(labelText: context.tr('dev_app_contact'))),
                            const SizedBox(height: 8),
                            Align(
                              alignment: Alignment.centerLeft,
                              child: Text(context.tr('dev_req_scopes'), style: Theme.of(context).textTheme.labelMedium),
                            ),
                            const SizedBox(height: 6),
                            Align(
                              alignment: Alignment.centerLeft,
                              child: Wrap(
                                spacing: 6,
                                runSpacing: 6,
                                children: kThirdPartyScopes.map((sc) {
                                  return FilterChip(
                                    label: Text(context.tr('dev_scope_$sc'), style: const TextStyle(fontSize: 12)),
                                    selected: _devReqScopes.contains(sc),
                                    onSelected: (v) {
                                      setState(() {
                                        if (v) {
                                          _devReqScopes.add(sc);
                                        } else {
                                          _devReqScopes.remove(sc);
                                        }
                                      });
                                    },
                                  );
                                }).toList(),
                              ),
                            ),
                            const SizedBox(height: 10),
                            SizedBox(
                              width: double.infinity,
                              child: FilledButton(
                                onPressed: _busy ? null : _submitDeveloperApp,
                                child: Text(context.tr('dev_apply_btn')),
                              ),
                            ),
                          ],
                          const Divider(height: 24),
                          Align(
                            alignment: Alignment.centerLeft,
                            child: Text(context.trFmt('dev_apps_list', {'n': _devApps.length}), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700)),
                          ),
                          const SizedBox(height: 8),
                          if (_devApps.isEmpty)
                            EmptyStateBox(message: context.tr('dev_no_apps'), icon: Icons.apps_outlined)
                          else
                            ExpressiveListGroup(
                              itemColor: cs.surfaceContainer,
                              children: _devApps.map((app) {
                                final id = (app['id'] as num?)?.toInt() ?? 0;
                                final name = (app['app_name'] ?? 'App #$id').toString();
                                final status = (app['status'] ?? 'pending').toString();
                                final note = (app['review_note'] ?? '').toString();
                                final rateLimit = (app['rate_limit_per_min'] as num?)?.toInt() ?? 60;
                                return Padding(
                                  padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                                  child: Column(
                                    crossAxisAlignment: CrossAxisAlignment.start,
                                    children: [
                                      Row(
                                        children: [
                                          Expanded(
                                            child: Text(name, style: const TextStyle(fontWeight: FontWeight.w600)),
                                          ),
                                          const SizedBox(width: 8),
                                          InlineBadge(
                                            label: status,
                                            backgroundColor: status == 'approved' ? cs.primaryContainer : cs.surfaceContainerHigh,
                                            foregroundColor: status == 'approved' ? cs.onPrimaryContainer : cs.onSurfaceVariant,
                                          ),
                                        ],
                                      ),
                                      const SizedBox(height: 4),
                                      Text(
                                        '${app['requested_scopes'] ?? ''} · ${context.trFmt('dev_rate_limit', {'n': rateLimit})}'
                                        '${note.isNotEmpty ? ' · $note' : ''}',
                                        style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                      ),
                                      if (status == 'approved') ...[
                                        const SizedBox(height: 8),
                                        FilledButton.tonal(
                                          onPressed: () => _createDeveloperKeyDialog(id, name),
                                          child: Text(context.tr('dev_create_key')),
                                        ),
                                      ],
                                    ],
                                  ),
                                );
                              }).toList(),
                            ),
                          if (activeKeys.isNotEmpty) ...[
                            const Divider(height: 20),
                            Align(
                              alignment: Alignment.centerLeft,
                              child: Text(context.trFmt('dev_keys_list', {'n': activeKeys.length}), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700)),
                            ),
                            const SizedBox(height: 8),
                            ExpressiveListGroup(
                              itemColor: cs.surfaceContainer,
                              children: activeKeys.map((k) {
                                final kid = (k['key_id'] as num?)?.toInt() ?? 0;
                                return Padding(
                                  padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                                  child: Row(
                                    children: [
                                      Expanded(
                                        child: Column(
                                          crossAxisAlignment: CrossAxisAlignment.start,
                                          children: [
                                            Text('${k['name'] ?? 'Key #$kid'} (${k['key_prefix'] ?? ''}...)',
                                                style: const TextStyle(fontWeight: FontWeight.w600)),
                                            const SizedBox(height: 2),
                                            Text(
                                              '${k['scopes'] ?? ''} · req=${k['request_count'] ?? 0}',
                                              style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                            ),
                                          ],
                                        ),
                                      ),
                                      const SizedBox(width: 8),
                                      OutlinedButton(
                                        style: OutlinedButton.styleFrom(
                                          foregroundColor: cs.error,
                                          side: BorderSide(color: cs.error.withValues(alpha: 0.5)),
                                        ),
                                        onPressed: () async {
                                          final revokedMsg = context.tr('dev_revoked');
                                          final failMsg = context.tr('common_op_failed');
                                          final res = await widget.api.revokeDeveloperKey(kid);
                                          if (!mounted) return;
                                          _snack(res['ok'] == true ? revokedMsg : failMsg);
                                          await _loadDeveloperStatus();
                                        },
                                        child: Text(context.tr('dev_revoke')),
                                      ),
                                    ],
                                  ),
                                );
                              }).toList(),
                            ),
                          ],
                        ],
                      ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  if (activeId != null) ...[
                    ExpressiveListGroup(
                      children: [
                        ListTile(
                          leading: const Icon(Icons.download, size: 20),
                          title: Text(context.tr('portal_export_json')),
                          trailing: const Icon(Icons.chevron_right, size: 20),
                          onTap: () async {
                            final okMsg = context.tr('portal_export_started_json');
                            final failMsg = context.tr('common_export_failed');
                            final ok = await widget.api.downloadMyExport(format: 'json');
                            if (!mounted) return;
                            _snack(ok ? okMsg : failMsg);
                          },
                        ),
                        ListTile(
                          leading: const Icon(Icons.folder_zip_outlined, size: 20),
                          title: Text(context.tr('portal_export_zip')),
                          trailing: const Icon(Icons.chevron_right, size: 20),
                          onTap: () async {
                            final okMsg = context.tr('portal_export_started_zip');
                            final failMsg = context.tr('common_export_failed');
                            final ok = await widget.api.downloadMyExport(format: 'zip');
                            if (!mounted) return;
                            _snack(ok ? okMsg : failMsg);
                          },
                        ),
                      ],
                    ),
                    const SizedBox(height: 16),
                  ],
                  ExpressiveListGroup(
                    children: [
                      if (widget.api.emailVerificationEnabled)
                        ListTile(
                          leading: const Icon(Icons.mark_email_read_outlined, size: 20),
                          title: Text(context.tr('portal_email_section')),
                          subtitle: Text(
                            widget.api.webUserEmailVerified &&
                                    widget.api.webUserEmail.isNotEmpty
                                ? context.trFmt('portal_email_bound', {'email': widget.api.webUserEmail})
                                : context.tr('portal_email_unbound'),
                          ),
                          trailing: TextButton(
                            onPressed: _bindEmailDialog,
                            child: Text(
                              widget.api.webUserEmailVerified
                                  ? context.tr('portal_email_change_btn')
                                  : context.tr('portal_email_bind_btn'),
                            ),
                          ),
                        ),
                      if (PasskeyHelper.isSupported)
                        ListTile(
                          leading: const Icon(Icons.fingerprint, size: 20),
                          title: Text(context.tr('portal_passkey_section')),
                          subtitle: Text(
                            _passkeys.isEmpty
                                ? context.tr('portal_passkey_empty')
                                : context.trFmt('portal_passkey_count', {'n': _passkeys.length}),
                          ),
                          trailing: const Icon(Icons.chevron_right, size: 20),
                          onTap: _openPasskeySheet,
                        ),
                      ListTile(
                        leading: const Icon(Icons.lock_reset, size: 20),
                        title: Text(context.tr('portal_change_pw')),
                        trailing: const Icon(Icons.chevron_right, size: 20),
                        onTap: _changePasswordDialog,
                      ),
                      ListTile(
                        leading: Icon(Icons.logout, size: 20, color: cs.error),
                        title: Text(context.tr('portal_logout'), style: TextStyle(color: cs.error)),
                        onTap: () async {
                          final ok = await confirmLogoutDialog(context);
                          if (ok && context.mounted) {
                            widget.api.logout();
                            Navigator.of(context).pop(true);
                          }
                        },
                      ),
                    ],
                  ),
                ],
              ),
            ),
    );
  }
}
