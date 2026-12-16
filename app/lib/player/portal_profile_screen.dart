import 'dart:async';
import 'dart:convert';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/passkey_helper.dart';
import '../services/player_api.dart';
import '../ui/app_widgets.dart';
import '../widgets/game_asset_image.dart';
import '../widgets/turnstile_widget.dart';
import 'portal_account_settings_page.dart';
import 'portal_box_screen.dart';
import 'portal_friends_screen.dart';

const List<String> kThirdPartyScopes = ['profile', 'scores', 'box', 'gacha'];

const Map<int, String> kPortalDiffNames = {
  1: 'Normal',
  2: 'Hard',
  3: 'Extra',
  4: 'Stella',
  5: 'Olivier',
};

Future<bool> showPortalAuthModal(BuildContext context, PlayerApi api) async {
  final messenger = ScaffoldMessenger.maybeOf(context);
  final okMsgLogin = context.tr('portal_auth_ok_login');
  final okMsgReg = context.tr('portal_auth_ok_reg');
  var didRegister = false;
  final isWide = MediaQuery.sizeOf(context).width >= kMobileBreakpoint;
  final theme = Theme.of(context);
  final sheetBg = theme.colorScheme.surfaceContainerLow;

  final bool? ok;
  if (isWide) {
    ok = await showDialog<bool>(
      context: context,
      builder: (ctx) {
        final cs = Theme.of(ctx).colorScheme;
        final screenSize = MediaQuery.sizeOf(ctx);
        return Dialog(
          backgroundColor: cs.surfaceContainerHigh,
          surfaceTintColor: Colors.transparent,
          elevation: 0,
          insetPadding: const EdgeInsets.symmetric(horizontal: 20, vertical: 20),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(28),
          ),
          clipBehavior: Clip.antiAlias,
          child: ConstrainedBox(
            constraints: BoxConstraints(
              maxWidth: 420,
              maxHeight: screenSize.height * 0.90,
            ),
            child: _PortalAuthModalBody(
              api: api,
              onClose: () => Navigator.of(ctx).pop(),
              onSuccess: (isReg) {
                didRegister = isReg;
                Navigator.of(ctx).pop(true);
              },
            ),
          ),
        );
      },
    );
  } else {
    ok = await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      showDragHandle: true,
      backgroundColor: sheetBg,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(28)),
      ),
      clipBehavior: Clip.antiAlias,
      builder: (ctx) => Padding(
        padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(ctx).bottom),
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxHeight: MediaQuery.sizeOf(ctx).height * 0.92,
          ),
          child: _PortalAuthModalBody(
            api: api,
            onClose: () => Navigator.of(ctx).pop(),
            onSuccess: (isReg) {
              didRegister = isReg;
              Navigator.of(ctx).pop(true);
            },
          ),
        ),
      ),
    );
  }

  if (ok == true) {
    messenger?.showSnackBar(
      SnackBar(content: Text(didRegister ? okMsgReg : okMsgLogin)),
    );
    return true;
  }
  return false;
}

enum _PortalAuthMode { login, emailLogin, register, resetPassword }

class _PortalAuthModalBody extends StatefulWidget {
  final PlayerApi api;
  final VoidCallback onClose;
  final void Function(bool isRegister) onSuccess;

  const _PortalAuthModalBody({
    required this.api,
    required this.onClose,
    required this.onSuccess,
  });

  @override
  State<_PortalAuthModalBody> createState() => _PortalAuthModalBodyState();
}

class _PortalAuthModalBodyState extends State<_PortalAuthModalBody> {
  _PortalAuthMode _mode = _PortalAuthMode.login;
  bool _busy = false;
  bool _sendingCode = false;
  bool _obscurePass = true;
  String? _errorMsg;
  String? _infoMsg;
  int _cooldown = 0;
  Timer? _cooldownTimer;
  String _turnstileToken = '';
  int _tsEpoch = 0;
  final _tsCtrl = TurnstileController();

  final _userCtrl = TextEditingController();
  final _passCtrl = TextEditingController();
  final _displayCtrl = TextEditingController();
  final _emailCtrl = TextEditingController();
  final _emailCodeCtrl = TextEditingController();

  @override
  void dispose() {
    _cooldownTimer?.cancel();
    _userCtrl.dispose();
    _passCtrl.dispose();
    _displayCtrl.dispose();
    _emailCtrl.dispose();
    _emailCodeCtrl.dispose();
    super.dispose();
  }

  void _startCooldown(int seconds) {
    _cooldownTimer?.cancel();
    setState(() => _cooldown = seconds > 0 ? seconds : 60);
    _cooldownTimer = Timer.periodic(const Duration(seconds: 1), (t) {
      if (!mounted) {
        t.cancel();
        return;
      }
      if (_cooldown <= 1) {
        t.cancel();
        setState(() => _cooldown = 0);
      } else {
        setState(() => _cooldown--);
      }
    });
  }

  void _resetTurnstile() {
    _turnstileToken = '';
    _tsEpoch++;
    _tsCtrl.reset();
  }

  void _switchMode(_PortalAuthMode next) {
    if (_mode == next) return;
    setState(() {
      _mode = next;
      _errorMsg = null;
      _infoMsg = null;
      _resetTurnstile();
    });
  }

  Future<void> _sendCode() async {
    final email = _emailCtrl.text.trim();
    if (!email.contains('@') || !email.contains('.')) {
      setState(() => _errorMsg = context.tr('portal_enter_email'));
      return;
    }
    if (widget.api.turnstileEnabled && _turnstileToken.isEmpty) {
      setState(() => _errorMsg = context.tr('portal_turnstile_required'));
      return;
    }
    setState(() {
      _sendingCode = true;
      _errorMsg = null;
      _infoMsg = null;
    });
    final purpose = _mode == _PortalAuthMode.resetPassword
        ? 'reset_password'
        : (_mode == _PortalAuthMode.emailLogin ? 'login' : 'register');
    final res = await widget.api.sendEmailCode(
      email: email,
      purpose: purpose,
      turnstileToken: widget.api.turnstileEnabled ? _turnstileToken : null,
    );
    if (!mounted) return;
    setState(() {
      _sendingCode = false;
      _resetTurnstile();
    });
    if (res['ok'] == true) {
      final cd = (res['cooldown_seconds'] as num?)?.toInt() ?? widget.api.emailResendCooldown;
      _startCooldown(cd);
      setState(() {
        _infoMsg = _mode == _PortalAuthMode.emailLogin
            ? context.trFmt('portal_login_code_sent', {'email': email})
            : context.trFmt('portal_code_sent', {'email': email});
      });
    } else {
      setState(() {
        _errorMsg = (res['error'] ?? context.tr('portal_auth_fail')).toString();
      });
    }
  }

  Future<void> _submit() async {
    if (_mode == _PortalAuthMode.emailLogin) {
      final email = _emailCtrl.text.trim();
      final code = _emailCodeCtrl.text.trim();
      if (!email.contains('@') || !email.contains('.')) {
        setState(() => _errorMsg = context.tr('portal_enter_email'));
        return;
      }
      if (code.isEmpty) {
        setState(() => _errorMsg = context.tr('portal_enter_email_code'));
        return;
      }
      setState(() {
        _busy = true;
        _errorMsg = null;
        _infoMsg = null;
      });
      final res = await widget.api.loginByEmail(email: email, emailCode: code);
      if (!mounted) return;
      setState(() => _busy = false);
      if (res['ok'] == true) {
        _emailCodeCtrl.clear();
        widget.onSuccess(false);
      } else {
        setState(() {
          _errorMsg = (res['error'] ?? context.tr('portal_auth_fail')).toString();
        });
      }
      return;
    }

    if (_mode == _PortalAuthMode.resetPassword) {
      final email = _emailCtrl.text.trim();
      final code = _emailCodeCtrl.text.trim();
      final newPw = _passCtrl.text;
      if (!email.contains('@') || !email.contains('.')) {
        setState(() => _errorMsg = context.tr('portal_enter_email'));
        return;
      }
      if (code.isEmpty) {
        setState(() => _errorMsg = context.tr('portal_enter_email_code'));
        return;
      }
      if (newPw.length < 4) {
        setState(() => _errorMsg = context.tr('portal_enter_user_pass'));
        return;
      }
      setState(() {
        _busy = true;
        _errorMsg = null;
        _infoMsg = null;
      });
      final res = await widget.api.resetPasswordByEmail(
        email: email,
        emailCode: code,
        newPassword: newPw,
      );
      if (!mounted) return;
      setState(() => _busy = false);
      if (res['ok'] == true) {
        _passCtrl.clear();
        _emailCodeCtrl.clear();
        setState(() {
          _mode = _PortalAuthMode.login;
          _infoMsg = context.tr('portal_reset_pw_ok');
          _resetTurnstile();
        });
      } else {
        setState(() {
          _errorMsg = (res['error'] ?? context.tr('portal_auth_fail')).toString();
        });
      }
      return;
    }

    final isReg = _mode == _PortalAuthMode.register;
    final u = _userCtrl.text.trim();
    final p = _passCtrl.text;
    if (u.isEmpty || p.isEmpty) {
      setState(() => _errorMsg = context.tr('portal_enter_user_pass'));
      return;
    }
    if (isReg && widget.api.emailRequireOnRegister) {
      final email = _emailCtrl.text.trim();
      final code = _emailCodeCtrl.text.trim();
      if (!email.contains('@') || !email.contains('.')) {
        setState(() => _errorMsg = context.tr('portal_enter_email'));
        return;
      }
      if (code.isEmpty) {
        setState(() => _errorMsg = context.tr('portal_enter_email_code'));
        return;
      }
    }
    if (widget.api.turnstileEnabled && _turnstileToken.isEmpty) {
      setState(() => _errorMsg = context.tr('portal_turnstile_required'));
      return;
    }
    if (isReg) {
      final blocked = await widget.api.validateSensitiveInputs([
        u,
        _displayCtrl.text.trim(),
      ]);
      if (!mounted) return;
      if (blocked != null) {
        setState(() => _errorMsg = context.tr('sw_blocked_error'));
        return;
      }
    }
    setState(() {
      _busy = true;
      _errorMsg = null;
      _infoMsg = null;
    });
    final res = isReg
        ? await widget.api.register(
            username: u,
            password: p,
            displayName: _displayCtrl.text.trim(),
            email: widget.api.emailRequireOnRegister ? _emailCtrl.text.trim() : null,
            emailCode: widget.api.emailRequireOnRegister ? _emailCodeCtrl.text.trim() : null,
            turnstileToken: widget.api.turnstileEnabled ? _turnstileToken : null,
          )
        : await widget.api.login(
            username: u,
            password: p,
            turnstileToken: widget.api.turnstileEnabled ? _turnstileToken : null,
          );
    if (!mounted) return;
    setState(() {
      _busy = false;
      _resetTurnstile();
    });
    if (res['ok'] == true) {
      _passCtrl.clear();
      widget.onSuccess(isReg);
    } else {
      setState(() {
        _errorMsg = (res['error'] ?? context.tr('portal_auth_fail')).toString();
      });
    }
  }

  Future<void> _submitPasskey() async {
    setState(() {
      _busy = true;
      _errorMsg = null;
      _infoMsg = null;
    });
    final hint = _userCtrl.text.trim();
    final res = await widget.api.passkeyLogin(
      username: hint.isNotEmpty ? hint : null,
    );
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      _passCtrl.clear();
      widget.onSuccess(false);
    } else {
      setState(() {
        _errorMsg = (res['error'] ?? context.tr('portal_auth_fail')).toString();
      });
    }
  }

  String _resolveLogoUrl() {
    final raw = (widget.api.portalConfig['site_logo_url'] ?? '').toString().trim();
    if (raw.isEmpty) return '';
    if (raw.startsWith('http://') || raw.startsWith('https://')) return raw;
    if (raw.startsWith('/')) return '${widget.api.baseUrl}$raw';
    return '${widget.api.baseUrl}/$raw';
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final allowReg = widget.api.portalConfig['allow_web_registration'] != false;
    final emailEnabled = widget.api.emailVerificationEnabled;
    final requireEmailReg = widget.api.emailRequireOnRegister;
    final turnstileOn = widget.api.turnstileEnabled;
    final isReg = _mode == _PortalAuthMode.register;
    final isReset = _mode == _PortalAuthMode.resetPassword;
    final isEmailLogin = _mode == _PortalAuthMode.emailLogin;
    final tsAction = (isReset || isEmailLogin || (isReg && requireEmailReg && _cooldown == 0))
        ? 'send_email_code'
        : (isReg ? 'register' : 'login');

    final headerTitle = isReset
        ? context.tr('portal_reset_pw_btn')
        : (isEmailLogin
            ? context.tr('portal_login_email_mode')
            : (isReg ? context.tr('portal_register_btn') : context.tr('portal_login_btn')));
    final logoUrl = _resolveLogoUrl();

    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(24, 20, 14, 12),
          child: Row(
            children: [
              if (logoUrl.isNotEmpty) ...[
                Container(
                  width: 36,
                  height: 36,
                  decoration: BoxDecoration(
                    color: cs.surfaceContainerLowest,
                    borderRadius: BorderRadius.circular(12),
                  ),
                  clipBehavior: Clip.antiAlias,
                  child: Image.network(
                    logoUrl,
                    fit: BoxFit.cover,
                    errorBuilder: (_, _, _) => const SizedBox.shrink(),
                  ),
                ),
                const SizedBox(width: 12),
              ],
              Expanded(
                child: Text(
                  headerTitle,
                  style: tt.headlineSmall?.copyWith(
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.4,
                  ),
                ),
              ),
              IconButton(
                onPressed: widget.onClose,
                icon: const Icon(Icons.close),
              ),
            ],
          ),
        ),
        Flexible(
          child: SingleChildScrollView(
            padding: const EdgeInsets.fromLTRB(24, 4, 24, 24),
            child: AnimatedSize(
              duration: const Duration(milliseconds: 220),
              curve: Curves.easeOutCubic,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (allowReg && !isReset) ...[
                    _M3eConnectedToggle(
                      leftLabel: context.tr('portal_login_btn'),
                      leftIcon: Icons.login,
                      rightLabel: context.tr('portal_register_btn'),
                      rightIcon: Icons.person_add_outlined,
                      rightSelected: isReg,
                      onSelectLeft: () => _switchMode(_PortalAuthMode.login),
                      onSelectRight: () => _switchMode(_PortalAuthMode.register),
                    ),
                    const SizedBox(height: 16),
                  ],
                  if (!isReset && !isEmailLogin) ...[
                    TextField(
                      controller: _userCtrl,
                      autofocus: true,
                      textInputAction: TextInputAction.next,
                      decoration: InputDecoration(
                        labelText: (!isReg && emailEnabled)
                            ? context.tr('portal_username_or_email')
                            : context.tr('portal_web_username'),
                        prefixIcon: const Icon(Icons.person_outline, size: 20),
                      ),
                    ),
                    const SizedBox(height: 12),
                  ],
                  if (isReg) ...[
                    TextField(
                      controller: _displayCtrl,
                      textInputAction: TextInputAction.next,
                      decoration: InputDecoration(
                        labelText: context.tr('portal_display_name'),
                        prefixIcon: const Icon(Icons.badge_outlined, size: 20),
                      ),
                    ),
                    const SizedBox(height: 12),
                  ],
                  if (isReset || isEmailLogin || (isReg && requireEmailReg)) ...[
                    TextField(
                      controller: _emailCtrl,
                      keyboardType: TextInputType.emailAddress,
                      textInputAction: TextInputAction.next,
                      decoration: InputDecoration(
                        labelText: context.tr('portal_email'),
                        prefixIcon: const Icon(Icons.mail_outline, size: 20),
                      ),
                    ),
                    const SizedBox(height: 12),
                    Row(
                      crossAxisAlignment: CrossAxisAlignment.center,
                      children: [
                        Expanded(
                          child: TextField(
                            controller: _emailCodeCtrl,
                            keyboardType: TextInputType.number,
                            textInputAction: isEmailLogin ? TextInputAction.done : TextInputAction.next,
                            onSubmitted: isEmailLogin ? (_) => _busy ? null : _submit() : null,
                            decoration: InputDecoration(
                              labelText: context.tr('portal_email_code'),
                              prefixIcon: const Icon(Icons.key_outlined, size: 20),
                            ),
                          ),
                        ),
                        const SizedBox(width: 8),
                        SizedBox(
                          height: 48,
                          child: FilledButton.tonal(
                            onPressed: (_sendingCode || _cooldown > 0) ? null : _sendCode,
                            child: _sendingCode
                                ? const SizedBox(
                                    width: 16,
                                    height: 16,
                                    child: CircularProgressIndicator(strokeWidth: 2),
                                  )
                                : Text(
                                    _cooldown > 0
                                        ? context.trFmt('portal_resend_wait', {'s': _cooldown})
                                        : context.tr('portal_send_code'),
                                  ),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                  ],
                  if (!isEmailLogin) ...[
                    TextField(
                      controller: _passCtrl,
                      obscureText: _obscurePass,
                      decoration: InputDecoration(
                        labelText: isReset ? context.tr('portal_new_pw') : context.tr('portal_password'),
                        prefixIcon: const Icon(Icons.lock_outline, size: 20),
                        suffixIcon: IconButton(
                          icon: Icon(
                            _obscurePass ? Icons.visibility_outlined : Icons.visibility_off_outlined,
                            size: 20,
                          ),
                          onPressed: () => setState(() => _obscurePass = !_obscurePass),
                        ),
                      ),
                      onSubmitted: (_) => _busy ? null : _submit(),
                    ),
                  ],
                  if (turnstileOn) ...[
                    const SizedBox(height: 14),
                    Container(
                      decoration: BoxDecoration(
                        color: cs.surfaceContainerLow,
                        borderRadius: BorderRadius.circular(20),
                      ),
                      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
                      child: TurnstileWidget(
                        key: ValueKey('ts-${_mode.name}-$tsAction-$_tsEpoch'),
                        siteKey: widget.api.turnstileSiteKey,
                        action: tsAction,
                        controller: _tsCtrl,
                        onToken: (tok) => setState(() => _turnstileToken = tok),
                        onExpired: () => setState(() => _turnstileToken = ''),
                      ),
                    ),
                  ],
                  if (_infoMsg != null) ...[
                    const SizedBox(height: 12),
                    Container(
                      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                      decoration: BoxDecoration(
                        color: cs.primaryContainer,
                        borderRadius: BorderRadius.circular(16),
                      ),
                      child: Row(
                        children: [
                          Icon(Icons.check_circle_outline, size: 18, color: cs.onPrimaryContainer),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(
                              _infoMsg!,
                              style: tt.bodySmall?.copyWith(
                                color: cs.onPrimaryContainer,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                  if (_errorMsg != null) ...[
                    const SizedBox(height: 12),
                    Container(
                      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                      decoration: BoxDecoration(
                        color: cs.errorContainer,
                        borderRadius: BorderRadius.circular(16),
                      ),
                      child: Row(
                        children: [
                          Icon(Icons.error_outline, size: 18, color: cs.onErrorContainer),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(
                              _errorMsg!,
                              style: tt.bodySmall?.copyWith(
                                color: cs.onErrorContainer,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                  const SizedBox(height: 18),
                  FilledButton(
                    onPressed: _busy ? null : _submit,
                    style: const ButtonStyle(
                      minimumSize: WidgetStatePropertyAll(Size.fromHeight(50)),
                    ),
                    child: _busy
                        ? Row(
                            mainAxisAlignment: MainAxisAlignment.center,
                            children: [
                              SizedBox(
                                width: 18,
                                height: 18,
                                child: CircularProgressIndicator(
                                  strokeWidth: 2,
                                  color: cs.onPrimary,
                                ),
                              ),
                              const SizedBox(width: 10),
                              Text(context.tr('common_processing')),
                            ],
                          )
                        : Text(isReset
                            ? context.tr('portal_reset_pw_btn')
                            : (isReg
                                ? context.tr('portal_register_submit')
                                : context.tr('portal_login_btn'))),
                  ),
                  if (!isReg && !isReset && PasskeyHelper.isSupported) ...[
                    const SizedBox(height: 10),
                    OutlinedButton.icon(
                      onPressed: _busy ? null : _submitPasskey,
                      style: const ButtonStyle(
                        minimumSize: WidgetStatePropertyAll(Size.fromHeight(48)),
                      ),
                      icon: const Icon(Icons.fingerprint, size: 20),
                      label: Text(context.tr('portal_passkey_login')),
                    ),
                  ],
                  if (emailEnabled && !isReg) ...[
                    const SizedBox(height: 10),
                    Row(
                      mainAxisAlignment: MainAxisAlignment.spaceBetween,
                      children: [
                        TextButton.icon(
                          onPressed: () => _switchMode(
                            (isEmailLogin || isReset)
                                ? _PortalAuthMode.login
                                : _PortalAuthMode.emailLogin,
                          ),
                          icon: Icon(
                            (isEmailLogin || isReset)
                                ? Icons.password
                                : Icons.mark_email_read_outlined,
                            size: 16,
                          ),
                          label: Text(
                            (isEmailLogin || isReset)
                                ? context.tr('portal_login_pw_mode')
                                : context.tr('portal_login_email_mode'),
                          ),
                        ),
                        if (!isReset)
                          TextButton.icon(
                            onPressed: () => _switchMode(_PortalAuthMode.resetPassword),
                            icon: const Icon(Icons.lock_reset, size: 16),
                            label: Text(context.tr('portal_forgot_pw')),
                          ),
                      ],
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ],
    );
  }
}

class _M3eConnectedToggle extends StatelessWidget {
  final String leftLabel;
  final IconData leftIcon;
  final String rightLabel;
  final IconData rightIcon;
  final bool rightSelected;
  final VoidCallback onSelectLeft;
  final VoidCallback onSelectRight;

  const _M3eConnectedToggle({
    required this.leftLabel,
    required this.leftIcon,
    required this.rightLabel,
    required this.rightIcon,
    required this.rightSelected,
    required this.onSelectLeft,
    required this.onSelectRight,
  });

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;

    Widget buildSegment({
      required String label,
      required IconData icon,
      required bool selected,
      required bool isLeft,
      required VoidCallback onTap,
    }) {
      final radius = selected
          ? BorderRadius.circular(24)
          : BorderRadius.horizontal(
              left: Radius.circular(isLeft ? 24 : 8),
              right: Radius.circular(isLeft ? 8 : 24),
            );
      final bg = selected ? cs.secondaryContainer : cs.surfaceContainerLow;
      final fg = selected ? cs.onSecondaryContainer : cs.onSurfaceVariant;

      return Expanded(
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 220),
          curve: Curves.easeOutCubic,
          decoration: BoxDecoration(
            color: bg,
            borderRadius: radius,
          ),
          clipBehavior: Clip.antiAlias,
          child: Material(
            color: Colors.transparent,
            child: InkWell(
              onTap: onTap,
              borderRadius: radius,
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 11, horizontal: 12),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Icon(icon, size: 17, color: fg),
                    const SizedBox(width: 6),
                    Text(
                      label,
                      style: tt.labelLarge?.copyWith(
                        fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                        color: fg,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      );
    }

    return Row(
      children: [
        buildSegment(
          label: leftLabel,
          icon: leftIcon,
          selected: !rightSelected,
          isLeft: true,
          onTap: onSelectLeft,
        ),
        const SizedBox(width: 3),
        buildSegment(
          label: rightLabel,
          icon: rightIcon,
          selected: rightSelected,
          isLeft: false,
          onTap: onSelectRight,
        ),
      ],
    );
  }
}

class PortalProfileScreen extends StatefulWidget {
  final PlayerApi api;
  final VoidCallback? onOpenAdmin;
  const PortalProfileScreen({
    super.key,
    required this.api,
    this.onOpenAdmin,
  });

  @override
  State<PortalProfileScreen> createState() => _PortalProfileScreenState();
}

class _PortalProfileScreenState extends State<PortalProfileScreen>
    with SingleTickerProviderStateMixin {
  late final TabController _tabCtrl;

  // Takeover binding controllers
  final _linkCodeCtrl = TextEditingController();
  final _linkPassCtrl = TextEditingController();

  Map<String, dynamic>? _summary;
  List<Map<String, dynamic>> _scores = [];
  int? _diffFilter;
  bool _busy = false;
  bool _loadingGame = false;
  int? _loadedGameUserId;

  @override
  void initState() {
    super.initState();
    _tabCtrl = TabController(length: 6, vsync: this);
    widget.api.addListener(_onApiChanged);
    _loadGameDataIfReady();
  }

  @override
  void dispose() {
    _tabCtrl.dispose();
    widget.api.removeListener(_onApiChanged);
    _linkCodeCtrl.dispose();
    _linkPassCtrl.dispose();
    super.dispose();
  }

  void _onApiChanged() {
    if (!mounted) return;
    final aid = widget.api.activeGameUserId;
    if (aid != _loadedGameUserId) {
      _loadGameDataIfReady();
    } else {
      setState(() {});
    }
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _loadGameDataIfReady() async {
    final aid = widget.api.activeGameUserId;
    _loadedGameUserId = aid;
    if (!widget.api.isLoggedIn || aid == null) {
      setState(() {
        _summary = null;
        _scores = [];
      });
      return;
    }
    setState(() => _loadingGame = true);
    final sum = await widget.api.fetchMySummary();
    final sc = await widget.api.fetchMyScores(difficulty: _diffFilter);
    if (!mounted) return;
    setState(() {
      _summary = sum['ok'] == true ? sum : null;
      _scores = (sc['scores'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
      _loadingGame = false;
    });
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

  Future<void> _createGameAccountDialog() async {
    final nameCtrl = TextEditingController();
    final ok = await showResponsiveSheet<bool>(
      context: context,
      title: context.tr('portal_create_account_title'),
      builder: (ctx) => TextField(
        controller: nameCtrl,
        decoration: InputDecoration(labelText: ctx.tr('portal_create_account_name')),
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(false), child: Text(context.tr('common_cancel'))),
        FilledButton(onPressed: () => Navigator.of(context).pop(true), child: Text(context.tr('common_create'))),
      ],
    );
    final actorName = nameCtrl.text.trim();
    nameCtrl.dispose();
    if (ok != true) return;
    if (actorName.isNotEmpty) {
      final blocked = await widget.api.validateSensitiveInputs([actorName]);
      if (!mounted) return;
      if (blocked != null) {
        _snack(context.tr('sw_blocked_error'));
        return;
      }
    }
    setState(() => _busy = true);
    final res = await widget.api.createBoundGameAccount(name: actorName.isEmpty ? null : actorName);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      final gid = res['game_user_id'] ?? res['binding']?['game_user_id'] ?? '';
      final code = (res['linkage_code'] ?? '').toString();
      final totp = (res['totp_code'] ?? '').toString();
      _snack(context.trFmt('portal_create_account_ok', {'uid': gid}));
      await _loadGameDataIfReady();
      if (!mounted) return;
      if (code.isNotEmpty || totp.isNotEmpty) {
        await showDialog<void>(
          context: context,
          builder: (ctx) => AlertDialog(
            title: Text(ctx.tr('portal_create_account_ok').replaceAll('{uid}', '$gid')),
            content: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (code.isNotEmpty) ...[
                  Text(ctx.tr('portal_totp_linkage_code'), style: Theme.of(ctx).textTheme.labelMedium),
                  SelectableText(code, style: const TextStyle(fontFamily: 'monospace', fontSize: 18, fontWeight: FontWeight.w700)),
                  const SizedBox(height: 10),
                ],
                if (totp.isNotEmpty) ...[
                  Text(ctx.tr('portal_totp_dynamic_pw'), style: Theme.of(ctx).textTheme.labelMedium),
                  SelectableText(
                    _formatTotpSpaced(totp),
                    style: const TextStyle(fontFamily: 'monospace', fontSize: 24, fontWeight: FontWeight.w800),
                  ),
                ],
              ],
            ),
            actions: [
              if (code.isNotEmpty)
                TextButton(
                  onPressed: () async {
                    final copiedMsg = ctx.tr('common_copied');
                    final failMsg = ctx.tr('common_op_failed');
                    final ok = await copyTextToClipboard(code);
                    if (!mounted) return;
                    _snack(ok ? copiedMsg : failMsg);
                  },
                  child: Text(ctx.tr('portal_totp_linkage_code')),
                ),
              if (totp.isNotEmpty)
                TextButton(
                  onPressed: () async {
                    final copiedMsg = ctx.tr('common_copied');
                    final failMsg = ctx.tr('common_op_failed');
                    final ok = await copyTextToClipboard(totp);
                    if (!mounted) return;
                    _snack(ok ? copiedMsg : failMsg);
                  },
                  child: Text(ctx.tr('portal_totp_dynamic_pw')),
                ),
              FilledButton(onPressed: () => Navigator.of(ctx).pop(), child: Text(ctx.tr('common_close'))),
            ],
          ),
        );
      }
    } else {
      _snack((res['error'] ?? context.tr('common_op_failed')).toString());
    }
  }

  Future<void> _reloadScores() async {
    final sc = await widget.api.fetchMyScores(difficulty: _diffFilter);
    if (!mounted) return;
    setState(() {
      _scores = (sc['scores'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    });
  }

  Future<({String name, Map<String, dynamic> json})?> _pickAndParseSaveJson() async {
    final invalidMsg = context.tr('portal_import_invalid_json');
    final picked = await widget.api.pickSystemFile();
    if (picked == null || !mounted) return null;
    try {
      final decoded = jsonDecode(utf8.decode(picked.bytes));
      if (decoded is Map<String, dynamic> && decoded.isNotEmpty) {
        return (name: picked.name, json: decoded);
      }
    } catch (_) {}
    _snack(invalidMsg);
    return null;
  }

  Future<void> _importSaveToBoundAccount() async {
    final picked = await _pickAndParseSaveJson();
    if (picked == null || !mounted) return;
    setState(() => _busy = true);
    final res = await widget.api.importSaveToBoundAccount(picked.json);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      final gid = res['game_user_id'] ?? '';
      _snack(context.trFmt('portal_import_save_ok', {'uid': gid}));
      await _loadGameDataIfReady();
    } else {
      _snack((res['error'] ?? context.tr('common_op_failed')).toString());
    }
  }

  Future<void> _linkTakeover() async {
    final code = _linkCodeCtrl.text.trim();
    final pass = _linkPassCtrl.text;
    if (code.isEmpty || pass.isEmpty) {
      _snack(context.tr('portal_link_enter'));
      return;
    }
    setState(() => _busy = true);
    final res = await widget.api.linkGameAccount(linkageCode: code, password: pass);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      _linkCodeCtrl.clear();
      _linkPassCtrl.clear();
      _snack(context.tr('portal_link_ok'));
      await _loadGameDataIfReady();
    } else {
      _snack((res['error'] ?? context.tr('portal_link_fail')).toString());
    }
  }

  Future<void> _runSandbox(String action) async {
    setState(() => _busy = true);
    final res = await widget.api.runSandboxAction(action);
    if (!mounted) return;
    setState(() => _busy = false);
    _snack(res['ok'] == true ? (res['message'] ?? context.tr('common_done')).toString() : (res['error'] ?? context.tr('common_op_failed')).toString());
    if (res['ok'] == true) await _loadGameDataIfReady();
  }

  @override
  Widget build(BuildContext context) {
    final portal = widget.api.portalConfig;

    if (!widget.api.isLoggedIn) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 420),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                EmptyStateBox(
                  message: context.tr('portal_auth_login_title'),
                  icon: Icons.account_circle_outlined,
                ),
                const SizedBox(height: 16),
                FilledButton.tonalIcon(
                  onPressed: () => showPortalAuthModal(context, widget.api),
                  icon: const Icon(Icons.login_rounded, size: 18),
                  label: Text(context.tr('portal_login_register')),
                ),
              ],
            ),
          ),
        ),
      );
    }

    final webUser = widget.api.webUser ?? {};
    final bindings = widget.api.bindings;
    final activeId = widget.api.activeGameUserId;
    final cs = Theme.of(context).colorScheme;

    final allowUnlock = portal['allow_self_unlock_all_music'] == true;
    final allowGrant = portal['allow_self_grant_resources'] == true;
    final allowMax = portal['allow_self_max_enhance'] == true;
    final hasSandbox = allowUnlock || allowGrant || allowMax;

    final userObj = (_summary?['user'] as Map<String, dynamic>?) ?? {};
    final currency = (_summary?['currency'] as Map<String, dynamic>?) ?? {};
    final scoreStats = (_summary?['score_stats'] as Map<String, dynamic>?) ?? {};
    final profile = (_summary?['profile'] as Map<String, dynamic>?) ?? {};
    final uname = (webUser['username'] ?? 'W').toString();
    final avatarChar = uname.isNotEmpty ? uname.substring(0, 1).toUpperCase() : 'W';

    if (activeId == null) {
      return ResponsiveBody(
        children: [
          ExpressiveHeroCard(
            radius: 24,
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
            child: Row(
              children: [
                CircleAvatar(child: Text(avatarChar)),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        '${webUser['display_name'] ?? webUser['username'] ?? ''} (@${webUser['username'] ?? ''})',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                      ),
                      Text(
                        'Web UID #${webUser['web_user_id'] ?? ''}',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                      ),
                    ],
                  ),
                ),
                IconButton.filledTonal(
                  tooltip: context.tr('nav_settings'),
                  onPressed: () async {
                    await Navigator.of(context).push<void>(
                      MaterialPageRoute(
                        builder: (_) => PortalAccountSettingsPage(
                          api: widget.api,
                          onOpenAdmin: widget.onOpenAdmin,
                        ),
                      ),
                    );
                    if (mounted) await _loadGameDataIfReady();
                  },
                  icon: const Icon(Icons.settings_outlined, size: 20),
                ),
              ],
            ),
          ),
          if (bindings.isEmpty) ...[
            const SizedBox(height: 12),
            ExpressiveHeroCard(
              radius: 24,
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    context.tr('portal_onboard_title'),
                    style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                  ),
                  const SizedBox(height: 12),
                  Wrap(
                    spacing: 10,
                    runSpacing: 10,
                    children: [
                      FilledButton.icon(
                        onPressed: _busy ? null : _createGameAccountDialog,
                        icon: const Icon(Icons.person_add_alt_1, size: 18),
                        label: Text(context.tr('portal_create_account_btn')),
                      ),
                      OutlinedButton.icon(
                        onPressed: _busy ? null : _importSaveToBoundAccount,
                        icon: const Icon(Icons.upload_file, size: 18),
                        label: Text(context.tr('portal_import_save_btn')),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  Text(
                    context.tr('portal_bind_existing_title'),
                    style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600),
                  ),
                  const SizedBox(height: 8),
                  ResponsiveFormRow(
                    mobileColumns: 1,
                    children: [
                      TextField(
                        controller: _linkCodeCtrl,
                        decoration: InputDecoration(labelText: context.tr('portal_link_code')),
                      ),
                      TextField(
                        controller: _linkPassCtrl,
                        obscureText: true,
                        decoration: InputDecoration(labelText: context.tr('portal_link_pw')),
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  FilledButton.icon(
                    onPressed: _busy ? null : _linkTakeover,
                    icon: const Icon(Icons.link, size: 18),
                    label: Text(context.tr('portal_link_btn')),
                  ),
                ],
              ),
            ),
          ],
        ],
      );
    }

    final sumObj = (_summary?['summary'] as Map<String, dynamic>?) ?? {};
    final counts = (_summary?['counts'] as Map<String, dynamic>?) ??
        (sumObj['counts'] as Map<String, dynamic>?) ??
        {};
    final mt = (_summary?['master_totals'] as Map<String, dynamic>?) ?? {};
    final circle = _summary?['circle'] as Map<String, dynamic>?;
    final friends = (_summary?['friends'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    final topChars = (_summary?['top_characters'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    final parties = (_summary?['parties'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    final byDiff = (scoreStats['by_difficulty'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    final hashId = (userObj['hash_user_id'] ?? sumObj['hash_user_id'] ?? '').toString();
    final lastTs = (userObj['last_login_at'] as num?)?.toInt() ?? 0;
    String fmtTs(int ts) {
      if (ts <= 0) return '-';
      final dt = DateTime.fromMillisecondsSinceEpoch(ts * 1000).toLocal();
      String p2(int n) => n.toString().padLeft(2, '0');
      return '${dt.year}-${p2(dt.month)}-${p2(dt.day)} ${p2(dt.hour)}:${p2(dt.minute)}';
    }
    String ratioValue(dynamic owned, dynamic total) {
      final t = (total as num?)?.toInt() ?? 0;
      return t > 0 ? '${owned ?? 0}/$t' : '${owned ?? 0}';
    }

    final mainCharId = ((profile['main_character_master_id'] ?? userObj['main_character_master_id']) as num?)?.toInt() ?? 0;
    final playerDisplayName = '${profile['name'] ?? userObj['name'] ?? 'Actor'}';
    final webDisplayName = (webUser['display_name'] ?? '').toString().trim();

    final overviewTab = ResponsiveBody(
      children: [
        if (_summary != null)
          ExpressiveHeroCard(
            color: cs.primaryContainer.withValues(alpha: 0.28),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    mainCharId > 0
                        ? GameAssetImage.asset(
                            kind: 'character',
                            id: mainCharId,
                            baseUrl: widget.api.baseUrl,
                            thumbWidth: 128,
                            width: 52,
                            height: 52,
                            borderRadius: 14,
                            fallbackIcon: Icons.person,
                            caption: playerDisplayName,
                          )
                        : CircleAvatar(
                            radius: 26,
                            child: Text(avatarChar),
                          ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Wrap(
                            spacing: 6,
                            runSpacing: 4,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              Text(
                                playerDisplayName,
                                style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                              ),
                              InlineBadge(
                                label: webDisplayName.isNotEmpty && webDisplayName != uname
                                    ? '$webDisplayName (@$uname)'
                                    : '@$uname',
                                backgroundColor: cs.surface,
                                foregroundColor: cs.onSurface,
                              ),
                            ],
                          ),
                          const SizedBox(height: 2),
                          Text(
                            [
                              'Web UID #${webUser['web_user_id'] ?? ''}',
                              'UID $activeId',
                              if (lastTs > 0) '${context.tr('portal_last_login')}: ${fmtTs(lastTs)}',
                            ].join(' · '),
                            style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(width: 8),
                    IconButton.filledTonal(
                      tooltip: context.tr('nav_settings'),
                      onPressed: () async {
                        await Navigator.of(context).push<void>(
                          MaterialPageRoute(
                            builder: (_) => PortalAccountSettingsPage(
                              api: widget.api,
                              onOpenAdmin: widget.onOpenAdmin,
                            ),
                          ),
                        );
                        if (mounted) await _loadGameDataIfReady();
                      },
                      icon: const Icon(Icons.settings_outlined, size: 20),
                    ),
                  ],
                ),
                if (hashId.isNotEmpty || (circle != null && (circle['name'] ?? '').toString().isNotEmpty)) ...[
                  const SizedBox(height: 10),
                  Wrap(
                    spacing: 8,
                    runSpacing: 6,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      if (hashId.isNotEmpty)
                        ActionChip(
                          avatar: const Icon(Icons.copy, size: 14),
                          label: Text('${context.tr('portal_hash_id')}: $hashId', style: const TextStyle(fontSize: 12)),
                          onPressed: () async {
                            final copiedMsg = context.tr('common_copied');
                            final failMsg = context.tr('common_op_failed');
                            final ok = await copyTextToClipboard(hashId);
                            if (!mounted) return;
                            _snack(ok ? copiedMsg : failMsg);
                          },
                        ),
                      if (circle != null && (circle['name'] ?? '').toString().isNotEmpty)
                        InlineBadge(
                          icon: Icons.groups_outlined,
                          label: context.trFmt('portal_circle_name', {'name': circle['name']}),
                          backgroundColor: cs.secondaryContainer,
                          foregroundColor: cs.onSecondaryContainer,
                        ),
                    ],
                  ),
                ],
                const SizedBox(height: 12),
                MetricGrid(
                  mobileColumns: 2,
                  wideColumns: 3,
                  items: [
                    MetricItem(
                      label: '${userObj['platform'] ?? 'Android'} · Rank',
                      value: 'Lv.${userObj['player_rank'] ?? profile['rank'] ?? 1}/${userObj['player_rank_limit'] ?? 50}',
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: 'Rate',
                      value: '${profile['player_rate'] ?? userObj['player_rate'] ?? 0}',
                      containerColor: cs.primaryContainer,
                      contentColor: cs.onPrimaryContainer,
                    ),
                    MetricItem(
                      label: context.trFmt('portal_league_class', {'n': ''}).trim(),
                      value: '${profile['league_class'] ?? userObj['league_class'] ?? 0}',
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('thing_type_13'),
                      value: '${(currency['free_jewel'] ?? 0) + (currency['paid_jewel'] ?? 0)}',
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('thing_type_12'),
                      value: '${currency['coin'] ?? 0}',
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('ud_stamina'),
                      value: '${userObj['current_stamina'] ?? 0}',
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: 'AP / FC / Clear',
                      value: '${scoreStats['ap_count'] ?? 0} / ${scoreStats['fc_count'] ?? 0} / ${scoreStats['clear_count'] ?? 0}',
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.trFmt('portal_friends_count', {'n': ''}).trim(),
                      value: '${friends.length}',
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('ud_tab_inbox'),
                      value: '${counts['inbox_unclaimed'] ?? 0}',
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('thing_type_2'),
                      value: ratioValue(counts['characters'], mt['characters']),
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('thing_type_3'),
                      value: ratioValue(counts['posters'], mt['posters']),
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('thing_type_4'),
                      value: ratioValue(counts['accessories'], mt['accessories']),
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('thing_type_5'),
                      value: ratioValue(counts['costumes'], mt['costumes']),
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('thing_type_14'),
                      value: ratioValue(counts['musics'], mt['musics']),
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: context.tr('thing_type_1'),
                      value: ratioValue(counts['items'], mt['items']),
                      containerColor: cs.surface,
                    ),
                    MetricItem(
                      label: 'MV',
                      value: '${counts['music_videos'] ?? 0}',
                      containerColor: cs.surface,
                    ),
                  ],
                ),
                if (byDiff.any((d) => ((d['played'] as num?)?.toInt() ?? 0) > 0)) ...[
                  const SizedBox(height: 10),
                  Wrap(
                    spacing: 6,
                    runSpacing: 6,
                    children: [
                      for (final d in byDiff)
                        if (((d['played'] as num?)?.toInt() ?? 0) > 0)
                          InlineBadge(
                            label: '${kPortalDiffNames[(d['difficulty'] as num?)?.toInt() ?? 0] ?? d['difficulty']}: C ${d['clear']} · FC ${d['fc']} · AP ${d['ap']}',
                            backgroundColor: cs.surface,
                            foregroundColor: cs.onSurface,
                          ),
                    ],
                  ),
                ],
              ],
            ),
          ),
        if (topChars.isNotEmpty) ...[
          const SizedBox(height: 12),
          ExpressiveHeroCard(
            radius: 24,
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  context.trFmt('portal_top_chars', {'n': topChars.length}),
                  style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                ),
                const SizedBox(height: 10),
                ExpressiveListGroup(
                  itemColor: cs.surfaceContainer,
                  children: topChars.map((c) {
                    final mid = (c['master_id'] as num?)?.toInt() ?? 0;
                    final awk = ((c['awakening_phase'] as num?)?.toInt() ?? 0) > 0 ? 1 : 0;
                    final rar = c['rarity'] != null ? '★${c['rarity']}' : '';
                    final tal = ((c['talent_stage'] as num?)?.toInt() ?? 0) > 0
                        ? context.trFmt('ud_talent', {'n': c['talent_stage']})
                        : '';
                    return ListTile(
                      dense: true,
                      leading: mid > 0
                          ? GameAssetImage.asset(
                              kind: 'character',
                              id: mid,
                              variant: awk,
                              baseUrl: widget.api.baseUrl,
                              thumbWidth: 96,
                              width: 36,
                              height: 36,
                              borderRadius: 10,
                              enableLightbox: false,
                              fallbackIcon: Icons.person,
                            )
                          : const CircleAvatar(radius: 18, child: Icon(Icons.person, size: 18)),
                      title: Text('${c['name'] ?? 'Character'}', maxLines: 1, overflow: TextOverflow.ellipsis),
                      subtitle: Text(
                        ['Lv.${c['level'] ?? 1}', if (tal.isNotEmpty) tal].join(' · '),
                        style: const TextStyle(fontSize: 12),
                      ),
                      trailing: rar.isNotEmpty
                          ? InlineBadge(
                              label: rar,
                              backgroundColor: cs.secondaryContainer,
                              foregroundColor: cs.onSecondaryContainer,
                            )
                          : null,
                    );
                  }).toList(),
                ),
              ],
            ),
          ),
        ],
        if (hasSandbox) ...[
          const SizedBox(height: 12),
          ExpressiveHeroCard(
            radius: 24,
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(context.tr('portal_sandbox_title'), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700)),
                const SizedBox(height: 10),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    if (allowUnlock)
                      FilledButton.tonal(
                        onPressed: _busy ? null : () => _runSandbox('unlock_all_music'),
                        child: Text(context.tr('portal_sandbox_unlock')),
                      ),
                    if (allowGrant)
                      FilledButton.tonal(
                        onPressed: _busy ? null : () => _runSandbox('grant_resources'),
                        child: Text(context.tr('portal_sandbox_grant')),
                      ),
                    if (allowMax)
                      FilledButton.tonal(
                        onPressed: _busy ? null : () => _runSandbox('max_enhance'),
                        child: Text(context.tr('portal_sandbox_max')),
                      ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ],
    );

    final scoresTab = ResponsiveBody(
      children: [
        HorizontalFilterBar(
          children: [
            ExpressiveFilterChip(
              label: context.tr('common_all'),
              selected: _diffFilter == null,
              onSelected: () {
                setState(() => _diffFilter = null);
                _reloadScores();
              },
            ),
            for (final e in kPortalDiffNames.entries)
              ExpressiveFilterChip(
                label: e.value,
                selected: _diffFilter == e.key,
                onSelected: () {
                  setState(() => _diffFilter = e.key);
                  _reloadScores();
                },
              ),
          ],
        ),
        const SizedBox(height: 12),
        if (_scores.isEmpty)
          EmptyStateBox(
            message: context.tr('portal_no_scores'),
            icon: Icons.music_note_outlined,
          )
        else
          ExpressiveListGroup(
            itemColor: cs.surfaceContainer,
            children: _scores.take(150).map((s) {
              final mid = s['music_id'] ?? s['musicMasterId'] ?? 0;
              final diff = (s['difficulty'] as num?)?.toInt() ?? 0;
              final diffName = kPortalDiffNames[diff] ?? 'Diff $diff';
              final title = (s['music_title'] ?? s['title'] ?? 'Music #$mid').toString();
              final lv = s['level'] ?? '?';
              final score = s['score'] ?? s['high_score'] ?? 0;
              final rate = s['notation_rate'] ?? s['achievement_rate'] ?? s['rate'] ?? '';
              final plays = (s['times_completed'] as num?)?.toInt() ?? 0;
              final lamp = (s['clear_lamp'] ?? s['lamp'] ?? '').toString();
              return ListTile(
                dense: true,
                leading: mid > 0
                    ? GameAssetImage.asset(
                        kind: 'jacket',
                        id: mid,
                        baseUrl: widget.api.baseUrl,
                        thumbWidth: 96,
                        width: 40,
                        height: 40,
                        borderRadius: 8,
                        fallbackIcon: Icons.music_note,
                        caption: title,
                      )
                    : null,
                title: Text('$title · $diffName Lv.$lv', maxLines: 1, overflow: TextOverflow.ellipsis),
                subtitle: Text(
                  '$score${rate.toString().isNotEmpty ? ' · Rate $rate' : ''} · ${context.trFmt('ud_plays_count', {'n': plays})}',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
                trailing: lamp.isNotEmpty
                    ? InlineBadge(
                        label: lamp,
                        backgroundColor: cs.secondaryContainer,
                        foregroundColor: cs.onSecondaryContainer,
                      )
                    : null,
              );
            }).toList(),
          ),
      ],
    );

    final partiesTab = ResponsiveBody(
      children: [
        if (parties.isEmpty)
          EmptyStateBox(
            message: context.tr('common_no_records'),
            icon: Icons.groups_outlined,
          )
        else
          for (int idx = 0; idx < parties.length; idx++) ...[
            if (idx > 0) const SizedBox(height: 12),
            Builder(
              builder: (context) {
                final p = parties[idx];
                final slots = (p['slots'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
                final leaderPos = (p['leader_position'] as num?)?.toInt() ?? 1;
                final activeSlots = slots.where((s) {
                  final cn = (s['character_name'] ?? '').toString();
                  final cm = (s['character_master_id'] as num?)?.toInt() ?? 0;
                  return cn.isNotEmpty || cm > 0;
                }).toList();
                return ExpressiveHeroCard(
                  radius: 24,
                  padding: const EdgeInsets.all(16),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        '${p['name'] ?? 'Party'}',
                        style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                      ),
                      if (activeSlots.isNotEmpty) ...[
                        const SizedBox(height: 10),
                        ExpressiveListGroup(
                          itemColor: cs.surfaceContainer,
                          children: activeSlots.map((s) {
                            final pos = (s['position'] as num?)?.toInt() ?? 0;
                            final cMid = (s['character_master_id'] as num?)?.toInt() ?? 0;
                            final cName = (s['character_name'] ?? '-').toString();
                            final cLv = (s['character_level'] as num?)?.toInt() ?? 1;
                            final cRar = (s['character_rarity'] as num?)?.toInt() ?? 0;
                            final pMid = (s['poster_master_id'] as num?)?.toInt() ?? 0;
                            final pName = (s['poster_name'] ?? '').toString();
                            final pLv = (s['poster_level'] as num?)?.toInt() ?? 1;
                            final accName = (s['accessory_name'] ?? '').toString();
                            final extras = <String>[
                              if (pName.isNotEmpty) '${context.tr('thing_type_3')}: $pName (Lv.$pLv)',
                              if (accName.isNotEmpty) '${context.tr('thing_type_4')}: $accName (Lv.${s['accessory_level'] ?? 1})',
                            ];
                            return Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
                              child: Row(
                                children: [
                                  cMid > 0
                                      ? GameAssetImage.asset(
                                          kind: 'character',
                                          id: cMid,
                                          baseUrl: widget.api.baseUrl,
                                          thumbWidth: 128,
                                          width: 42,
                                          height: 42,
                                          borderRadius: 10,
                                          fallbackIcon: Icons.person,
                                          caption: cName,
                                        )
                                      : CircleAvatar(
                                          radius: 21,
                                          child: Text('$pos'),
                                        ),
                                  const SizedBox(width: 12),
                                  Expanded(
                                    child: Column(
                                      crossAxisAlignment: CrossAxisAlignment.start,
                                      children: [
                                        Wrap(
                                          spacing: 6,
                                          runSpacing: 4,
                                          crossAxisAlignment: WrapCrossAlignment.center,
                                          children: [
                                            Text(
                                              '$cName · Lv.$cLv',
                                              style: Theme.of(context).textTheme.bodyMedium?.copyWith(fontWeight: FontWeight.w600),
                                            ),
                                            if (pos == leaderPos)
                                              InlineBadge(
                                                label: context.tr('ud_leader'),
                                                backgroundColor: cs.primaryContainer,
                                                foregroundColor: cs.onPrimaryContainer,
                                              ),
                                            if (cRar > 0)
                                              InlineBadge(
                                                label: '★$cRar',
                                                backgroundColor: cs.secondaryContainer,
                                                foregroundColor: cs.onSecondaryContainer,
                                              ),
                                          ],
                                        ),
                                        if (extras.isNotEmpty) ...[
                                          const SizedBox(height: 2),
                                          Text(
                                            extras.join(' · '),
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                            style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                          ),
                                        ],
                                      ],
                                    ),
                                  ),
                                  if (pMid > 0) ...[
                                    const SizedBox(width: 8),
                                    GameAssetImage.asset(
                                      kind: 'poster',
                                      id: pMid,
                                      baseUrl: widget.api.baseUrl,
                                      thumbWidth: 128,
                                      width: 46,
                                      height: 34,
                                      borderRadius: 6,
                                      fallbackIcon: Icons.photo_outlined,
                                      caption: pName,
                                    ),
                                  ],
                                ],
                              ),
                            );
                          }).toList(),
                        ),
                      ],
                    ],
                  ),
                );
              },
            ),
          ],
      ],
    );

    return Column(
      children: [
        Padding(
          padding: EdgeInsets.symmetric(
            horizontal: MediaQuery.sizeOf(context).width >= kMobileBreakpoint ? 20 : 8,
          ),
          child: TabBar(
            controller: _tabCtrl,
            isScrollable: true,
            tabs: [
              Tab(text: context.tr('ud_tab_profile')),
              Tab(text: '${context.tr('ud_tab_scores')} (${_scores.length})'),
              Tab(text: '${context.tr('ud_tab_parties')} (${parties.length})'),
              Tab(text: context.tr('portal_box_owned')),
              Tab(text: context.tr('portal_box_gacha')),
              Tab(text: '${context.tr('friends_tab_title')} (${friends.length})'),
            ],
          ),
        ),
        Expanded(
          child: _loadingGame
              ? const Center(child: CircularProgressIndicator())
              : TabBarView(
                  controller: _tabCtrl,
                  children: [
                    overviewTab,
                    scoresTab,
                    partiesTab,
                    PortalBoxScreen(api: widget.api, fixedMode: PortalBoxMode.owned),
                    PortalBoxScreen(api: widget.api, fixedMode: PortalBoxMode.gacha),
                    PortalFriendsScreen(api: widget.api),
                  ],
                ),
        ),
      ],
    );
  }
}
