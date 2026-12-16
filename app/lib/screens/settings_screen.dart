import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/player_storage_stub.dart'
    if (dart.library.js_interop) '../services/player_storage_web.dart' as storage;
import '../services/sod_bridge.dart';
import '../ui/app_widgets.dart';

const List<int> kFeatureMaintenanceScopes = [
  1,
  2,
  3,
  4,
  5,
  6,
  7,
  8,
  9,
  10,
  11,
  12,
];

class SettingsScreen extends StatefulWidget {
  final SodBridge bridge;
  final void Function(String title, String logoUrl)? onBrandChanged;
  const SettingsScreen({super.key, required this.bridge, this.onBrandChanged});

  @override
  State<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends State<SettingsScreen> {
  Map<String, dynamic>? _config;
  final _upstreamCtrl = TextEditingController();
  final _ghMirrorCtrl = TextEditingController();
  final _cacheMaxCtrl = TextEditingController(text: '512');
  final _certCtrl = TextEditingController();
  final _keyCtrl = TextEditingController();
  final _maintMsgCtrl = TextEditingController();

  // Server & network controllers
  final _bindAddrCtrl = TextEditingController(text: '0.0.0.0');
  final _httpPortCtrl = TextEditingController(text: '18080');
  final _httpsPortCtrl = TextEditingController(text: '18443');
  final _rtPortCtrl = TextEditingController(text: '18444');
  final _proxyPortCtrl = TextEditingController(text: '18888');
  final _lanIpCtrl = TextEditingController();
  final _lanDnsPortCtrl = TextEditingController(text: '5354');
  final _dnsUpstreamCtrl = TextEditingController();
  final _localAssetsDirCtrl = TextEditingController();
  final _dbUrlCtrl = TextEditingController();
  final _dataDirCtrl = TextEditingController();
  String _dbKind = 'sqlite';

  // GameConstants & version controllers (Web Admin)
  final _rankXpCtrl = TextEditingController(text: '4.5');
  final _staminaSecCtrl = TextEditingController(text: '300');
  final _lessonStarCtrl = TextEditingController(text: '250');
  final _lessonXpCtrl = TextEditingController(text: '1500');
  final _courseFreeCtrl = TextEditingController(text: '2');
  final _serverVerCtrl = TextEditingController();
  final _assetVerCtrl = TextEditingController();
  final _masterTsCtrl = TextEditingController();

  // PlayerPortalConfig controllers (Web Admin)
  final _portalTitleCtrl = TextEditingController(text: 'Sirius');
  final _portalLogoUrlCtrl = TextEditingController();
  final _portalNoticeCtrl = TextEditingController();
  bool _uploadingLogo = false;
  final _chartViewerUrlCtrl = TextEditingController(
    text: 'https://teamopensirius.github.io/SiriusChartViewer/',
  );
  final _portalPublicUrlCtrl = TextEditingController();
  final _guestGuideCtrl = TextEditingController();
  final _criwareCmdCtrl = TextEditingController();

  // RemoteForwardConfig controllers (Mobile / All)
  final _rfApiCtrl = TextEditingController();
  final _rfAssetCtrl = TextEditingController();
  final _rfRtCtrl = TextEditingController();
  bool _rfTesting = false;
  String? _rfTestStatus;

  String _rtMode = 'h2c';
  int _fmMask = 0;
  bool _loading = true;

  // Sensitive word filter (Web Admin)
  bool _swEnabled = false;
  String _swAction = 'reject';
  bool _swBuiltinCn = true;
  Map<String, dynamic>? _swData;
  bool _swBusy = false;
  final _swWordCtrl = TextEditingController();
  final _swWhiteCtrl = TextEditingController();
  final _swTestCtrl = TextEditingController();
  Map<String, dynamic>? _swTestResult;

  // Email verification & Turnstile (Web Admin)
  bool _emailEnabled = false;
  bool _emailRequireReg = true;
  String _emailProvider = 'smtp';
  String _emailSmtpTls = 'tls';
  final _emailSmtpHostCtrl = TextEditingController();
  final _emailSmtpPortCtrl = TextEditingController(text: '465');
  final _emailSmtpUserCtrl = TextEditingController();
  final _emailSmtpPassCtrl = TextEditingController();
  final _emailHttpEndpointCtrl = TextEditingController();
  final _emailHttpKeyCtrl = TextEditingController();
  final _emailFromEmailCtrl = TextEditingController();
  final _emailFromNameCtrl = TextEditingController(text: 'Sirius');
  final _emailDomainsCtrl = TextEditingController();
  final _emailTestToCtrl = TextEditingController();
  final _emailTtlCtrl = TextEditingController(text: '600');
  final _emailCooldownCtrl = TextEditingController(text: '60');
  final _emailMaxPerEmailCtrl = TextEditingController(text: '8');
  final _emailMaxPerIpCtrl = TextEditingController(text: '30');
  final _emailMaxAttemptsCtrl = TextEditingController(text: '5');
  bool _emailTesting = false;

  bool _turnstileEnabled = false;
  final _turnstileSiteKeyCtrl = TextEditingController();
  final _turnstileSecretKeyCtrl = TextEditingController();
  final _turnstileHostsCtrl = TextEditingController();

  // Client Auto-Patch & Distribution (Web Admin)
  final _publicApiUrlCtrl = TextEditingController();
  final _publicRtUrlCtrl = TextEditingController();
  bool _cpEnabled = true;
  bool _cpAutoStart = true;
  bool _cpRequireLogin = false;
  final _cpApiUrlCtrl = TextEditingController();
  final _cpSupportUrlCtrl = TextEditingController();
  final _cpOriginalsDirCtrl = TextEditingController();
  final _cpPrefixCtrl = TextEditingController(text: 'Sirius');
  Map<String, dynamic>? _cpStatus;
  bool _cpBusy = false;
  String? _cpUploadingPlatform;
  double _cpUploadProgress = 0;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void dispose() {
    _upstreamCtrl.dispose();
    _ghMirrorCtrl.dispose();
    _cacheMaxCtrl.dispose();
    _certCtrl.dispose();
    _keyCtrl.dispose();
    _maintMsgCtrl.dispose();
    _bindAddrCtrl.dispose();
    _httpPortCtrl.dispose();
    _httpsPortCtrl.dispose();
    _rtPortCtrl.dispose();
    _proxyPortCtrl.dispose();
    _lanIpCtrl.dispose();
    _lanDnsPortCtrl.dispose();
    _dnsUpstreamCtrl.dispose();
    _localAssetsDirCtrl.dispose();
    _dbUrlCtrl.dispose();
    _dataDirCtrl.dispose();
    _rankXpCtrl.dispose();
    _staminaSecCtrl.dispose();
    _lessonStarCtrl.dispose();
    _lessonXpCtrl.dispose();
    _courseFreeCtrl.dispose();
    _serverVerCtrl.dispose();
    _assetVerCtrl.dispose();
    _masterTsCtrl.dispose();
    _portalTitleCtrl.dispose();
    _portalLogoUrlCtrl.dispose();
    _portalNoticeCtrl.dispose();
    _chartViewerUrlCtrl.dispose();
    _portalPublicUrlCtrl.dispose();
    _guestGuideCtrl.dispose();
    _criwareCmdCtrl.dispose();
    _rfApiCtrl.dispose();
    _rfAssetCtrl.dispose();
    _rfRtCtrl.dispose();
    _swWordCtrl.dispose();
    _swWhiteCtrl.dispose();
    _swTestCtrl.dispose();
    _emailSmtpHostCtrl.dispose();
    _emailSmtpPortCtrl.dispose();
    _emailSmtpUserCtrl.dispose();
    _emailSmtpPassCtrl.dispose();
    _emailHttpEndpointCtrl.dispose();
    _emailHttpKeyCtrl.dispose();
    _emailFromEmailCtrl.dispose();
    _emailFromNameCtrl.dispose();
    _emailDomainsCtrl.dispose();
    _emailTestToCtrl.dispose();
    _emailTtlCtrl.dispose();
    _emailCooldownCtrl.dispose();
    _emailMaxPerEmailCtrl.dispose();
    _emailMaxPerIpCtrl.dispose();
    _emailMaxAttemptsCtrl.dispose();
    _turnstileSiteKeyCtrl.dispose();
    _turnstileSecretKeyCtrl.dispose();
    _turnstileHostsCtrl.dispose();
    _publicApiUrlCtrl.dispose();
    _publicRtUrlCtrl.dispose();
    _cpApiUrlCtrl.dispose();
    _cpSupportUrlCtrl.dispose();
    _cpOriginalsDirCtrl.dispose();
    _cpPrefixCtrl.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    final cfg = await widget.bridge.fetchConfig();
    if (!mounted) return;
    if (cfg == null) {
      setState(() => _loading = false);
      return;
    }
    setState(() {
      _config = cfg;
      _loading = false;
      _upstreamCtrl.text = (cfg['upstream_api_url'] ?? '').toString();
      _ghMirrorCtrl.text = (cfg['github_mirror'] ?? '').toString();
      _cacheMaxCtrl.text = (cfg['asset_cache_max_mb'] ?? 512).toString();
      _maintMsgCtrl.text = (cfg['maintenance_message'] ?? '').toString();
      _bindAddrCtrl.text = (cfg['bind_addr'] ?? '0.0.0.0').toString();
      _httpPortCtrl.text = (cfg['http_port'] ?? 18080).toString();
      _httpsPortCtrl.text = (cfg['https_port'] ?? 18443).toString();
      _rtPortCtrl.text = (cfg['realtime_port'] ?? 18444).toString();
      _proxyPortCtrl.text = (cfg['proxy_port'] ?? 18888).toString();
      _lanIpCtrl.text = (cfg['lan_ip_override'] ?? '').toString();
      _lanDnsPortCtrl.text = (cfg['lan_dns_port'] ?? 5354).toString();
      _dnsUpstreamCtrl.text = (cfg['dns_upstream'] ?? '').toString();
      _localAssetsDirCtrl.text = (cfg['local_assets_dir'] ?? '').toString();
      final dbUrl = (cfg['database_url'] ?? '').toString().trim();
      _dbUrlCtrl.text = dbUrl;
      _dbKind = dbUrl.toLowerCase().startsWith('mysql://') ? 'mysql' : 'sqlite';
      _dataDirCtrl.text = (cfg['data_dir'] ?? '').toString();
      _staminaSecCtrl.text = (cfg['stamina_recovery_seconds'] ?? 300).toString();
      _serverVerCtrl.text = (cfg['server_version'] ?? '').toString();
      _assetVerCtrl.text = (cfg['asset_version'] ?? '').toString();
      _masterTsCtrl.text = (cfg['master_data_publish_timestamp'] ?? '').toString();
      _fmMask = int.tryParse((cfg['feature_maintenance_flags'] ?? '0').toString()) ?? 0;

      final rt = (cfg['realtime_mode'] as Map<String, dynamic>?) ?? {};
      _rtMode = (rt['mode'] ?? 'h2c').toString();
      _certCtrl.text = (rt['cert_path'] ?? '').toString();
      _keyCtrl.text = (rt['key_path'] ?? '').toString();

      final c = (cfg['constants'] as Map<String, dynamic>?) ?? {};
      _rankXpCtrl.text = (c['rank_xp_per_stamina'] ?? 4.5).toString();
      _lessonStarCtrl.text = (c['lesson_star_points'] ?? 250).toString();
      _lessonXpCtrl.text = (c['lesson_rank_xp'] ?? 1500).toString();
      _courseFreeCtrl.text = (c['course_free_attempts'] ?? 2).toString();

      final p = (cfg['player_portal'] as Map<String, dynamic>?) ?? {};
      _portalTitleCtrl.text = (p['site_title'] ?? 'Sirius').toString();
      _portalLogoUrlCtrl.text = (p['site_logo_url'] ?? '').toString();
      _portalNoticeCtrl.text = (p['site_notice'] ?? '').toString();
      final viewerUrl = (p['chart_viewer_url'] ?? '').toString().trim();
      _chartViewerUrlCtrl.text = viewerUrl.isEmpty
          ? 'https://teamopensirius.github.io/SiriusChartViewer/'
          : viewerUrl;
      _portalPublicUrlCtrl.text = (p['public_portal_url'] ?? '').toString();
      _guestGuideCtrl.text = (p['guest_register_guide'] ?? '').toString();
      _criwareCmdCtrl.text = (cfg['criware_converter_cmd'] ?? '').toString();

      final rf = (cfg['remote_forward'] as Map<String, dynamic>?) ?? {};
      _rfApiCtrl.text = (rf['api_url'] ?? '').toString();
      _rfAssetCtrl.text = (rf['asset_url'] ?? '').toString();
      _rfRtCtrl.text = (rf['realtime_target'] ?? '').toString();

      final sw = (cfg['sensitive_word_filter'] as Map<String, dynamic>?) ?? {};
      _swEnabled = sw['enabled'] == true;
      final act = (sw['action'] ?? 'reject').toString();
      _swAction = (act == 'mask') ? 'mask' : 'reject';
      _swBuiltinCn = sw['enable_builtin_cn_lexicon'] != false;

      final ev = (cfg['email_verification'] as Map<String, dynamic>?) ?? {};
      _emailEnabled = ev['enabled'] == true;
      _emailRequireReg = ev['require_on_register'] != false;
      final prov = (ev['provider'] ?? 'smtp').toString();
      _emailProvider = ['smtp', 'http_resend', 'http_webhook'].contains(prov) ? prov : 'smtp';
      final tlsMode = (ev['smtp_tls'] ?? 'tls').toString();
      _emailSmtpTls = ['tls', 'starttls', 'none'].contains(tlsMode) ? tlsMode : 'tls';
      _emailSmtpHostCtrl.text = (ev['smtp_host'] ?? '').toString();
      _emailSmtpPortCtrl.text = (ev['smtp_port'] ?? 465).toString();
      _emailSmtpUserCtrl.text = (ev['smtp_username'] ?? '').toString();
      _emailSmtpPassCtrl.text = (ev['smtp_password'] ?? '').toString();
      _emailHttpEndpointCtrl.text = (ev['http_endpoint'] ?? '').toString();
      _emailHttpKeyCtrl.text = (ev['http_api_key'] ?? '').toString();
      _emailFromEmailCtrl.text = (ev['from_email'] ?? '').toString();
      _emailFromNameCtrl.text = (ev['from_name'] ?? 'Sirius').toString();
      final doms = (ev['allowed_domains'] as List<dynamic>? ?? const [])
          .map((e) => e.toString())
          .join(', ');
      _emailDomainsCtrl.text = doms;
      _emailTtlCtrl.text = (ev['code_ttl_seconds'] ?? 600).toString();
      _emailCooldownCtrl.text = (ev['resend_cooldown_seconds'] ?? 60).toString();
      _emailMaxPerEmailCtrl.text = (ev['max_per_email_per_hour'] ?? 8).toString();
      _emailMaxPerIpCtrl.text = (ev['max_per_ip_per_hour'] ?? 30).toString();
      _emailMaxAttemptsCtrl.text = (ev['max_verify_attempts'] ?? 5).toString();

      final ts = (cfg['turnstile'] as Map<String, dynamic>?) ?? {};
      _turnstileEnabled = ts['enabled'] == true;
      _turnstileSiteKeyCtrl.text = (ts['site_key'] ?? '').toString();
      _turnstileSecretKeyCtrl.text = (ts['secret_key'] ?? '').toString();
      _turnstileHostsCtrl.text = (ts['expected_hostnames'] as List<dynamic>? ?? const [])
          .map((e) => e.toString())
          .join(', ');

      _publicApiUrlCtrl.text = (cfg['public_api_url'] ?? '').toString();
      _publicRtUrlCtrl.text = (cfg['public_realtime_url'] ?? '').toString();
      final cp = (cfg['client_patcher'] as Map<String, dynamic>?) ?? {};
      _cpEnabled = cp['enabled'] != false;
      _cpAutoStart = cp['auto_patch_on_start'] != false;
      _cpRequireLogin = cp['require_login_to_download'] == true;
      _cpApiUrlCtrl.text = (cp['api_endpoint_url'] ?? '').toString();
      _cpSupportUrlCtrl.text = (cp['support_url'] ?? '').toString();
      _cpOriginalsDirCtrl.text = (cp['originals_dir'] ?? '').toString();
      final pfx = (cp['download_filename_prefix'] ?? 'Sirius').toString().trim();
      _cpPrefixCtrl.text = pfx.isEmpty ? 'Sirius' : pfx;
    });
    if (kIsWeb) {
      await Future.wait([
        _refreshSensitiveWords(),
        _refreshClientPackages(),
      ]);
    }
  }

  Future<void> _refreshClientPackages() async {
    final res = await widget.bridge.fetchClientPackagesStatus();
    if (!mounted || res == null) return;
    setState(() => _cpStatus = res);
  }

  String _fmtCpBytes(int bytes) {
    if (bytes <= 0) return '0 B';
    const units = ['B', 'KB', 'MB', 'GB'];
    var v = bytes.toDouble();
    var idx = 0;
    while (v >= 1024 && idx < units.length - 1) {
      v /= 1024;
      idx++;
    }
    return '${v.toStringAsFixed(idx == 0 ? 0 : 1)} ${units[idx]}';
  }

  Future<void> _refreshSensitiveWords() async {
    final sw = await widget.bridge.fetchSensitiveWords();
    if (!mounted || sw == null) return;
    final swCfg = (sw['config'] as Map<String, dynamic>?) ?? {};
    setState(() {
      _swData = sw;
      if (swCfg.isNotEmpty) {
        _swEnabled = swCfg['enabled'] == true;
        final act = (swCfg['action'] ?? 'reject').toString();
        _swAction = (act == 'mask') ? 'mask' : 'reject';
        _swBuiltinCn = swCfg['enable_builtin_cn_lexicon'] != false;
      }
    });
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _saveSensitiveWordPolicy({
    bool? enabled,
    bool? builtinCn,
    String? action,
  }) async {
    final prevEnabled = _swEnabled;
    final prevBuiltinCn = _swBuiltinCn;
    final prevAction = _swAction;
    setState(() {
      if (enabled != null) _swEnabled = enabled;
      if (builtinCn != null) _swBuiltinCn = builtinCn;
      if (action != null) _swAction = action;
      _swBusy = true;
    });
    final ok = await widget.bridge.saveConfig({
      'sensitive_word_filter': {
        'enabled': _swEnabled,
        'action': _swAction,
        'enable_builtin_cn_lexicon': _swBuiltinCn,
      },
    });
    if (!mounted) return;
    if (ok) {
      if (_config != null) {
        final sw = Map<String, dynamic>.from(
          (_config!['sensitive_word_filter'] as Map<String, dynamic>?) ?? {},
        );
        sw['enabled'] = _swEnabled;
        sw['action'] = _swAction;
        sw['enable_builtin_cn_lexicon'] = _swBuiltinCn;
        _config!['sensitive_word_filter'] = sw;
      }
      await _refreshSensitiveWords();
      if (!mounted) return;
      setState(() => _swBusy = false);
      _snack(context.tr('common_saved'));
    } else {
      setState(() {
        _swEnabled = prevEnabled;
        _swBuiltinCn = prevBuiltinCn;
        _swAction = prevAction;
        _swBusy = false;
      });
      _snack(context.tr('common_save_failed'));
    }
  }

  Future<void> _mutateSwWords(String list, String mode, List<String> words) async {
    if (words.isEmpty) return;
    setState(() => _swBusy = true);
    final res = await widget.bridge.updateSensitiveWords(list: list, mode: mode, words: words);
    if (!mounted) return;
    setState(() => _swBusy = false);
    if (res?['ok'] == true) {
      await _refreshSensitiveWords();
    } else {
      _snack((res?['error'] ?? context.tr('common_op_failed')).toString());
    }
  }

  Future<void> _importSwTxtFile() async {
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null || !mounted) return;
    final content = utf8.decode(picked.bytes, allowMalformed: true);
    setState(() => _swBusy = true);
    final res = await widget.bridge.importSensitiveWordsFile(content: content, append: true);
    if (!mounted) return;
    setState(() => _swBusy = false);
    if (res?['ok'] == true) {
      _snack(context.trFmt('sw_imported_ok', {'n': res?['imported_words_count'] ?? 0}));
      await _refreshSensitiveWords();
    } else {
      _snack((res?['error'] ?? context.tr('common_op_failed')).toString());
    }
  }

  Widget _buildExpansionHeader(
    BuildContext context, {
    required String title,
    required String badge,
    bool active = false,
    bool danger = false,
    IconData? icon,
  }) {
    final cs = Theme.of(context).colorScheme;
    final Color? bg;
    final Color? fg;
    if (danger) {
      bg = cs.errorContainer;
      fg = cs.onErrorContainer;
    } else if (active) {
      bg = cs.primaryContainer;
      fg = cs.onPrimaryContainer;
    } else {
      bg = cs.surfaceContainerHighest;
      fg = cs.onSurfaceVariant;
    }
    return Row(
      children: [
        if (icon != null) ...[
          Icon(icon, size: 18, color: cs.onSurfaceVariant),
          const SizedBox(width: 8),
        ],
        Expanded(
          child: Text(
            title,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600),
          ),
        ),
        const SizedBox(width: 8),
        InlineBadge(
          label: badge,
          backgroundColor: bg,
          foregroundColor: fg,
        ),
      ],
    );
  }

  Widget _m3eSwitchItem({
    required IconData icon,
    required String title,
    required bool value,
    required ValueChanged<bool>? onChanged,
  }) {
    return SwitchListTile(
      secondary: Icon(icon, size: 20),
      contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 2),
      title: Text(title),
      value: value,
      onChanged: onChanged,
    );
  }

  Widget _m3eSwitchGroup(BuildContext context, List<Widget> children) {
    return ExpressiveListGroup(
      itemColor: Theme.of(context).colorScheme.surfaceContainer,
      children: children,
    );
  }

  Widget _m3eSubLabel(
    BuildContext context,
    IconData icon,
    String label, {
    Widget? trailing,
  }) {
    return Row(
      children: [
        Icon(icon, size: 18, color: Theme.of(context).colorScheme.primary),
        const SizedBox(width: 8),
        Expanded(
          child: Text(
            label,
            style: Theme.of(context).textTheme.labelLarge?.copyWith(fontWeight: FontWeight.w700),
          ),
        ),
        ?trailing,
      ],
    );
  }

  Widget _buildDatabaseTile(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return ExpansionTile(
      initiallyExpanded: false,
      shape: const Border(),
      collapsedShape: const Border(),
      tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      title: _buildExpansionHeader(
        context,
        icon: Icons.storage_outlined,
        title: context.tr('settings_db_header'),
        badge: _dbKind == 'mysql' ? 'MySQL' : 'SQLite',
        active: true,
      ),
      childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
      children: [
        _m3eSubLabel(context, Icons.storage_outlined, context.tr('settings_db_backend')),
        const SizedBox(height: 8),
        SizedBox(
          width: double.infinity,
          child: SegmentedButton<String>(
            showSelectedIcon: true,
            segments: const [
              ButtonSegment(value: 'sqlite', label: Text('SQLite')),
              ButtonSegment(value: 'mysql', label: Text('MySQL')),
            ],
            selected: {_dbKind},
            onSelectionChanged: (s) => setState(() => _dbKind = s.first),
          ),
        ),
        if (_dbKind == 'mysql') ...[
          const SizedBox(height: 12),
          TextField(
            controller: _dbUrlCtrl,
            decoration: InputDecoration(
              labelText: context.tr('settings_db_url'),
              hintText: 'mysql://user:pass@127.0.0.1:3306/sod',
              prefixIcon: const Icon(Icons.link_outlined, size: 20),
            ),
          ),
        ],
        const SizedBox(height: 12),
        TextField(
          controller: _dataDirCtrl,
          decoration: InputDecoration(
            labelText: context.tr('settings_data_dir'),
            prefixIcon: const Icon(Icons.folder_outlined, size: 20),
          ),
        ),
        const SizedBox(height: 8),
        Align(
          alignment: Alignment.centerLeft,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.info_outline, size: 14, color: cs.onSurfaceVariant),
              const SizedBox(width: 6),
              Flexible(
                child: Text(
                  context.tr('settings_db_restart_hint'),
                  style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: 16),
        _m3eSubLabel(context, Icons.backup_outlined, context.tr('settings_db_backup_actions')),
        const SizedBox(height: 8),
        Align(
          alignment: Alignment.centerLeft,
          child: Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final entry in [
                ('sqlite', context.tr('settings_export_sqlite')),
                ('zip', context.tr('settings_export_zip')),
                ('json', context.tr('settings_export_json')),
              ])
                OutlinedButton.icon(
                  onPressed: () async {
                    if (kIsWeb) {
                      widget.bridge.openDownloadUrl(
                        entry.$1 == 'sqlite'
                            ? widget.bridge.dbExportUrl()
                            : widget.bridge.fullExportUrl(format: entry.$1),
                      );
                      return;
                    }
                    final res = await widget.bridge.exportAllToDisk(format: entry.$1);
                    if (!context.mounted) return;
                    if (res?['ok'] == true) {
                      final path = (res!['path'] ?? '').toString();
                      final mime = (res['mime_type'] ?? 'application/octet-stream').toString();
                      final shared = await widget.bridge.shareFile(path, mimeType: mime);
                      if (!context.mounted) return;
                      ScaffoldMessenger.of(context).showSnackBar(
                        SnackBar(
                          content: Text(
                            shared
                                ? context.trFmt('common_shared_file', {'name': res['filename']})
                                : context.trFmt('common_saved_path', {'path': path}),
                          ),
                        ),
                      );
                    } else {
                      ScaffoldMessenger.of(context).showSnackBar(
                        SnackBar(content: Text(context.tr('common_export_failed'))),
                      );
                    }
                  },
                  icon: const Icon(Icons.ios_share, size: 16),
                  label: Text(entry.$2),
                ),
              FilledButton.tonalIcon(
                onPressed: () async {
                  final picked = await widget.bridge.pickSystemFile();
                  if (picked == null || !context.mounted) return;
                  final ok = await showDialog<bool>(
                    context: context,
                    builder: (ctx) => AlertDialog(
                      title: Text(ctx.tr('settings_overwrite_db')),
                      content: Text('${picked.name} (${(picked.bytes.length / 1024).toStringAsFixed(1)} KB)'),
                      actions: [
                        TextButton(
                          onPressed: () => Navigator.of(ctx).pop(false),
                          child: Text(ctx.tr('common_cancel')),
                        ),
                        FilledButton(
                          onPressed: () => Navigator.of(ctx).pop(true),
                          child: Text(ctx.tr('common_import')),
                        ),
                      ],
                    ),
                  );
                  if (ok != true || !context.mounted) return;
                  final res = await widget.bridge.importSqliteDb(picked.bytes);
                  if (!context.mounted) return;
                  ScaffoldMessenger.of(context).showSnackBar(
                    SnackBar(
                      content: Text(
                        res?['ok'] == true
                            ? context.tr('common_sqlite_restored')
                            : context.trFmt('common_import_failed', {'err': res?['error'] ?? ''}),
                      ),
                    ),
                  );
                },
                icon: const Icon(Icons.upload_file, size: 16),
                label: Text(context.tr('settings_import_sqlite')),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildEmailVerificationTile(BuildContext context) {
    return ExpansionTile(
      initiallyExpanded: false,
      shape: const Border(),
      collapsedShape: const Border(),
      tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      title: _buildExpansionHeader(
        context,
        icon: Icons.mark_email_read_outlined,
        title: context.tr('settings_email_only_title'),
        badge: _emailEnabled ? 'ON' : 'OFF',
        active: _emailEnabled,
      ),
      childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
      children: [
        _m3eSwitchGroup(context, [
          _m3eSwitchItem(
            icon: Icons.mark_email_read_outlined,
            title: context.tr('settings_email_enable'),
            value: _emailEnabled,
            onChanged: (v) => setState(() => _emailEnabled = v),
          ),
          _m3eSwitchItem(
            icon: Icons.verified_outlined,
            title: context.tr('settings_email_require_reg'),
            value: _emailRequireReg,
            onChanged: (v) => setState(() => _emailRequireReg = v),
          ),
        ]),
        const SizedBox(height: 14),
        _m3eSubLabel(context, Icons.outbox_outlined, context.tr('settings_email_provider')),
        const SizedBox(height: 8),
        SizedBox(
          width: double.infinity,
          child: SegmentedButton<String>(
            showSelectedIcon: true,
            segments: const [
              ButtonSegment(value: 'smtp', label: Text('SMTP')),
              ButtonSegment(value: 'http_resend', label: Text('Resend')),
              ButtonSegment(value: 'http_webhook', label: Text('Webhook')),
            ],
            selected: {_emailProvider},
            onSelectionChanged: (s) => setState(() => _emailProvider = s.first),
          ),
        ),
        const SizedBox(height: 12),
        if (_emailProvider == 'smtp') ...[
          ResponsiveFormRow(
            mobileColumns: 1,
            children: [
              TextField(
                controller: _emailSmtpHostCtrl,
                decoration: InputDecoration(
                  labelText: context.tr('settings_email_smtp_host'),
                  hintText: 'smtp.qq.com',
                  prefixIcon: const Icon(Icons.dns_outlined, size: 20),
                ),
              ),
              TextField(
                controller: _emailSmtpPortCtrl,
                keyboardType: TextInputType.number,
                decoration: InputDecoration(
                  labelText: context.tr('settings_email_smtp_port'),
                  prefixIcon: const Icon(Icons.numbers, size: 20),
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          _m3eSubLabel(context, Icons.enhanced_encryption_outlined, context.tr('settings_email_smtp_tls')),
          const SizedBox(height: 8),
          SizedBox(
            width: double.infinity,
            child: SegmentedButton<String>(
              showSelectedIcon: true,
              segments: const [
                ButtonSegment(value: 'tls', label: Text('TLS (465)')),
                ButtonSegment(value: 'starttls', label: Text('STARTTLS (587)')),
                ButtonSegment(value: 'none', label: Text('None (25)')),
              ],
              selected: {_emailSmtpTls},
              onSelectionChanged: (s) => setState(() => _emailSmtpTls = s.first),
            ),
          ),
          const SizedBox(height: 12),
          ResponsiveFormRow(
            mobileColumns: 1,
            children: [
              TextField(
                controller: _emailSmtpUserCtrl,
                decoration: InputDecoration(
                  labelText: context.tr('settings_email_smtp_user'),
                  prefixIcon: const Icon(Icons.person_outline, size: 20),
                ),
              ),
              TextField(
                controller: _emailSmtpPassCtrl,
                obscureText: true,
                decoration: InputDecoration(
                  labelText: context.tr('settings_email_smtp_pass'),
                  prefixIcon: const Icon(Icons.key_outlined, size: 20),
                ),
              ),
            ],
          ),
        ] else ...[
          ResponsiveFormRow(
            mobileColumns: 1,
            children: [
              TextField(
                controller: _emailHttpEndpointCtrl,
                decoration: InputDecoration(
                  labelText: context.tr('settings_email_http_endpoint'),
                  hintText: _emailProvider == 'http_resend'
                      ? 'https://api.resend.com/emails'
                      : 'https://sod-email-sender.2583080860.workers.dev/send',
                  prefixIcon: const Icon(Icons.link_outlined, size: 20),
                ),
              ),
              TextField(
                controller: _emailHttpKeyCtrl,
                obscureText: true,
                decoration: InputDecoration(
                  labelText: context.tr('settings_email_http_key'),
                  prefixIcon: const Icon(Icons.key_outlined, size: 20),
                ),
              ),
            ],
          ),
        ],
        const SizedBox(height: 12),
        ResponsiveFormRow(
          mobileColumns: 1,
          children: [
            TextField(
              controller: _emailFromEmailCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_email_from_email'),
                hintText: 'noreply@hoshino.games',
                prefixIcon: const Icon(Icons.mail_outline, size: 20),
              ),
            ),
            TextField(
              controller: _emailFromNameCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_email_from_name'),
                prefixIcon: const Icon(Icons.badge_outlined, size: 20),
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        ResponsiveFormRow(
          mobileColumns: 2,
          children: [
            TextField(
              controller: _emailTtlCtrl,
              keyboardType: TextInputType.number,
              decoration: InputDecoration(
                labelText: context.tr('settings_email_ttl'),
                prefixIcon: const Icon(Icons.timer_outlined, size: 20),
              ),
            ),
            TextField(
              controller: _emailCooldownCtrl,
              keyboardType: TextInputType.number,
              decoration: InputDecoration(
                labelText: context.tr('settings_email_cooldown'),
                prefixIcon: const Icon(Icons.hourglass_bottom_outlined, size: 20),
              ),
            ),
            TextField(
              controller: _emailMaxAttemptsCtrl,
              keyboardType: TextInputType.number,
              decoration: InputDecoration(
                labelText: context.tr('settings_email_max_tries'),
                prefixIcon: const Icon(Icons.pin_outlined, size: 20),
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        ResponsiveFormRow(
          mobileColumns: 2,
          children: [
            TextField(
              controller: _emailMaxPerEmailCtrl,
              keyboardType: TextInputType.number,
              decoration: InputDecoration(
                labelText: context.tr('settings_email_max_addr'),
                prefixIcon: const Icon(Icons.alternate_email, size: 20),
              ),
            ),
            TextField(
              controller: _emailMaxPerIpCtrl,
              keyboardType: TextInputType.number,
              decoration: InputDecoration(
                labelText: context.tr('settings_email_max_ip'),
                prefixIcon: const Icon(Icons.shield_outlined, size: 20),
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        TextField(
          controller: _emailDomainsCtrl,
          maxLines: 3,
          decoration: InputDecoration(
            labelText: context.tr('settings_email_domains'),
            prefixIcon: const Icon(Icons.domain_outlined, size: 20),
          ),
        ),
        const SizedBox(height: 12),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _emailTestToCtrl,
                keyboardType: TextInputType.emailAddress,
                decoration: InputDecoration(
                  labelText: context.tr('settings_email_test_to'),
                  prefixIcon: const Icon(Icons.mark_email_unread_outlined, size: 20),
                ),
              ),
            ),
            const SizedBox(width: 10),
            FilledButton.tonalIcon(
              onPressed: _emailTesting
                  ? null
                  : () async {
                      final invalidMsg = context.tr('portal_enter_email');
                      final okMsg = context.tr('settings_email_test_ok');
                      final failMsg = context.tr('common_save_failed');
                      final to = _emailTestToCtrl.text.trim();
                      if (!to.contains('@')) {
                        _snack(invalidMsg);
                        return;
                      }
                      setState(() => _emailTesting = true);
                      final res = await widget.bridge.testEmailConfig(to);
                      if (!mounted) return;
                      setState(() => _emailTesting = false);
                      _snack(
                        res['ok'] == true
                            ? okMsg
                            : (res['error'] ?? failMsg).toString(),
                      );
                    },
              icon: _emailTesting
                  ? const SizedBox(
                      width: 16,
                      height: 16,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    )
                  : const Icon(Icons.send_outlined, size: 16),
              label: Text(context.tr('settings_email_test_btn')),
            ),
          ],
        ),
      ],
    );
  }

  Widget _buildTurnstileTile(BuildContext context) {
    return ExpansionTile(
      initiallyExpanded: false,
      shape: const Border(),
      collapsedShape: const Border(),
      tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      title: _buildExpansionHeader(
        context,
        icon: Icons.verified_user_outlined,
        title: context.tr('settings_turnstile_only_title'),
        badge: _turnstileEnabled ? 'ON' : 'OFF',
        active: _turnstileEnabled,
      ),
      childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
      children: [
        _m3eSwitchGroup(context, [
          _m3eSwitchItem(
            icon: Icons.verified_user_outlined,
            title: context.tr('settings_turnstile_enable'),
            value: _turnstileEnabled,
            onChanged: (v) => setState(() => _turnstileEnabled = v),
          ),
        ]),
        const SizedBox(height: 12),
        ResponsiveFormRow(
          mobileColumns: 1,
          children: [
            TextField(
              controller: _turnstileSiteKeyCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_turnstile_site_key'),
                prefixIcon: const Icon(Icons.vpn_key_outlined, size: 20),
              ),
            ),
            TextField(
              controller: _turnstileSecretKeyCtrl,
              obscureText: true,
              decoration: InputDecoration(
                labelText: context.tr('settings_turnstile_secret_key'),
                prefixIcon: const Icon(Icons.lock_outline, size: 20),
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        TextField(
          controller: _turnstileHostsCtrl,
          decoration: InputDecoration(
            labelText: context.tr('settings_turnstile_hosts'),
            hintText: 'sirius.hoshino.games',
            prefixIcon: const Icon(Icons.public_outlined, size: 20),
          ),
        ),
      ],
    );
  }

  Widget _buildClientPatcherTile(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final resolvedApi = (_cpStatus?['resolved_api_url'] ?? '').toString().trim();
    final androidInfo = (_cpStatus?['android'] as Map<String, dynamic>?) ?? const {};
    final iosInfo = (_cpStatus?['ios'] as Map<String, dynamic>?) ?? const {};

    String statusLabel(String status) {
      switch (status) {
        case 'ready':
          return context.tr('settings_cp_status_ready');
        case 'patching':
          return context.tr('settings_cp_status_patching');
        case 'pending':
          return context.tr('settings_cp_status_pending');
        case 'error':
          return context.tr('settings_cp_status_error');
        default:
          return context.tr('settings_cp_status_missing');
      }
    }

    Widget buildPlatformCard(String platform, String title, IconData icon, Map<String, dynamic> info) {
      final status = (info['status'] ?? 'missing').toString();
      final ready = info['ready'] == true;
      final patching = info['patching'] == true || status == 'patching';
      final src = info['source'] as Map<String, dynamic>?;
      final patched = info['patched'] as Map<String, dynamic>?;
      final lastErr = (info['last_error'] ?? '').toString().trim();
      final isUploading = _cpUploadingPlatform == platform;

      final Color badgeBg;
      final Color badgeFg;
      if (status == 'ready') {
        badgeBg = cs.primaryContainer;
        badgeFg = cs.onPrimaryContainer;
      } else if (status == 'error') {
        badgeBg = cs.errorContainer;
        badgeFg = cs.onErrorContainer;
      } else if (patching || status == 'pending') {
        badgeBg = cs.tertiaryContainer;
        badgeFg = cs.onTertiaryContainer;
      } else {
        badgeBg = cs.surfaceContainerHighest;
        badgeFg = cs.onSurfaceVariant;
      }

      return Container(
        padding: const EdgeInsets.all(14),
        decoration: BoxDecoration(
          color: cs.surfaceContainer,
          borderRadius: BorderRadius.circular(16),
          border: Border.all(color: cs.outlineVariant.withValues(alpha: 0.45)),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(icon, size: 20, color: cs.primary),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    title,
                    style: tt.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                  ),
                ),
                InlineBadge(
                  label: statusLabel(status),
                  backgroundColor: badgeBg,
                  foregroundColor: badgeFg,
                ),
              ],
            ),
            const SizedBox(height: 8),
            if (src != null)
              Text(
                '${context.tr('settings_cp_source')}: ${src['filename']} (${_fmtCpBytes((src['size'] as num?)?.toInt() ?? 0)})',
                style: tt.bodySmall?.copyWith(color: cs.onSurfaceVariant),
              ),
            if (patched != null) ...[
              const SizedBox(height: 4),
              Text(
                '${context.tr('settings_cp_output')}: ${patched['output_filename']} (${_fmtCpBytes((patched['output_size'] as num?)?.toInt() ?? 0)})',
                style: tt.bodySmall?.copyWith(fontFamily: 'monospace'),
              ),
              if ((patched['sha256'] ?? '').toString().isNotEmpty)
                Text(
                  'API: ${patched['api_url']} · SHA256: ${patched['sha256'].toString().substring(0, 12)}…',
                  style: tt.labelSmall?.copyWith(color: cs.onSurfaceVariant),
                ),
            ],
            if (lastErr.isNotEmpty) ...[
              const SizedBox(height: 6),
              Text(
                lastErr,
                style: tt.bodySmall?.copyWith(color: cs.error),
              ),
            ],
            if (isUploading) ...[
              const SizedBox(height: 8),
              LinearProgressIndicator(value: _cpUploadProgress > 0 ? _cpUploadProgress : null),
              const SizedBox(height: 4),
              Text(
                '${(_cpUploadProgress * 100).toStringAsFixed(0)}%',
                style: tt.labelSmall,
              ),
            ] else if (patching) ...[
              const SizedBox(height: 8),
              const LinearProgressIndicator(),
            ],
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                FilledButton.tonalIcon(
                  onPressed: (_cpBusy || _cpUploadingPlatform != null)
                      ? null
                      : () async {
                          final okMsg = context.tr('settings_cp_upload_ok');
                          final failMsg = context.tr('common_op_failed');
                          setState(() {
                            _cpUploadingPlatform = platform;
                            _cpUploadProgress = 0;
                          });
                          final res = await widget.bridge.uploadClientPackage(
                            platform,
                            onProgress: (sent, total) {
                              if (!mounted || total <= 0) return;
                              setState(() => _cpUploadProgress = sent / total);
                            },
                          );
                          if (!mounted) return;
                          setState(() {
                            _cpUploadingPlatform = null;
                            _cpUploadProgress = 0;
                          });
                          if (res != null && res['ok'] == true) {
                            setState(() => _cpStatus = res);
                            _snack(okMsg);
                          } else if (res != null) {
                            _snack((res['error'] ?? failMsg).toString());
                          }
                        },
                  icon: const Icon(Icons.upload_file_outlined, size: 16),
                  label: Text(context.tr('settings_cp_upload')),
                ),
                OutlinedButton.icon(
                  onPressed: (_cpBusy || src == null || patching)
                      ? null
                      : () async {
                          final startedMsg = context.tr('settings_cp_patch_started');
                          setState(() => _cpBusy = true);
                          final res = await widget.bridge.triggerClientPatch(
                            platform: platform,
                            force: true,
                          );
                          if (!mounted) return;
                          setState(() {
                            _cpBusy = false;
                            if (res != null) _cpStatus = res;
                          });
                          _snack(startedMsg);
                        },
                  icon: const Icon(Icons.build_circle_outlined, size: 16),
                  label: Text(context.tr('settings_cp_repatch')),
                ),
                if (ready)
                  OutlinedButton.icon(
                    onPressed: () {
                      final dlUrl = (info['download_url'] ?? '/_player/public/clients/$platform').toString();
                      widget.bridge.openDownloadUrl('${widget.bridge.baseUrl}$dlUrl');
                    },
                    icon: const Icon(Icons.download_outlined, size: 16),
                    label: Text(context.tr('settings_cp_download')),
                  ),
                if (src != null || ready)
                  TextButton.icon(
                    onPressed: _cpBusy
                        ? null
                        : () async {
                            final deletedMsg = context.tr('settings_cp_deleted');
                            setState(() => _cpBusy = true);
                            final ok = await widget.bridge.deleteClientPackage(platform);
                            if (!mounted) return;
                            setState(() => _cpBusy = false);
                            if (ok) {
                              await _refreshClientPackages();
                              _snack(deletedMsg);
                            }
                          },
                    icon: Icon(Icons.delete_outline, size: 16, color: cs.error),
                    label: Text(
                      context.tr('settings_cp_delete'),
                      style: TextStyle(color: cs.error),
                    ),
                  ),
              ],
            ),
          ],
        ),
      );
    }

    return ExpansionTile(
      initiallyExpanded: false,
      shape: const Border(),
      collapsedShape: const Border(),
      tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      title: _buildExpansionHeader(
        context,
        icon: Icons.install_mobile_outlined,
        title: context.tr('settings_cp_header'),
        badge: _cpEnabled ? 'ON' : 'OFF',
        active: _cpEnabled,
      ),
      childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
      children: [
        _m3eSwitchGroup(context, [
          _m3eSwitchItem(
            icon: Icons.install_mobile_outlined,
            title: context.tr('settings_cp_enable'),
            value: _cpEnabled,
            onChanged: (v) => setState(() => _cpEnabled = v),
          ),
          _m3eSwitchItem(
            icon: Icons.autorenew_outlined,
            title: context.tr('settings_cp_auto_start'),
            value: _cpAutoStart,
            onChanged: (v) => setState(() => _cpAutoStart = v),
          ),
          _m3eSwitchItem(
            icon: Icons.lock_outline,
            title: context.tr('settings_cp_require_login'),
            value: _cpRequireLogin,
            onChanged: (v) => setState(() => _cpRequireLogin = v),
          ),
        ]),
        const SizedBox(height: 12),
        ResponsiveFormRow(
          mobileColumns: 1,
          children: [
            TextField(
              controller: _cpApiUrlCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_cp_api_url'),
                hintText: resolvedApi.isNotEmpty ? resolvedApi : 'https://sirius.example.com',
                prefixIcon: const Icon(Icons.link_outlined, size: 20),
              ),
            ),
            TextField(
              controller: _cpSupportUrlCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_cp_support_url'),
                hintText: 'https://sirius.example.com',
                prefixIcon: const Icon(Icons.support_agent_outlined, size: 20),
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        ResponsiveFormRow(
          mobileColumns: 1,
          children: [
            TextField(
              controller: _cpOriginalsDirCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_cp_originals_dir'),
                hintText: (_cpStatus?['originals_dir'] ?? '').toString(),
                prefixIcon: const Icon(Icons.folder_outlined, size: 20),
              ),
            ),
            TextField(
              controller: _cpPrefixCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_cp_prefix'),
                hintText: 'Sirius',
                prefixIcon: const Icon(Icons.drive_file_rename_outline, size: 20),
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        Row(
          children: [
            Expanded(
              child: Text(
                resolvedApi.isNotEmpty ? 'Target API: $resolvedApi' : '',
                style: tt.labelSmall?.copyWith(color: cs.onSurfaceVariant),
              ),
            ),
            TextButton.icon(
              onPressed: _refreshClientPackages,
              icon: const Icon(Icons.refresh, size: 16),
              label: Text(context.tr('common_refresh')),
            ),
          ],
        ),
        const SizedBox(height: 8),
        ResponsiveFormRow(
          mobileColumns: 1,
          children: [
            buildPlatformCard('android', 'Android (XAPK / APK)', Icons.android_rounded, androidInfo),
            buildPlatformCard('ios', 'iOS (IPA)', Icons.apple_rounded, iosInfo),
          ],
        ),
      ],
    );
  }

  Widget _buildSensitiveWordsTile(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final stats = (_swData?['stats'] as Map<String, dynamic>?) ?? {};
    final lexiconSource = (stats['lexicon_source'] ?? 'konsheng/Sensitive-lexicon (MIT)').toString();
    final customWords = (_swData?['custom_words'] as List<dynamic>? ?? []).map((e) => e.toString()).toList();
    final whitelistWords = (_swData?['whitelist_words'] as List<dynamic>? ?? []).map((e) => e.toString()).toList();
    final filePath = (_swData?['file_path'] ?? '').toString();
    final builtinCount = stats['builtin_count'] ?? 0;
    final fileCount = stats['external_file_count'] ?? _swData?['file_words_count'] ?? 0;

    return ExpansionTile(
      initiallyExpanded: false,
      shape: const Border(),
      collapsedShape: const Border(),
      tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      title: _buildExpansionHeader(
        context,
        icon: Icons.shield_outlined,
        title: context.tr('sw_title'),
        badge: _swEnabled ? context.tr('sw_status_on') : context.tr('sw_status_off'),
        active: _swEnabled,
      ),
      childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
      children: [
        Row(
          children: [
            Expanded(
              child: Align(
                alignment: Alignment.centerLeft,
                child: InlineBadge(
                  icon: Icons.menu_book_outlined,
                  label: lexiconSource,
                  backgroundColor: cs.surfaceContainerHigh,
                  foregroundColor: cs.onSurfaceVariant,
                ),
              ),
            ),
            IconButton(
              tooltip: context.tr('sw_reload_btn'),
              onPressed: _swBusy
                  ? null
                  : () async {
                      final savedMsg = context.tr('common_saved');
                      await widget.bridge.reloadSensitiveWords();
                      await _refreshSensitiveWords();
                      if (mounted) _snack(savedMsg);
                    },
              icon: const Icon(Icons.refresh, size: 18),
            ),
          ],
        ),
        const SizedBox(height: 8),
        _m3eSwitchGroup(context, [
          _m3eSwitchItem(
            icon: Icons.shield_outlined,
            title: context.tr('sw_enable'),
            value: _swEnabled,
            onChanged: _swBusy ? null : (v) => _saveSensitiveWordPolicy(enabled: v),
          ),
          _m3eSwitchItem(
            icon: Icons.translate,
            title: context.tr('sw_builtin_cn'),
            value: _swBuiltinCn,
            onChanged: _swBusy ? null : (v) => _saveSensitiveWordPolicy(builtinCn: v),
          ),
        ]),
        const SizedBox(height: 12),
        _m3eSubLabel(context, Icons.rule_outlined, context.tr('sw_action_label')),
        const SizedBox(height: 8),
        SizedBox(
          width: double.infinity,
          child: SegmentedButton<String>(
            showSelectedIcon: true,
            segments: [
              ButtonSegment(value: 'reject', label: Text(context.tr('sw_action_reject'))),
              ButtonSegment(value: 'mask', label: Text(context.tr('sw_action_mask'))),
            ],
            selected: {_swAction},
            onSelectionChanged: _swBusy
                ? null
                : (s) {
                    if (s.first != _swAction) {
                      _saveSensitiveWordPolicy(action: s.first);
                    }
                  },
          ),
        ),
        const SizedBox(height: 12),
        MetricGrid(
          mobileColumns: 2,
          wideColumns: 4,
          items: [
            MetricItem(label: context.tr('sw_stat_builtin'), value: '$builtinCount'),
            MetricItem(label: context.tr('sw_stat_custom'), value: '${customWords.length}'),
            MetricItem(label: context.tr('sw_stat_file'), value: '$fileCount'),
            MetricItem(label: context.tr('sw_stat_whitelist'), value: '${whitelistWords.length}'),
          ],
        ),
        const SizedBox(height: 14),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _swWordCtrl,
                decoration: InputDecoration(
                  labelText: context.tr('sw_custom_input_hint'),
                  prefixIcon: const Icon(Icons.block_outlined, size: 20),
                ),
                onSubmitted: (_) {
                  final w = _swWordCtrl.text.trim();
                  if (w.isNotEmpty) {
                    _swWordCtrl.clear();
                    _mutateSwWords('custom', 'add', [w]);
                  }
                },
              ),
            ),
            const SizedBox(width: 8),
            FilledButton.tonal(
              onPressed: _swBusy
                  ? null
                  : () {
                      final w = _swWordCtrl.text.trim();
                      if (w.isEmpty) return;
                      _swWordCtrl.clear();
                      _mutateSwWords('custom', 'add', [w]);
                    },
              child: Text(context.tr('sw_add_word')),
            ),
          ],
        ),
        if (customWords.isNotEmpty) ...[
          const SizedBox(height: 8),
          Align(
            alignment: Alignment.centerLeft,
            child: Wrap(
              spacing: 6,
              runSpacing: 6,
              children: customWords.map((w) {
                return InputChip(
                  visualDensity: VisualDensity.compact,
                  label: Text(w, style: const TextStyle(fontSize: 12)),
                  onDeleted: _swBusy ? null : () => _mutateSwWords('custom', 'remove', [w]),
                );
              }).toList(),
            ),
          ),
        ],
        const SizedBox(height: 12),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _swWhiteCtrl,
                decoration: InputDecoration(
                  labelText: context.tr('sw_white_input_hint'),
                  prefixIcon: const Icon(Icons.playlist_add_check_outlined, size: 20),
                ),
                onSubmitted: (_) {
                  final w = _swWhiteCtrl.text.trim();
                  if (w.isNotEmpty) {
                    _swWhiteCtrl.clear();
                    _mutateSwWords('whitelist', 'add', [w]);
                  }
                },
              ),
            ),
            const SizedBox(width: 8),
            OutlinedButton(
              onPressed: _swBusy
                  ? null
                  : () {
                      final w = _swWhiteCtrl.text.trim();
                      if (w.isEmpty) return;
                      _swWhiteCtrl.clear();
                      _mutateSwWords('whitelist', 'add', [w]);
                    },
              child: Text(context.tr('sw_add_white')),
            ),
          ],
        ),
        if (whitelistWords.isNotEmpty) ...[
          const SizedBox(height: 8),
          Align(
            alignment: Alignment.centerLeft,
            child: Wrap(
              spacing: 6,
              runSpacing: 6,
              children: whitelistWords.map((w) {
                return InputChip(
                  visualDensity: VisualDensity.compact,
                  label: Text(w, style: const TextStyle(fontSize: 12)),
                  onDeleted: _swBusy ? null : () => _mutateSwWords('whitelist', 'remove', [w]),
                );
              }).toList(),
            ),
          ),
        ],
        const SizedBox(height: 12),
        Align(
          alignment: Alignment.centerLeft,
          child: Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              FilledButton.tonalIcon(
                onPressed: _swBusy
                    ? null
                    : () async {
                        final syncOkTmpl = context.tr('sw_synced_ok');
                        final syncFailMsg = context.tr('common_op_failed');
                        setState(() => _swBusy = true);
                        final res = await widget.bridge.syncSensitiveWordsGithub();
                        if (!mounted) return;
                        setState(() => _swBusy = false);
                        if (res?['ok'] == true) {
                          await _refreshSensitiveWords();
                          if (!mounted) return;
                          _snack(syncOkTmpl.replaceAll('{n}', '${res?['imported_words_count'] ?? 0}'));
                        } else {
                          final err = (res?['error'] ?? '').toString().trim();
                          _snack(err.isEmpty ? syncFailMsg : err);
                        }
                      },
                icon: const Icon(Icons.cloud_download_outlined, size: 16),
                label: Text(context.tr('sw_sync_github')),
              ),
              OutlinedButton.icon(
                onPressed: _swBusy ? null : _importSwTxtFile,
                icon: const Icon(Icons.upload_file, size: 16),
                label: Text(context.tr('sw_import_txt')),
              ),
              OutlinedButton.icon(
                onPressed: widget.bridge.openSensitiveWordsExport,
                icon: const Icon(Icons.download, size: 16),
                label: Text(context.tr('sw_export_txt')),
              ),
            ],
          ),
        ),
        if (filePath.isNotEmpty) ...[
          const SizedBox(height: 6),
          Align(
            alignment: Alignment.centerLeft,
            child: Text(filePath, style: Theme.of(context).textTheme.bodySmall),
          ),
        ],
        const SizedBox(height: 12),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _swTestCtrl,
                decoration: InputDecoration(
                  labelText: context.tr('sw_test_hint'),
                  prefixIcon: const Icon(Icons.science_outlined, size: 20),
                ),
              ),
            ),
            const SizedBox(width: 8),
            FilledButton.tonal(
              onPressed: _swBusy
                  ? null
                  : () async {
                      final res = await widget.bridge.testSensitiveWords(_swTestCtrl.text);
                      if (!mounted || res == null) return;
                      setState(() => _swTestResult = res);
                    },
              child: Text(context.tr('sw_test_btn')),
            ),
          ],
        ),
        if (_swTestResult != null) ...[
          const SizedBox(height: 8),
          Builder(builder: (context) {
            final hit = _swTestResult!['hit'] == true;
            final matched = (_swTestResult!['matched'] as List<dynamic>? ?? []).join(', ');
            final masked = (_swTestResult!['masked'] ?? '').toString();
            final disabledNote = (!_swEnabled || _swTestResult!['enabled'] != true)
                ? context.tr('sw_test_disabled_note')
                : '';
            return Align(
              alignment: Alignment.centerLeft,
              child: Text(
                (hit
                        ? '${context.tr('sw_test_hit')}: [$matched] -> $masked'
                        : context.tr('sw_test_clean')) +
                    disabledNote,
                style: TextStyle(
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                  color: hit ? cs.error : cs.primary,
                ),
              ),
            );
          }),
        ],
      ],
    );
  }

  Map<String, dynamic> _ensureMap(Map<String, dynamic> cfg, String key) {
    final existing = cfg[key];
    if (existing is Map<String, dynamic>) return existing;
    final created = <String, dynamic>{};
    cfg[key] = created;
    return created;
  }

  Future<void> _pickAndUploadLogo() async {
    if (_uploadingLogo) return;
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null || picked.bytes.isEmpty || !mounted) return;
    final lower = picked.name.toLowerCase();
    var ext = '.png';
    for (final cand in const ['.png', '.jpg', '.jpeg', '.webp', '.svg', '.ico']) {
      if (lower.endsWith(cand)) {
        ext = cand;
        break;
      }
    }
    setState(() => _uploadingLogo = true);
    final res = await widget.bridge.uploadStaticMedia(
      name: 'site_logo$ext',
      bytes: picked.bytes,
    );
    if (!mounted) return;
    setState(() => _uploadingLogo = false);
    if (res != null && res['ok'] == true) {
      final rawUrl = (res['url'] ?? '/static/site_logo$ext').toString().trim();
      final cacheBusted = '$rawUrl?v=${DateTime.now().millisecondsSinceEpoch}';
      setState(() => _portalLogoUrlCtrl.text = cacheBusted);
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(context.tr('settings_portal_logo_uploaded'))),
      );
    } else {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(context.tr('common_save_failed'))),
      );
    }
  }

  Future<void> _save() async {
    if (_config == null) return;
    final cfg = Map<String, dynamic>.from(_config!);
    final up = _upstreamCtrl.text.trim();
    cfg['upstream_api_url'] = up.isEmpty ? null : up;
    cfg['github_mirror'] = _ghMirrorCtrl.text.trim();
    cfg['asset_cache_max_mb'] = int.tryParse(_cacheMaxCtrl.text.trim()) ?? 512;
    cfg['maintenance_message'] = _maintMsgCtrl.text.trim();
    cfg['feature_maintenance_flags'] = _fmMask.toString();
    if (_bindAddrCtrl.text.trim().isNotEmpty) {
      cfg['bind_addr'] = _bindAddrCtrl.text.trim();
    }
    cfg['http_port'] = int.tryParse(_httpPortCtrl.text.trim()) ?? (cfg['http_port'] ?? 18080);
    cfg['https_port'] = int.tryParse(_httpsPortCtrl.text.trim()) ?? (cfg['https_port'] ?? 18443);
    cfg['realtime_port'] = int.tryParse(_rtPortCtrl.text.trim()) ?? (cfg['realtime_port'] ?? 18444);
    cfg['proxy_port'] = int.tryParse(_proxyPortCtrl.text.trim()) ?? (cfg['proxy_port'] ?? 18888);
    cfg['lan_ip_override'] = _lanIpCtrl.text.trim();
    cfg['lan_dns_port'] = int.tryParse(_lanDnsPortCtrl.text.trim()) ?? (cfg['lan_dns_port'] ?? 5354);
    if (_dnsUpstreamCtrl.text.trim().isNotEmpty) {
      cfg['dns_upstream'] = _dnsUpstreamCtrl.text.trim();
    }
    cfg['local_assets_dir'] = _localAssetsDirCtrl.text.trim();
    cfg['database_url'] = _dbKind == 'mysql' ? _dbUrlCtrl.text.trim() : '';
    if (_dataDirCtrl.text.trim().isNotEmpty) {
      cfg['data_dir'] = _dataDirCtrl.text.trim();
    }
    cfg['stamina_recovery_seconds'] =
        int.tryParse(_staminaSecCtrl.text.trim()) ?? (cfg['stamina_recovery_seconds'] ?? 300);
    if (_serverVerCtrl.text.trim().isNotEmpty) {
      cfg['server_version'] = _serverVerCtrl.text.trim();
    }
    if (_assetVerCtrl.text.trim().isNotEmpty) {
      cfg['asset_version'] = _assetVerCtrl.text.trim();
    }
    cfg['master_data_publish_timestamp'] = int.tryParse(_masterTsCtrl.text.trim()) ??
        (cfg['master_data_publish_timestamp'] ?? 0);

    if (_rtMode == 'tls_custom') {
      cfg['realtime_mode'] = {
        'mode': 'tls_custom',
        'cert_path': _certCtrl.text.trim(),
        'key_path': _keyCtrl.text.trim(),
      };
    } else if (_rtMode == 'disabled') {
      cfg['realtime_mode'] = {'mode': 'disabled'};
    } else {
      cfg['realtime_mode'] = {'mode': 'h2c'};
    }

    if (kIsWeb) {
      final constants = Map<String, dynamic>.from(_ensureMap(cfg, 'constants'));
      constants['rank_xp_per_stamina'] = double.tryParse(_rankXpCtrl.text.trim()) ?? 4.5;
      constants['lesson_star_points'] = int.tryParse(_lessonStarCtrl.text.trim()) ?? 250;
      constants['lesson_rank_xp'] = int.tryParse(_lessonXpCtrl.text.trim()) ?? 1500;
      constants['course_free_attempts'] = int.tryParse(_courseFreeCtrl.text.trim()) ?? 2;
      cfg['constants'] = constants;

      final portal = Map<String, dynamic>.from(_ensureMap(cfg, 'player_portal'));
      portal['site_title'] =
          _portalTitleCtrl.text.trim().isEmpty ? 'Sirius' : _portalTitleCtrl.text.trim();
      portal['site_logo_url'] = _portalLogoUrlCtrl.text.trim();
      portal['site_notice'] = _portalNoticeCtrl.text.trim();
      final viewerUrl = _chartViewerUrlCtrl.text.trim();
      portal['chart_viewer_url'] = viewerUrl.isEmpty
          ? 'https://teamopensirius.github.io/SiriusChartViewer/'
          : viewerUrl;
      portal['public_portal_url'] = _portalPublicUrlCtrl.text.trim();
      portal['guest_register_guide'] = _guestGuideCtrl.text.trim();
      cfg['player_portal'] = portal;
      final criwareCmd = _criwareCmdCtrl.text.trim();
      cfg['criware_converter_cmd'] = criwareCmd;

      cfg['sensitive_word_filter'] = {
        'enabled': _swEnabled,
        'action': _swAction,
        'enable_builtin_cn_lexicon': _swBuiltinCn,
      };

      final ev = Map<String, dynamic>.from(_ensureMap(cfg, 'email_verification'));
      ev['enabled'] = _emailEnabled;
      ev['require_on_register'] = _emailRequireReg;
      ev['provider'] = _emailProvider;
      ev['smtp_host'] = _emailSmtpHostCtrl.text.trim();
      ev['smtp_port'] = int.tryParse(_emailSmtpPortCtrl.text.trim()) ?? 465;
      ev['smtp_tls'] = _emailSmtpTls;
      ev['smtp_username'] = _emailSmtpUserCtrl.text.trim();
      ev['smtp_password'] = _emailSmtpPassCtrl.text;
      ev['http_endpoint'] = _emailHttpEndpointCtrl.text.trim();
      ev['http_api_key'] = _emailHttpKeyCtrl.text.trim();
      ev['from_email'] = _emailFromEmailCtrl.text.trim();
      ev['from_name'] =
          _emailFromNameCtrl.text.trim().isEmpty ? 'Sirius' : _emailFromNameCtrl.text.trim();
      final parsedDomains = _emailDomainsCtrl.text
          .split(RegExp(r'[,\s]+'))
          .map((e) => e.trim().toLowerCase())
          .where((e) => e.isNotEmpty)
          .toList();
      if (parsedDomains.isNotEmpty) {
        ev['allowed_domains'] = parsedDomains;
      }
      ev['code_ttl_seconds'] = int.tryParse(_emailTtlCtrl.text.trim()) ?? 600;
      ev['resend_cooldown_seconds'] = int.tryParse(_emailCooldownCtrl.text.trim()) ?? 60;
      ev['max_per_email_per_hour'] = int.tryParse(_emailMaxPerEmailCtrl.text.trim()) ?? 8;
      ev['max_per_ip_per_hour'] = int.tryParse(_emailMaxPerIpCtrl.text.trim()) ?? 30;
      ev['max_verify_attempts'] = int.tryParse(_emailMaxAttemptsCtrl.text.trim()) ?? 5;
      cfg['email_verification'] = ev;

      final ts = Map<String, dynamic>.from(_ensureMap(cfg, 'turnstile'));
      ts['enabled'] = _turnstileEnabled;
      ts['site_key'] = _turnstileSiteKeyCtrl.text.trim();
      ts['secret_key'] = _turnstileSecretKeyCtrl.text.trim();
      ts['expected_hostnames'] = _turnstileHostsCtrl.text
          .split(RegExp(r'[,\s]+'))
          .map((e) => e.trim().toLowerCase())
          .where((e) => e.isNotEmpty)
          .toList();
      cfg['turnstile'] = ts;

      cfg['public_api_url'] = _publicApiUrlCtrl.text.trim();
      cfg['public_realtime_url'] = _publicRtUrlCtrl.text.trim();

      final cp = Map<String, dynamic>.from(_ensureMap(cfg, 'client_patcher'));
      cp['enabled'] = _cpEnabled;
      cp['auto_patch_on_start'] = _cpAutoStart;
      cp['require_login_to_download'] = _cpRequireLogin;
      cp['api_endpoint_url'] = _cpApiUrlCtrl.text.trim();
      cp['support_url'] = _cpSupportUrlCtrl.text.trim();
      cp['originals_dir'] = _cpOriginalsDirCtrl.text.trim();
      cp['download_filename_prefix'] =
          _cpPrefixCtrl.text.trim().isEmpty ? 'Sirius' : _cpPrefixCtrl.text.trim();
      cfg['client_patcher'] = cp;
    }

    if (!kIsWeb) {
      final rf = Map<String, dynamic>.from(_ensureMap(cfg, 'remote_forward'));
      rf['api_url'] = _rfApiCtrl.text.trim();
      rf['asset_url'] = _rfAssetCtrl.text.trim();
      rf['realtime_target'] = _rfRtCtrl.text.trim();
      cfg['remote_forward'] = rf;
    }

    final ok = await widget.bridge.saveConfig(cfg);
    if (!mounted) return;
    if (ok) {
      final fresh = await widget.bridge.fetchConfig();
      if (mounted && fresh != null) {
        final freshDb = (fresh['database_url'] ?? '').toString().trim();
        setState(() {
          _config = fresh;
          _dbUrlCtrl.text = freshDb;
          _dbKind = freshDb.toLowerCase().startsWith('mysql://') ? 'mysql' : 'sqlite';
          _dataDirCtrl.text = (fresh['data_dir'] ?? '').toString();
        });
      } else {
        setState(() => _config = cfg);
      }
      if (kIsWeb) {
        final savedPortal = (fresh?['player_portal'] as Map<String, dynamic>?) ??
            (cfg['player_portal'] as Map<String, dynamic>?) ??
            {};
        final nextTitle = (savedPortal['site_title'] ?? 'Sirius').toString();
        final nextLogo = (savedPortal['site_logo_url'] ?? '').toString();
        widget.onBrandChanged?.call(nextTitle, nextLogo);
        storage.updateBrowserBrand(title: nextTitle, faviconUrl: nextLogo);
        await Future.wait([
          _refreshSensitiveWords(),
          _refreshClientPackages(),
        ]);
      }
    }
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(ok ? context.tr('common_saved') : context.tr('common_save_failed'))),
    );
  }

  String _stripStateSuffix(String raw) =>
      raw.replaceAll(RegExp(r'\s*\(\{state\}\)\s*'), '').trim();

  @override
  Widget build(BuildContext context) {
    if (_loading) {
      return const Center(child: CircularProgressIndicator());
    }
    final cfg = _config;
    if (cfg == null) {
      return Center(child: Text(context.tr('common_server_not_started')));
    }
    final cs = Theme.of(context).colorScheme;
    final constants = (cfg['constants'] as Map<String, dynamic>?) ?? {};
    final portal = (cfg['player_portal'] as Map<String, dynamic>?) ?? {};
    final rf = (cfg['remote_forward'] as Map<String, dynamic>?) ?? {};

    final secondaryTiles = <Widget>[
      _buildDatabaseTile(context),
      if (kIsWeb) _buildClientPatcherTile(context),
      if (kIsWeb) _buildEmailVerificationTile(context),
      if (kIsWeb) _buildTurnstileTile(context),
      if (!kIsWeb)
        ExpansionTile(
          initiallyExpanded: false,
          shape: const Border(),
          collapsedShape: const Border(),
          tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
          title: _buildExpansionHeader(
            context,
            icon: Icons.alt_route_outlined,
            title: _stripStateSuffix(context.tr('settings_rf_header')),
            badge: rf['enabled'] == true ? context.tr('settings_rf_on') : context.tr('dash_route_local'),
            active: rf['enabled'] == true,
          ),
          children: [
            _m3eSwitchGroup(context, [
              _m3eSwitchItem(
                icon: Icons.alt_route_outlined,
                title: context.tr('settings_rf_enable'),
                value: rf['enabled'] == true,
                onChanged: (v) {
                  setState(() {
                    final m = Map<String, dynamic>.from(rf);
                    m['enabled'] = v;
                    cfg['remote_forward'] = m;
                  });
                },
              ),
              _m3eSwitchItem(
                icon: Icons.cloud_download_outlined,
                title: context.tr('dash_rf_fwd_assets'),
                value: rf['forward_assets'] != false,
                onChanged: (v) {
                  setState(() {
                    final m = Map<String, dynamic>.from(rf);
                    m['forward_assets'] = v;
                    cfg['remote_forward'] = m;
                  });
                },
              ),
              _m3eSwitchItem(
                icon: Icons.bolt,
                title: context.tr('dash_rf_fwd_rt'),
                value: rf['forward_realtime'] != false,
                onChanged: (v) {
                  setState(() {
                    final m = Map<String, dynamic>.from(rf);
                    m['forward_realtime'] = v;
                    cfg['remote_forward'] = m;
                  });
                },
              ),
              _m3eSwitchItem(
                icon: Icons.gpp_maybe_outlined,
                title: context.tr('dash_rf_insecure_tls'),
                value: rf['allow_insecure_tls'] != false,
                onChanged: (v) {
                  setState(() {
                    final m = Map<String, dynamic>.from(rf);
                    m['allow_insecure_tls'] = v;
                    cfg['remote_forward'] = m;
                  });
                },
              ),
            ]),
            const SizedBox(height: 12),
            TextField(
              controller: _rfApiCtrl,
              decoration: InputDecoration(
                labelText: context.tr('dash_rf_api_url'),
                hintText: 'https://example.com:18443',
              ),
            ),
            const SizedBox(height: 8),
            TextField(
              controller: _rfAssetCtrl,
              decoration: InputDecoration(labelText: context.tr('dash_rf_asset_url')),
            ),
            const SizedBox(height: 8),
            TextField(
              controller: _rfRtCtrl,
              decoration: InputDecoration(labelText: context.tr('dash_rf_rt_target')),
            ),
            const SizedBox(height: 8),
            if (_rfTestStatus != null) ...[
              const SizedBox(height: 6),
              Align(
                alignment: Alignment.centerLeft,
                child: Text(_rfTestStatus!, style: const TextStyle(fontSize: 12)),
              ),
            ],
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerLeft,
              child: OutlinedButton.icon(
                onPressed: _rfTesting
                    ? null
                    : () async {
                        final url = _rfApiCtrl.text.trim();
                        if (url.isEmpty) return;
                        setState(() {
                          _rfTesting = true;
                          _rfTestStatus = null;
                        });
                        final res = await widget.bridge.testRemoteForward(
                          apiUrl: url,
                          allowInsecureTls: rf['allow_insecure_tls'] != false,
                        );
                        if (!context.mounted) return;
                        setState(() {
                          _rfTesting = false;
                          _rfTestStatus = res?['ok'] == true
                              ? context.trFmt('dash_rf_conn_ok', {
                                  'ms': res?['latency_ms'] ?? 0,
                                  'status': res?['status'] ?? 200,
                                })
                              : context.trFmt('dash_rf_conn_fail', {
                                  'err': res?['error'] ?? context.tr('dash_rf_cannot_connect'),
                                });
                        });
                      },
                icon: const Icon(Icons.network_check, size: 16),
                label: Text(_rfTesting ? context.tr('common_testing') : context.tr('dash_rf_test_conn')),
              ),
            ),
          ],
        ),
      if (kIsWeb) ...[
        ExpansionTile(
          initiallyExpanded: false,
          shape: const Border(),
          collapsedShape: const Border(),
          tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
          title: _buildExpansionHeader(
            context,
            icon: Icons.construction_outlined,
            title: _stripStateSuffix(context.tr('settings_maint_header')),
            badge: cfg['maintenance'] == true
                ? context.tr('settings_maint_global')
                : (_fmMask == 0 ? context.tr('settings_maint_normal') : 'Flags=$_fmMask'),
            danger: cfg['maintenance'] == true || _fmMask != 0,
          ),
          childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
          children: [
            _m3eSwitchGroup(context, [
              _m3eSwitchItem(
                icon: Icons.construction_outlined,
                title: context.tr('settings_maint_global'),
                value: cfg['maintenance'] == true,
                onChanged: (v) => setState(() => cfg['maintenance'] = v),
              ),
            ]),
            const SizedBox(height: 12),
            TextField(
              controller: _maintMsgCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_maint_msg'),
                prefixIcon: const Icon(Icons.campaign_outlined, size: 20),
              ),
            ),
            const SizedBox(height: 14),
            _m3eSubLabel(
              context,
              Icons.tune,
              context.trFmt('settings_maint_scopes', {'mask': _fmMask}),
            ),
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerLeft,
              child: Wrap(
                spacing: 6,
                runSpacing: 6,
                children: kFeatureMaintenanceScopes.map((scope) {
                  final bit = 1 << (scope - 1);
                  final selected = (_fmMask & bit) != 0;
                  return FilterChip(
                    showCheckmark: false,
                    avatar: Icon(
                      selected ? Icons.block : Icons.check_circle_outline,
                      size: 16,
                      color: selected ? cs.onErrorContainer : cs.onSurfaceVariant,
                    ),
                    selectedColor: cs.errorContainer,
                    side: selected ? BorderSide(color: cs.error.withValues(alpha: 0.45)) : null,
                    label: Text(
                      context.tr('fm_scope_$scope'),
                      style: TextStyle(
                        fontSize: 12,
                        color: selected ? cs.onErrorContainer : null,
                        decoration: selected ? TextDecoration.lineThrough : null,
                      ),
                    ),
                    selected: selected,
                    onSelected: (v) {
                      setState(() {
                        if (v) {
                          _fmMask |= bit;
                        } else {
                          _fmMask &= ~bit;
                        }
                      });
                    },
                  );
                }).toList(),
              ),
            ),
          ],
        ),
        ExpansionTile(
          initiallyExpanded: false,
          shape: const Border(),
          collapsedShape: const Border(),
          tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
          title: _buildExpansionHeader(
            context,
            icon: Icons.tune_outlined,
            title: context.tr('settings_constants_header'),
            badge: constants['unlimited_attempts'] == true
                ? context.tr('settings_const_unlimited')
                : '${_rankXpCtrl.text.trim().isEmpty ? '4.5' : _rankXpCtrl.text.trim()}x',
            active: constants['unlimited_attempts'] == true,
          ),
          childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
          children: [
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(
                  controller: _rankXpCtrl,
                  keyboardType: const TextInputType.numberWithOptions(decimal: true),
                  decoration: InputDecoration(
                    labelText: context.tr('settings_const_rank_xp'),
                    prefixIcon: const Icon(Icons.trending_up, size: 20),
                  ),
                ),
                TextField(
                  controller: _staminaSecCtrl,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_stamina_sec'),
                    prefixIcon: const Icon(Icons.battery_charging_full, size: 20),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(
                  controller: _lessonStarCtrl,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_const_lesson_star'),
                    prefixIcon: const Icon(Icons.star_outline, size: 20),
                  ),
                ),
                TextField(
                  controller: _lessonXpCtrl,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_const_lesson_xp'),
                    prefixIcon: const Icon(Icons.school_outlined, size: 20),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(
                  controller: _courseFreeCtrl,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_const_course_free'),
                    prefixIcon: const Icon(Icons.confirmation_number_outlined, size: 20),
                  ),
                ),
                TextField(
                  controller: _masterTsCtrl,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_master_ts'),
                    prefixIcon: const Icon(Icons.schedule, size: 20),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(
                  controller: _serverVerCtrl,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_server_ver'),
                    prefixIcon: const Icon(Icons.tag, size: 20),
                  ),
                ),
                TextField(
                  controller: _assetVerCtrl,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_asset_ver'),
                    prefixIcon: const Icon(Icons.inventory_2_outlined, size: 20),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 14),
            _m3eSwitchGroup(context, [
              _m3eSwitchItem(
                icon: Icons.library_music_outlined,
                title: context.tr('settings_unlock_all_music'),
                value: cfg['unlock_all_music'] == true,
                onChanged: (v) => setState(() => cfg['unlock_all_music'] = v),
              ),
              _m3eSwitchItem(
                icon: Icons.confirmation_number_outlined,
                title: context.tr('settings_grant_tickets'),
                value: cfg['grant_music_tickets'] == true,
                onChanged: (v) => setState(() => cfg['grant_music_tickets'] = v),
              ),
              _m3eSwitchItem(
                icon: Icons.card_membership_outlined,
                title: context.tr('settings_const_waive_course'),
                value: constants['waive_missing_course_tickets'] != false,
                onChanged: (v) {
                  setState(() {
                    final m = Map<String, dynamic>.from(constants);
                    m['waive_missing_course_tickets'] = v;
                    cfg['constants'] = m;
                  });
                },
              ),
              _m3eSwitchItem(
                icon: Icons.all_inclusive,
                title: context.tr('settings_const_unlimited'),
                value: constants['unlimited_attempts'] == true,
                onChanged: (v) {
                  setState(() {
                    final m = Map<String, dynamic>.from(constants);
                    m['unlimited_attempts'] = v;
                    cfg['constants'] = m;
                  });
                },
              ),
            ]),
          ],
        ),
        ExpansionTile(
          initiallyExpanded: false,
          shape: const Border(),
          collapsedShape: const Border(),
          tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
          title: _buildExpansionHeader(
            context,
            icon: Icons.public_outlined,
            title: context.tr('settings_portal_header'),
            badge: (portal['enabled'] ?? true) == true ? context.tr('common_enabled') : context.tr('common_disabled'),
            active: (portal['enabled'] ?? true) == true,
          ),
          childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
          children: [
            TextField(
              controller: _portalTitleCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_portal_title'),
                prefixIcon: const Icon(Icons.title, size: 20),
              ),
            ),
            const SizedBox(height: 12),
            Row(
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [
                SiteLogoWidget(
                  logoUrl: _portalLogoUrlCtrl.text.trim(),
                  size: 42,
                  borderRadius: 10,
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: TextField(
                    controller: _portalLogoUrlCtrl,
                    onChanged: (_) => setState(() {}),
                    decoration: InputDecoration(
                      labelText: context.tr('settings_portal_logo_url'),
                      hintText: context.tr('settings_portal_logo_hint'),
                      prefixIcon: const Icon(Icons.image_outlined, size: 20),
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                FilledButton.tonalIcon(
                  style: FilledButton.styleFrom(
                    minimumSize: const Size(0, 44),
                    padding: const EdgeInsets.symmetric(horizontal: 12),
                  ),
                  onPressed: _uploadingLogo ? null : _pickAndUploadLogo,
                  icon: _uploadingLogo
                      ? const SizedBox(
                          width: 14,
                          height: 14,
                          child: CircularProgressIndicator(strokeWidth: 2),
                        )
                      : const Icon(Icons.upload_file_outlined, size: 18),
                  label: Text(context.tr('settings_portal_logo_upload')),
                ),
                const SizedBox(width: 4),
                IconButton(
                  tooltip: context.tr('settings_portal_logo_reset'),
                  onPressed: _portalLogoUrlCtrl.text.trim().isEmpty
                      ? null
                      : () => setState(() => _portalLogoUrlCtrl.clear()),
                  icon: const Icon(Icons.restart_alt, size: 20),
                ),
              ],
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _portalNoticeCtrl,
              maxLines: 2,
              decoration: InputDecoration(
                labelText: context.tr('settings_portal_notice'),
                prefixIcon: const Icon(Icons.campaign_outlined, size: 20),
              ),
            ),
            const SizedBox(height: 12),
            ResponsiveFormRow(
              mobileColumns: 1,
              children: [
                TextField(
                  controller: _chartViewerUrlCtrl,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_chart_viewer_url'),
                    hintText: 'https://teamopensirius.github.io/SiriusChartViewer/',
                    prefixIcon: const Icon(Icons.music_video_outlined, size: 20),
                  ),
                ),
                TextField(
                  controller: _portalPublicUrlCtrl,
                  decoration: InputDecoration(
                    labelText: context.tr('settings_portal_public_url'),
                    hintText: 'https://sirius.hoshino.games',
                    prefixIcon: const Icon(Icons.link_outlined, size: 20),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _guestGuideCtrl,
              maxLines: 3,
              decoration: InputDecoration(
                labelText: context.tr('settings_portal_guest_guide'),
                hintText: '{portal_url}',
                prefixIcon: const Icon(Icons.help_outline, size: 20),
              ),
            ),
            const SizedBox(height: 12),
            _m3eSwitchGroup(context, [
              for (final item in const [
                ('enabled', 'settings_portal_enabled', true, Icons.public_outlined),
                ('allow_web_registration', 'settings_portal_reg', true, Icons.person_add_outlined),
                ('allow_chart_submissions', 'settings_portal_chart_sub', true, Icons.music_note_outlined),
                ('auto_approve_custom_charts', 'settings_portal_auto_approve', false, Icons.check_circle_outline),
                ('allow_self_unlock_all_music', 'settings_portal_self_unlock', false, Icons.library_music_outlined),
                ('allow_self_grant_resources', 'settings_portal_self_grant', false, Icons.card_giftcard_outlined),
                ('allow_self_max_enhance', 'settings_portal_self_max', false, Icons.auto_awesome_outlined),
              ])
                _m3eSwitchItem(
                  icon: item.$4,
                  title: context.tr(item.$2),
                  value: (portal[item.$1] ?? item.$3) == true,
                  onChanged: (v) {
                    setState(() {
                      final m = Map<String, dynamic>.from(portal);
                      m[item.$1] = v;
                      cfg['player_portal'] = m;
                    });
                  },
                ),
            ]),
          ],
        ),
        _buildSensitiveWordsTile(context),
      ],
    ];

    return Scaffold(
      backgroundColor: Colors.transparent,
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _save,
        icon: const Icon(Icons.save),
        label: Text(context.tr('common_save')),
      ),
      body: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
        children: [
          ExpressiveListGroup(
            children: [
              ExpansionTile(
                initiallyExpanded: false,
                shape: const Border(),
                collapsedShape: const Border(),
                tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
                title: _buildExpansionHeader(
                  context,
                  icon: Icons.dns_outlined,
                  title: context.tr('settings_server'),
                  badge: '$_rtMode · ${_cacheMaxCtrl.text.trim().isEmpty ? '512' : _cacheMaxCtrl.text.trim()} MB',
                  active: true,
                ),
                childrenPadding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
                children: [
                  _m3eSubLabel(
                    context,
                    Icons.bolt,
                    'Realtime',
                    trailing: InlineBadge(
                      label: _rtMode,
                      backgroundColor: _rtMode == 'disabled' ? cs.surfaceContainerHighest : cs.primaryContainer,
                      foregroundColor: _rtMode == 'disabled' ? cs.onSurfaceVariant : cs.onPrimaryContainer,
                    ),
                  ),
                  const SizedBox(height: 8),
                  SizedBox(
                    width: double.infinity,
                    child: SegmentedButton<String>(
                      showSelectedIcon: true,
                      segments: [
                        const ButtonSegment(value: 'h2c', label: Text('h2c')),
                        ButtonSegment(value: 'tls_custom', label: Text(context.tr('settings_tls_cert'))),
                        ButtonSegment(value: 'disabled', label: Text(context.tr('settings_disabled'))),
                      ],
                      selected: {_rtMode},
                      onSelectionChanged: (s) => setState(() => _rtMode = s.first),
                    ),
                  ),
                  if (_rtMode == 'tls_custom') ...[
                    const SizedBox(height: 12),
                    ResponsiveFormRow(
                      mobileColumns: 1,
                      children: [
                        TextField(
                          controller: _certCtrl,
                          decoration: const InputDecoration(
                            labelText: 'Cert PEM Path',
                            prefixIcon: Icon(Icons.description_outlined, size: 20),
                          ),
                        ),
                        TextField(
                          controller: _keyCtrl,
                          decoration: const InputDecoration(
                            labelText: 'Key PEM Path',
                            prefixIcon: Icon(Icons.vpn_key_outlined, size: 20),
                          ),
                        ),
                      ],
                    ),
                  ],
                  const SizedBox(height: 14),
                  _m3eSwitchGroup(context, [
                    if (!kIsWeb) ...[
                      _m3eSwitchItem(
                        icon: Icons.library_music_outlined,
                        title: context.tr('settings_unlock_all_music'),
                        value: cfg['unlock_all_music'] == true,
                        onChanged: (v) => setState(() => cfg['unlock_all_music'] = v),
                      ),
                      _m3eSwitchItem(
                        icon: Icons.confirmation_number_outlined,
                        title: context.tr('settings_grant_tickets'),
                        value: cfg['grant_music_tickets'] == true,
                        onChanged: (v) => setState(() => cfg['grant_music_tickets'] = v),
                      ),
                    ],
                    if (kIsWeb)
                      _m3eSwitchItem(
                        icon: Icons.person_off_outlined,
                        title: context.tr('settings_require_web_takeover'),
                        value: cfg['require_web_takeover_login'] == true,
                        onChanged: (v) => setState(() => cfg['require_web_takeover_login'] = v),
                      ),
                    _m3eSwitchItem(
                      icon: Icons.folder_open_outlined,
                      title: context.tr('settings_disable_zip'),
                      value: cfg['disable_zip_streaming'] == true,
                      onChanged: (v) => setState(() => cfg['disable_zip_streaming'] = v),
                    ),
                    _m3eSwitchItem(
                      icon: Icons.lan_outlined,
                      title: context.tr('settings_lan_enable'),
                      value: cfg['lan_enabled'] == true,
                      onChanged: (v) => setState(() => cfg['lan_enabled'] = v),
                    ),
                    if (!kIsWeb) ...[
                      _m3eSwitchItem(
                        icon: Icons.vpn_lock_outlined,
                        title: context.tr('settings_per_app_vpn'),
                        value: cfg['per_app_vpn'] != false,
                        onChanged: (v) => setState(() => cfg['per_app_vpn'] = v),
                      ),
                      _m3eSwitchItem(
                        icon: Icons.power_settings_new,
                        title: context.tr('dash_auto_vpn'),
                        value: cfg['auto_start_vpn'] == true,
                        onChanged: (v) => setState(() => cfg['auto_start_vpn'] = v),
                      ),
                    ],
                  ]),
                  const SizedBox(height: 16),
                  ResponsiveFormRow(
                    mobileColumns: 1,
                    children: [
                      TextField(
                        controller: _cacheMaxCtrl,
                        keyboardType: TextInputType.number,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_cache_max'),
                          prefixIcon: const Icon(Icons.storage_outlined, size: 20),
                        ),
                      ),
                      TextField(
                        controller: _ghMirrorCtrl,
                        decoration: InputDecoration(
                          labelText: context.tr('assets_gh_mirror'),
                          hintText: 'https://gh-proxy.com/',
                          prefixIcon: const Icon(Icons.public_outlined, size: 20),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  if (kIsWeb) ...[
                    ResponsiveFormRow(
                      mobileColumns: 1,
                      children: [
                        TextField(
                          controller: _publicApiUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_api_url'),
                            hintText: 'https://sirius.example.com',
                            prefixIcon: const Icon(Icons.api_outlined, size: 20),
                          ),
                        ),
                        TextField(
                          controller: _publicRtUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_rt_url'),
                            hintText: 'https://rt.sirius.example.com:8443',
                            prefixIcon: const Icon(Icons.bolt, size: 20),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                  ],
                  ResponsiveFormRow(
                    mobileColumns: 1,
                    children: [
                      TextField(
                        controller: _upstreamCtrl,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_upstream_url'),
                          prefixIcon: const Icon(Icons.link_outlined, size: 20),
                        ),
                      ),
                      if (kIsWeb)
                        TextField(
                          controller: _criwareCmdCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_criware_cmd'),
                            hintText: 'criatomencd /path/to/input.wav {out}',
                            prefixIcon: const Icon(Icons.terminal_outlined, size: 20),
                          ),
                        ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  if (kIsWeb) ...[
                    ResponsiveFormRow(
                      mobileColumns: 1,
                      children: [
                        TextField(
                          controller: _publicApiUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_api_url'),
                            hintText: 'https://sirius.example.com',
                            prefixIcon: const Icon(Icons.api_outlined, size: 20),
                          ),
                        ),
                        TextField(
                          controller: _publicRtUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_rt_url'),
                            hintText: 'https://rt.sirius.example.com:8443',
                            prefixIcon: const Icon(Icons.bolt, size: 20),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                  ],
                  ResponsiveFormRow(
                    mobileColumns: 1,
                    children: [
                      TextField(
                        controller: _localAssetsDirCtrl,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_local_assets_dir'),
                          prefixIcon: const Icon(Icons.folder_outlined, size: 20),
                        ),
                      ),
                      TextField(
                        controller: _dnsUpstreamCtrl,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_dns_upstream'),
                          prefixIcon: const Icon(Icons.dns_outlined, size: 20),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  if (kIsWeb) ...[
                    ResponsiveFormRow(
                      mobileColumns: 1,
                      children: [
                        TextField(
                          controller: _publicApiUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_api_url'),
                            hintText: 'https://sirius.example.com',
                            prefixIcon: const Icon(Icons.api_outlined, size: 20),
                          ),
                        ),
                        TextField(
                          controller: _publicRtUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_rt_url'),
                            hintText: 'https://rt.sirius.example.com:8443',
                            prefixIcon: const Icon(Icons.bolt, size: 20),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                  ],
                  ResponsiveFormRow(
                    mobileColumns: 1,
                    children: [
                      TextField(
                        controller: _lanIpCtrl,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_lan_ip'),
                          prefixIcon: const Icon(Icons.router_outlined, size: 20),
                        ),
                      ),
                      TextField(
                        controller: _lanDnsPortCtrl,
                        keyboardType: TextInputType.number,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_lan_dns_port'),
                          prefixIcon: const Icon(Icons.numbers, size: 20),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  if (kIsWeb) ...[
                    ResponsiveFormRow(
                      mobileColumns: 1,
                      children: [
                        TextField(
                          controller: _publicApiUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_api_url'),
                            hintText: 'https://sirius.example.com',
                            prefixIcon: const Icon(Icons.api_outlined, size: 20),
                          ),
                        ),
                        TextField(
                          controller: _publicRtUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_rt_url'),
                            hintText: 'https://rt.sirius.example.com:8443',
                            prefixIcon: const Icon(Icons.bolt, size: 20),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                  ],
                  ResponsiveFormRow(
                    mobileColumns: 1,
                    children: [
                      TextField(
                        controller: _bindAddrCtrl,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_bind_addr'),
                          prefixIcon: const Icon(Icons.settings_ethernet, size: 20),
                        ),
                      ),
                      TextField(
                        controller: _httpPortCtrl,
                        keyboardType: TextInputType.number,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_http_port'),
                          prefixIcon: const Icon(Icons.http, size: 20),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  if (kIsWeb) ...[
                    ResponsiveFormRow(
                      mobileColumns: 1,
                      children: [
                        TextField(
                          controller: _publicApiUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_api_url'),
                            hintText: 'https://sirius.example.com',
                            prefixIcon: const Icon(Icons.api_outlined, size: 20),
                          ),
                        ),
                        TextField(
                          controller: _publicRtUrlCtrl,
                          decoration: InputDecoration(
                            labelText: context.tr('settings_public_rt_url'),
                            hintText: 'https://rt.sirius.example.com:8443',
                            prefixIcon: const Icon(Icons.bolt, size: 20),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                  ],
                  ResponsiveFormRow(
                    mobileColumns: 2,
                    children: [
                      TextField(
                        controller: _httpsPortCtrl,
                        keyboardType: TextInputType.number,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_https_port'),
                          prefixIcon: const Icon(Icons.https, size: 20),
                        ),
                      ),
                      TextField(
                        controller: _rtPortCtrl,
                        keyboardType: TextInputType.number,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_rt_port'),
                          prefixIcon: const Icon(Icons.bolt, size: 20),
                        ),
                      ),
                      TextField(
                        controller: _proxyPortCtrl,
                        keyboardType: TextInputType.number,
                        decoration: InputDecoration(
                          labelText: context.tr('settings_proxy_port'),
                          prefixIcon: const Icon(Icons.swap_horiz, size: 20),
                        ),
                      ),
                    ],
                  ),
                ],
              ),
              ...secondaryTiles,
            ],
          ),
        ],
      ),
    );
  }
}
