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

  // GameConstants controllers (Web Admin)
  final _rankXpCtrl = TextEditingController(text: '4.5');
  final _lessonStarCtrl = TextEditingController(text: '250');
  final _lessonXpCtrl = TextEditingController(text: '1500');
  final _courseFreeCtrl = TextEditingController(text: '2');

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
    _rankXpCtrl.dispose();
    _lessonStarCtrl.dispose();
    _lessonXpCtrl.dispose();
    _courseFreeCtrl.dispose();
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
    });
    if (kIsWeb) {
      await _refreshSensitiveWords();
    }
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
        SwitchListTile(
          contentPadding: EdgeInsets.zero,
          title: Text(context.tr('sw_enable')),
          value: _swEnabled,
          onChanged: _swBusy ? null : (v) => _saveSensitiveWordPolicy(enabled: v),
        ),
        SwitchListTile(
          contentPadding: EdgeInsets.zero,
          title: Text(context.tr('sw_builtin_cn')),
          value: _swBuiltinCn,
          onChanged: _swBusy ? null : (v) => _saveSensitiveWordPolicy(builtinCn: v),
        ),
        const SizedBox(height: 6),
        DropdownButtonFormField<String>(
          key: ValueKey('sw_action_$_swAction'),
          initialValue: _swAction,
          decoration: InputDecoration(labelText: context.tr('sw_action_label')),
          items: [
            DropdownMenuItem(value: 'reject', child: Text(context.tr('sw_action_reject'))),
            DropdownMenuItem(value: 'mask', child: Text(context.tr('sw_action_mask'))),
          ],
          onChanged: _swBusy
              ? null
              : (v) {
                  if (v != null && v != _swAction) {
                    _saveSensitiveWordPolicy(action: v);
                  }
                },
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
        const Divider(height: 20),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _swWordCtrl,
                decoration: InputDecoration(labelText: context.tr('sw_custom_input_hint')),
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
                decoration: InputDecoration(labelText: context.tr('sw_white_input_hint')),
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
        const Divider(height: 20),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _swTestCtrl,
                decoration: InputDecoration(labelText: context.tr('sw_test_hint')),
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
        setState(() => _config = fresh);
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
        await _refreshSensitiveWords();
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
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(context.tr('settings_rf_enable')),
              value: rf['enabled'] == true,
              onChanged: (v) {
                setState(() {
                  final m = Map<String, dynamic>.from(rf);
                  m['enabled'] = v;
                  cfg['remote_forward'] = m;
                });
              },
            ),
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
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(context.tr('dash_rf_fwd_assets')),
              value: rf['forward_assets'] != false,
              onChanged: (v) {
                setState(() {
                  final m = Map<String, dynamic>.from(rf);
                  m['forward_assets'] = v;
                  cfg['remote_forward'] = m;
                });
              },
            ),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(context.tr('dash_rf_fwd_rt')),
              value: rf['forward_realtime'] != false,
              onChanged: (v) {
                setState(() {
                  final m = Map<String, dynamic>.from(rf);
                  m['forward_realtime'] = v;
                  cfg['remote_forward'] = m;
                });
              },
            ),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(context.tr('dash_rf_insecure_tls')),
              value: rf['allow_insecure_tls'] != false,
              onChanged: (v) {
                setState(() {
                  final m = Map<String, dynamic>.from(rf);
                  m['allow_insecure_tls'] = v;
                  cfg['remote_forward'] = m;
                });
              },
            ),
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
          children: [
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(context.tr('settings_maint_global')),
              value: cfg['maintenance'] == true,
              onChanged: (v) => setState(() => cfg['maintenance'] = v),
            ),
            TextField(
              controller: _maintMsgCtrl,
              decoration: InputDecoration(labelText: context.tr('settings_maint_msg')),
            ),
            const SizedBox(height: 10),
            Align(
              alignment: Alignment.centerLeft,
              child: Text(
                context.trFmt('settings_maint_scopes', {'mask': _fmMask}),
                style: Theme.of(context).textTheme.labelMedium,
              ),
            ),
            const SizedBox(height: 6),
            Align(
              alignment: Alignment.centerLeft,
              child: Wrap(
                spacing: 6,
                runSpacing: 6,
                children: kFeatureMaintenanceScopes.map((scope) {
                  final bit = 1 << (scope - 1);
                  final selected = (_fmMask & bit) != 0;
                  return FilterChip(
                    label: Text(context.tr('fm_scope_$scope'), style: const TextStyle(fontSize: 12)),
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
          children: [
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(
                  controller: _rankXpCtrl,
                  keyboardType: const TextInputType.numberWithOptions(decimal: true),
                  decoration: InputDecoration(labelText: context.tr('settings_const_rank_xp')),
                ),
                TextField(
                  controller: _courseFreeCtrl,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(labelText: context.tr('settings_const_course_free')),
                ),
              ],
            ),
            const SizedBox(height: 14),
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(
                  controller: _lessonStarCtrl,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(labelText: context.tr('settings_const_lesson_star')),
                ),
                TextField(
                  controller: _lessonXpCtrl,
                  keyboardType: TextInputType.number,
                  decoration: InputDecoration(labelText: context.tr('settings_const_lesson_xp')),
                ),
              ],
            ),
            const SizedBox(height: 6),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(context.tr('settings_const_waive_course')),
              value: constants['waive_missing_course_tickets'] != false,
              onChanged: (v) {
                setState(() {
                  final m = Map<String, dynamic>.from(constants);
                  m['waive_missing_course_tickets'] = v;
                  cfg['constants'] = m;
                });
              },
            ),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(context.tr('settings_const_unlimited')),
              value: constants['unlimited_attempts'] == true,
              onChanged: (v) {
                setState(() {
                  final m = Map<String, dynamic>.from(constants);
                  m['unlimited_attempts'] = v;
                  cfg['constants'] = m;
                });
              },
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
            icon: Icons.public_outlined,
            title: context.tr('settings_portal_header'),
            badge: (portal['enabled'] ?? true) == true ? context.tr('common_enabled') : context.tr('common_disabled'),
            active: (portal['enabled'] ?? true) == true,
          ),
          children: [
            TextField(
              controller: _portalTitleCtrl,
              decoration: InputDecoration(labelText: context.tr('settings_portal_title')),
            ),
            const SizedBox(height: 10),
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
            const SizedBox(height: 8),
            TextField(
              controller: _portalNoticeCtrl,
              maxLines: 2,
              decoration: InputDecoration(labelText: context.tr('settings_portal_notice')),
            ),
            const SizedBox(height: 8),
            TextField(
              controller: _chartViewerUrlCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_chart_viewer_url'),
                hintText: 'https://teamopensirius.github.io/SiriusChartViewer/',
              ),
            ),
            const SizedBox(height: 8),
            TextField(
              controller: _portalPublicUrlCtrl,
              decoration: InputDecoration(
                labelText: context.tr('settings_portal_public_url'),
                hintText: 'http://192.168.31.2:18080',
              ),
            ),
            const SizedBox(height: 8),
            TextField(
              controller: _guestGuideCtrl,
              maxLines: 3,
              decoration: InputDecoration(
                labelText: context.tr('settings_portal_guest_guide'),
                hintText: '{portal_url}',
              ),
            ),
            const SizedBox(height: 6),
            for (final item in const [
              ('enabled', 'settings_portal_enabled', true),
              ('allow_web_registration', 'settings_portal_reg', true),
              ('allow_chart_submissions', 'settings_portal_chart_sub', true),
              ('auto_approve_custom_charts', 'settings_portal_auto_approve', false),
              ('allow_self_unlock_all_music', 'settings_portal_self_unlock', false),
              ('allow_self_grant_resources', 'settings_portal_self_grant', false),
              ('allow_self_max_enhance', 'settings_portal_self_max', false),
            ])
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(context.tr(item.$2)),
                value: (portal[item.$1] ?? item.$3) == true,
                onChanged: (v) {
                  setState(() {
                    final m = Map<String, dynamic>.from(portal);
                    m[item.$1] = v;
                    cfg['player_portal'] = m;
                  });
                },
              ),
          ],
        ),
        _buildSensitiveWordsTile(context),
      ],
      ExpansionTile(
        initiallyExpanded: false,
        shape: const Border(),
        collapsedShape: const Border(),
        tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
        title: _buildExpansionHeader(
          context,
          icon: Icons.backup_outlined,
          title: context.tr('settings_db_backup'),
          badge: 'SQLite / ZIP',
        ),
        children: [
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
      ),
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
              Padding(
                    padding: const EdgeInsets.all(16),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            Expanded(
                              child: Text(
                                'Realtime',
                                style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                              ),
                            ),
                            InlineBadge(
                              label: _rtMode,
                              backgroundColor: _rtMode == 'disabled' ? cs.surfaceContainerHighest : cs.primaryContainer,
                              foregroundColor: _rtMode == 'disabled' ? cs.onSurfaceVariant : cs.onPrimaryContainer,
                            ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        DropdownButtonFormField<String>(
                          initialValue: _rtMode,
                          items: [
                            const DropdownMenuItem(value: 'h2c', child: Text('h2c')),
                            DropdownMenuItem(value: 'tls_custom', child: Text(context.tr('settings_tls_cert'))),
                            DropdownMenuItem(value: 'disabled', child: Text(context.tr('settings_disabled'))),
                          ],
                          onChanged: (v) => setState(() => _rtMode = v ?? 'h2c'),
                        ),
                        if (_rtMode == 'tls_custom') ...[
                          const SizedBox(height: 10),
                          ResponsiveFormRow(
                            mobileColumns: 1,
                            children: [
                              TextField(controller: _certCtrl, decoration: const InputDecoration(labelText: 'Cert PEM Path')),
                              TextField(controller: _keyCtrl, decoration: const InputDecoration(labelText: 'Key PEM Path')),
                            ],
                          ),
                        ],
                      ],
                    ),
                  ),
                  Padding(
                    padding: const EdgeInsets.all(16),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          context.tr('settings_server'),
                          style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                        ),
                        SwitchListTile(
                          contentPadding: EdgeInsets.zero,
                          title: Text(context.tr('settings_unlock_all_music')),
                          value: cfg['unlock_all_music'] == true,
                          onChanged: (v) => setState(() => cfg['unlock_all_music'] = v),
                        ),
                        SwitchListTile(
                          contentPadding: EdgeInsets.zero,
                          title: Text(context.tr('settings_grant_tickets')),
                          value: cfg['grant_music_tickets'] == true,
                          onChanged: (v) => setState(() => cfg['grant_music_tickets'] = v),
                        ),
                        if (kIsWeb)
                          SwitchListTile(
                            contentPadding: EdgeInsets.zero,
                            title: Text(context.tr('settings_require_web_takeover')),
                            value: cfg['require_web_takeover_login'] == true,
                            onChanged: (v) => setState(() => cfg['require_web_takeover_login'] = v),
                          ),
                        if (!kIsWeb) ...[
                          SwitchListTile(
                            contentPadding: EdgeInsets.zero,
                            title: Text(context.tr('settings_per_app_vpn')),
                            value: cfg['per_app_vpn'] != false,
                            onChanged: (v) => setState(() => cfg['per_app_vpn'] = v),
                          ),
                          SwitchListTile(
                            contentPadding: EdgeInsets.zero,
                            title: Text(context.tr('dash_auto_vpn')),
                            value: cfg['auto_start_vpn'] == true,
                            onChanged: (v) => setState(() => cfg['auto_start_vpn'] = v),
                          ),
                        ],
                        const SizedBox(height: 6),
                        ResponsiveFormRow(
                          mobileColumns: 1,
                          children: [
                            TextField(
                              controller: _cacheMaxCtrl,
                              keyboardType: TextInputType.number,
                              decoration: InputDecoration(labelText: context.tr('settings_cache_max')),
                            ),
                            TextField(
                              controller: _ghMirrorCtrl,
                              decoration: InputDecoration(
                                labelText: context.tr('assets_gh_mirror'),
                                hintText: 'https://gh-proxy.com/',
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        TextField(
                          controller: _upstreamCtrl,
                          decoration: InputDecoration(labelText: context.tr('settings_upstream_url')),
                        ),
                        if (kIsWeb) ...[
                          const SizedBox(height: 10),
                          TextField(
                            controller: _criwareCmdCtrl,
                            decoration: InputDecoration(
                              labelText: context.tr('settings_criware_cmd'),
                              hintText: 'criatomencd /path/to/input.wav {out}',
                            ),
                          ),
                        ],
                      ],
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 14),
              ExpressiveListGroup(children: secondaryTiles),
        ],
      ),
    );
  }
}
