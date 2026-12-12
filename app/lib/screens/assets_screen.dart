import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/sod_bridge.dart';
import '../ui/app_widgets.dart';

class AssetsScreen extends StatefulWidget {
  final SodBridge bridge;
  const AssetsScreen({super.key, required this.bridge});

  @override
  State<AssetsScreen> createState() => _AssetsScreenState();
}

class _AssetsScreenState extends State<AssetsScreen> {
  Map<String, dynamic>? _status;
  Map<String, dynamic>? _config;
  final _ghMirrorCtrl = TextEditingController();
  bool _savingMirror = false;
  Timer? _timer;

  // Web 服务端解压/WebDAV/S3 资源存储控制器
  final _localDirCtrl = TextEditingController();
  final _wdUrlCtrl = TextEditingController();
  final _wdPrefixCtrl = TextEditingController();
  final _wdUserCtrl = TextEditingController();
  final _wdPassCtrl = TextEditingController();
  final _s3EndpointCtrl = TextEditingController();
  final _s3RegionCtrl = TextEditingController(text: 'auto');
  final _s3BucketCtrl = TextEditingController();
  final _s3PrefixCtrl = TextEditingController();
  final _s3KeyCtrl = TextEditingController();
  final _s3SecretCtrl = TextEditingController();
  final _s3PublicUrlCtrl = TextEditingController();
  bool _savingStorage = false;
  String? _testingKind;
  String? _localTestMsg;
  String? _wdTestMsg;
  String? _s3TestMsg;

  @override
  void initState() {
    super.initState();
    _load();
    _timer = Timer.periodic(const Duration(seconds: 2), (_) => _load());
  }

  @override
  void dispose() {
    _timer?.cancel();
    _ghMirrorCtrl.dispose();
    _localDirCtrl.dispose();
    _wdUrlCtrl.dispose();
    _wdPrefixCtrl.dispose();
    _wdUserCtrl.dispose();
    _wdPassCtrl.dispose();
    _s3EndpointCtrl.dispose();
    _s3RegionCtrl.dispose();
    _s3BucketCtrl.dispose();
    _s3PrefixCtrl.dispose();
    _s3KeyCtrl.dispose();
    _s3SecretCtrl.dispose();
    _s3PublicUrlCtrl.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    final st = await widget.bridge.fetchStatus();
    final cfg = _config ?? await widget.bridge.fetchConfig();
    if (!mounted) return;
    setState(() {
      if (st != null) _status = st;
      if (cfg != null && _config == null) {
        _config = cfg;
        _ghMirrorCtrl.text = (cfg['github_mirror'] ?? '').toString();
        _localDirCtrl.text = (cfg['local_assets_dir'] ?? '').toString();
        final wd = (cfg['webdav_assets'] as Map<String, dynamic>?) ?? {};
        _wdUrlCtrl.text = (wd['base_url'] ?? '').toString();
        _wdPrefixCtrl.text = (wd['root_prefix'] ?? '').toString();
        _wdUserCtrl.text = (wd['username'] ?? '').toString();
        _wdPassCtrl.text = (wd['password'] ?? '').toString();
        final s3 = (cfg['s3_assets'] as Map<String, dynamic>?) ?? {};
        _s3EndpointCtrl.text = (s3['endpoint'] ?? '').toString();
        final reg = (s3['region'] ?? 'auto').toString();
        _s3RegionCtrl.text = reg.isEmpty ? 'auto' : reg;
        _s3BucketCtrl.text = (s3['bucket'] ?? '').toString();
        _s3PrefixCtrl.text = (s3['prefix'] ?? '').toString();
        _s3KeyCtrl.text = (s3['access_key_id'] ?? '').toString();
        _s3SecretCtrl.text = (s3['secret_access_key'] ?? '').toString();
        _s3PublicUrlCtrl.text = (s3['public_base_url'] ?? '').toString();
      }
    });
  }

  Map<String, dynamic> _buildWebDavMap() {
    final existing = (_config?['webdav_assets'] as Map<String, dynamic>?) ?? {};
    return {
      'enabled': existing['enabled'] == true,
      'base_url': _wdUrlCtrl.text.trim(),
      'root_prefix': _wdPrefixCtrl.text.trim(),
      'username': _wdUserCtrl.text.trim(),
      'password': _wdPassCtrl.text,
      'allow_insecure_tls': existing['allow_insecure_tls'] == true,
    };
  }

  Map<String, dynamic> _buildS3Map() {
    final existing = (_config?['s3_assets'] as Map<String, dynamic>?) ?? {};
    final reg = _s3RegionCtrl.text.trim();
    return {
      'enabled': existing['enabled'] == true,
      'endpoint': _s3EndpointCtrl.text.trim(),
      'region': reg.isEmpty ? 'auto' : reg,
      'bucket': _s3BucketCtrl.text.trim(),
      'prefix': _s3PrefixCtrl.text.trim(),
      'access_key_id': _s3KeyCtrl.text.trim(),
      'secret_access_key': _s3SecretCtrl.text,
      'path_style': existing['path_style'] != false,
      'public_base_url': _s3PublicUrlCtrl.text.trim(),
      'allow_insecure_tls': existing['allow_insecure_tls'] == true,
    };
  }

  Future<void> _saveWebStorageConfig() async {
    final cfg = Map<String, dynamic>.from(_config ?? await widget.bridge.fetchConfig() ?? {});
    if (cfg.isEmpty) return;
    setState(() => _savingStorage = true);
    cfg['github_mirror'] = _ghMirrorCtrl.text.trim();
    cfg['local_assets_dir'] = _localDirCtrl.text.trim();
    cfg['webdav_assets'] = _buildWebDavMap();
    cfg['s3_assets'] = _buildS3Map();
    final ok = await widget.bridge.saveConfig(cfg);
    if (!mounted) return;
    setState(() {
      _config = cfg;
      _savingStorage = false;
    });
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(ok ? context.tr('assets_storage_saved') : context.tr('common_save_failed'))),
    );
  }

  Future<void> _testStorage(String kind) async {
    setState(() => _testingKind = kind);
    final Map<String, dynamic> payload;
    if (kind == 'local') {
      payload = {'kind': 'local', 'local_assets_dir': _localDirCtrl.text.trim()};
    } else if (kind == 'webdav') {
      payload = {'kind': 'webdav', 'webdav_assets': _buildWebDavMap()};
    } else {
      payload = {'kind': 's3', 's3_assets': _buildS3Map()};
    }
    final res = await widget.bridge.testAssetStorage(payload);
    if (!mounted) return;
    final ok = res?['ok'] == true;
    final msg = ok
        ? '${context.tr('assets_test_ok')}${res?['latency_ms'] != null ? ' · ${res!['latency_ms']} ms' : ''}${res?['subdirs'] != null ? ' · ${context.tr('assets_test_dir_label')}: ${(res!['subdirs'] as List).join(', ')}' : ''}'
        : context.trFmt('assets_test_fail', {'err': res?['error'] ?? 'HTTP ${res?['status'] ?? '-'}'});
    setState(() {
      _testingKind = null;
      if (kind == 'local') {
        _localTestMsg = msg;
      } else if (kind == 'webdav') {
        _wdTestMsg = msg;
      } else {
        _s3TestMsg = msg;
      }
    });
  }

  Future<void> _saveGlobalMirror(String value) async {
    final cfg = Map<String, dynamic>.from(_config ?? await widget.bridge.fetchConfig() ?? {});
    if (cfg.isEmpty) return;
    setState(() => _savingMirror = true);
    final trimmed = value.trim();
    cfg['github_mirror'] = trimmed;
    _ghMirrorCtrl.text = trimmed;
    final ok = await widget.bridge.saveConfig(cfg);
    if (!mounted) return;
    setState(() {
      _config = cfg;
      _savingMirror = false;
    });
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(ok ? context.tr('common_saved') : context.tr('common_save_failed'))),
    );
  }

  Future<void> _openAddSourcePage() async {
    if (_config == null) return;
    final entry = await Navigator.of(context).push<Map<String, dynamic>>(
      MaterialPageRoute(builder: (_) => const _AddSourcePage()),
    );
    if (entry != null && _config != null) {
      final list = List<Map<String, dynamic>>.from(
        (_config!['asset_sources'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>(),
      );
      if (entry['type'] == 'local_zip_dir') {
        list.insert(0, entry);
      } else {
        list.add(entry);
      }
      final updated = Map<String, dynamic>.from(_config!);
      updated['asset_sources'] = list;
      await widget.bridge.saveConfig(updated);
      if (mounted) setState(() => _config = updated);
    }
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final sync = (_status?['sync'] as Map<String, dynamic>?) ?? {};
    final running = sync['running'] == true;
    final totalZips = (sync['total_zips'] ?? 0) as int;
    final doneZips = (sync['done_zips'] ?? 0) as int;
    final stats = (_status?['index_stats'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    final cacheMb = (((_status?['cache_bytes'] ?? 0) as num) / 1024 / 1024).toStringAsFixed(1);
    final sources = (_config?['asset_sources'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();

    final totalIndexed = (_status?['total_indexed_assets'] as num?)?.toInt() ?? 0;
    final catalogCached = (_status?['catalog_cached'] as List<dynamic>? ?? []).cast<String>();
    final catalogCachedCount = (_status?['catalog_cached_count'] as num?)?.toInt() ?? catalogCached.length;
    final disableZip = _config?['disable_zip_streaming'] == true;

    final zipSectionWidgets = <Widget>[
      ExpressiveHeroCard(
        radius: 28,
        color: cs.secondaryContainer.withValues(alpha: 0.45),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    context.tr('assets_index'),
                    style: Theme.of(context).textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700),
                  ),
                ),
                const SizedBox(width: 8),
                InlineBadge(
                  label: context.trFmt('assets_items_mb', {'count': totalIndexed, 'mb': cacheMb}),
                  backgroundColor: cs.surfaceContainerLowest.withValues(alpha: 0.72),
                  foregroundColor: cs.onSurfaceVariant,
                ),
              ],
            ),
            const SizedBox(height: 14),
            if (running) ...[
              LinearProgressIndicator(
                borderRadius: BorderRadius.circular(8),
                value: totalZips > 0 ? doneZips / totalZips : null,
              ),
              const SizedBox(height: 6),
              Text('($doneZips/$totalZips) ${sync['current_zip'] ?? ''}', style: Theme.of(context).textTheme.bodySmall),
              const SizedBox(height: 12),
            ],
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                FilledButton.icon(
                  onPressed: running
                      ? null
                      : () async {
                          await widget.bridge.triggerAssetSync();
                          await _load();
                        },
                  icon: const Icon(Icons.sync, size: 18),
                  label: Text(context.tr('dash_sync')),
                ),
                FilledButton.tonalIcon(
                  onPressed: running || totalIndexed == 0
                      ? null
                      : () async {
                          await widget.bridge.triggerCatalogPrebuild();
                          await _load();
                        },
                  icon: const Icon(Icons.bolt, size: 18),
                  label: Text(catalogCachedCount > 0 ? context.tr('assets_rebuild_catalog') : context.tr('assets_build_catalog')),
                ),
                OutlinedButton.icon(
                  onPressed: () async {
                    await widget.bridge.clearCache();
                    await _load();
                  },
                  icon: const Icon(Icons.cleaning_services, size: 18),
                  label: Text(context.tr('assets_clear_cache')),
                ),
              ],
            ),
            if (catalogCached.isNotEmpty || stats.isNotEmpty) ...[
              const SizedBox(height: 12),
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  for (final c in catalogCached)
                    InlineBadge(
                      icon: Icons.check_circle,
                      label: c,
                      backgroundColor: cs.primaryContainer,
                      foregroundColor: cs.onPrimaryContainer,
                    ),
                  for (final s in stats)
                    InlineBadge(
                      label: '${s['category']}/${s['platform']} ${s['count']}',
                      backgroundColor: cs.surfaceContainerLowest.withValues(alpha: 0.72),
                      foregroundColor: cs.onSurfaceVariant,
                    ),
                ],
              ),
            ],
          ],
        ),
      ),
      const SizedBox(height: 12),
      ExpressiveListGroup(
        children: [
          Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  context.tr('assets_gh_mirror'),
                  style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600),
                ),
                const SizedBox(height: 10),
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: _ghMirrorCtrl,
                        onSubmitted: (_) => _saveGlobalMirror(_ghMirrorCtrl.text),
                        decoration: InputDecoration(
                          labelText: context.tr('assets_mirror_prefix'),
                          hintText: 'https://gh-proxy.com/',
                        ),
                      ),
                    ),
                    if (!kIsWeb) ...[
                      const SizedBox(width: 8),
                      FilledButton(
                        onPressed: _savingMirror ? null : () => _saveGlobalMirror(_ghMirrorCtrl.text),
                        child: Text(context.tr('common_save')),
                      ),
                    ],
                  ],
                ),
                const SizedBox(height: 10),
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    for (final preset in [
                      ('gh-proxy.com', 'https://gh-proxy.com/'),
                      ('hk.gh-proxy.com', 'https://hk.gh-proxy.com/'),
                      ('ghfast.top', 'https://ghfast.top/'),
                      (context.tr('assets_direct'), ''),
                    ])
                      ActionChip(
                        label: Text(preset.$1),
                        onPressed: _savingMirror ? null : () => _saveGlobalMirror(preset.$2),
                      ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
      const SizedBox(height: 16),
      SectionHeader(
        title: context.tr('assets_sources'),
        badge: '${sources.length}',
        trailing: FilledButton.tonalIcon(
          onPressed: _openAddSourcePage,
          icon: const Icon(Icons.add, size: 18),
          label: Text(context.tr('assets_add_btn')),
        ),
      ),
      const SizedBox(height: 10),
      if (sources.isNotEmpty)
        ExpressiveListGroup(
          children: [
            for (int i = 0; i < sources.length; i++)
              SwitchListTile(
                title: Text((sources[i]['name'] ?? sources[i]['type']).toString()),
                subtitle: Text(_describeSource(sources[i]), maxLines: 1, overflow: TextOverflow.ellipsis),
                value: sources[i]['enabled'] == true,
                onChanged: (v) async {
                  final updated = Map<String, dynamic>.from(_config!);
                  final list = List<Map<String, dynamic>>.from(sources);
                  list[i] = Map<String, dynamic>.from(list[i])..['enabled'] = v;
                  updated['asset_sources'] = list;
                  await widget.bridge.saveConfig(updated);
                  setState(() => _config = updated);
                },
              ),
          ],
        ),
    ];

    final mainBody = ResponsiveBody(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
      children: [
        if (kIsWeb && _config != null) ...[
          _buildWebStorageCard(cs, disableZip),
          const SizedBox(height: 12),
        ],
        if (kIsWeb && disableZip)
          ExpressiveListGroup(
            children: [
              ExpansionTile(
                shape: const Border(),
                collapsedShape: const Border(),
                tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
                title: Text(
                  context.tr('assets_zip_optional_title'),
                  style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600),
                ),
                children: zipSectionWidgets,
              ),
            ],
          )
        else
          ...zipSectionWidgets,
      ],
    );

    return Scaffold(
      backgroundColor: Colors.transparent,
      body: mainBody,
      floatingActionButton: kIsWeb
          ? (_config != null
              ? FloatingActionButton.extended(
                  onPressed: _savingStorage ? null : _saveWebStorageConfig,
                  icon: const Icon(Icons.save_outlined),
                  label: Text(_savingStorage ? context.tr('common_saving') : context.tr('common_save_config')),
                )
              : null)
          : FloatingActionButton.extended(
              onPressed: _openAddSourcePage,
              icon: const Icon(Icons.add),
              label: Text(context.tr('assets_add_btn')),
            ),
    );
  }

  Widget _buildWebStorageCard(ColorScheme cs, bool disableZip) {
    final cfg = _config!;
    final wd = (cfg['webdav_assets'] as Map<String, dynamic>?) ?? {};
    final s3 = (cfg['s3_assets'] as Map<String, dynamic>?) ?? {};

    return ExpressiveHeroCard(
      radius: 28,
      color: cs.primaryContainer.withValues(alpha: 0.28),
      padding: const EdgeInsets.all(18),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            context.tr('assets_server_storage_title'),
            style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 6),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: Text(context.tr('assets_disable_zip')),
            value: disableZip,
            onChanged: (v) async {
              final updated = Map<String, dynamic>.from(cfg);
              updated['disable_zip_streaming'] = v;
              setState(() => _config = updated);
              await widget.bridge.saveConfig(updated);
            },
          ),
          const Divider(height: 20),
          Text(context.tr('assets_local_unpacked'), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600)),
          const SizedBox(height: 10),
          TextField(
            controller: _localDirCtrl,
            decoration: const InputDecoration(
              labelText: 'local_assets_dir',
              hintText: '/opt/server-of-dreams/_data/assets',
            ),
          ),
          const SizedBox(height: 8),
          Align(
            alignment: Alignment.centerLeft,
            child: OutlinedButton.icon(
              onPressed: _testingKind != null ? null : () => _testStorage('local'),
              icon: const Icon(Icons.folder_outlined, size: 16),
              label: Text(_testingKind == 'local' ? context.tr('common_testing') : context.tr('assets_test_dir')),
            ),
          ),
          if (_localTestMsg != null) ...[
            const SizedBox(height: 4),
            Text(_localTestMsg!, style: const TextStyle(fontSize: 12)),
          ],
          const SizedBox(height: 14),
          ExpressiveListGroup(
            children: [
              ExpansionTile(
                initiallyExpanded: wd['enabled'] == true,
                shape: const Border(),
                collapsedShape: const Border(),
                tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
                title: Row(
                  children: [
                    Expanded(
                      child: Text('WebDAV', style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600)),
                    ),
                    Switch(
                      value: wd['enabled'] == true,
                      onChanged: (v) {
                        setState(() {
                          final updated = Map<String, dynamic>.from(cfg);
                          final m = _buildWebDavMap()..['enabled'] = v;
                          updated['webdav_assets'] = m;
                          _config = updated;
                        });
                      },
                    ),
                  ],
                ),
                children: [
                  const SizedBox(height: 4),
                  ResponsiveFormRow(
                    mobileColumns: 2,
                    children: [
                      TextField(controller: _wdUrlCtrl, decoration: const InputDecoration(labelText: 'base_url')),
                      TextField(controller: _wdPrefixCtrl, decoration: const InputDecoration(labelText: 'root_prefix')),
                    ],
                  ),
                  const SizedBox(height: 8),
                  ResponsiveFormRow(
                    mobileColumns: 2,
                    children: [
                      TextField(controller: _wdUserCtrl, decoration: const InputDecoration(labelText: 'username')),
                      TextField(controller: _wdPassCtrl, obscureText: true, decoration: const InputDecoration(labelText: 'password')),
                    ],
                  ),
                  const SizedBox(height: 4),
                  SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    dense: true,
                    title: Text(context.tr('assets_allow_insecure_tls')),
                    value: wd['allow_insecure_tls'] == true,
                    onChanged: (v) {
                      setState(() {
                        final updated = Map<String, dynamic>.from(cfg);
                        final m = _buildWebDavMap()..['allow_insecure_tls'] = v;
                        updated['webdav_assets'] = m;
                        _config = updated;
                      });
                    },
                  ),
                  Align(
                    alignment: Alignment.centerLeft,
                    child: OutlinedButton(
                      onPressed: _testingKind != null ? null : () => _testStorage('webdav'),
                      child: Text(_testingKind == 'webdav' ? context.tr('common_testing') : context.tr('assets_test_webdav')),
                    ),
                  ),
                  if (_wdTestMsg != null) ...[
                    const SizedBox(height: 4),
                    Align(
                      alignment: Alignment.centerLeft,
                      child: Text(_wdTestMsg!, style: const TextStyle(fontSize: 12)),
                    ),
                  ],
                ],
              ),
              ExpansionTile(
                initiallyExpanded: s3['enabled'] == true,
                shape: const Border(),
                collapsedShape: const Border(),
                tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
                title: Row(
                  children: [
                    Expanded(
                      child: Text(context.tr('assets_s3_title'), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600)),
                    ),
                    Switch(
                      value: s3['enabled'] == true,
                      onChanged: (v) {
                        setState(() {
                          final updated = Map<String, dynamic>.from(cfg);
                          final m = _buildS3Map()..['enabled'] = v;
                          updated['s3_assets'] = m;
                          _config = updated;
                        });
                      },
                    ),
                  ],
                ),
                children: [
                  const SizedBox(height: 4),
                  ResponsiveFormRow(
                    mobileColumns: 2,
                    children: [
                      TextField(controller: _s3EndpointCtrl, decoration: const InputDecoration(labelText: 'endpoint')),
                      TextField(controller: _s3RegionCtrl, decoration: const InputDecoration(labelText: 'region')),
                    ],
                  ),
                  const SizedBox(height: 8),
                  ResponsiveFormRow(
                    mobileColumns: 2,
                    children: [
                      TextField(controller: _s3BucketCtrl, decoration: const InputDecoration(labelText: 'bucket')),
                      TextField(controller: _s3PrefixCtrl, decoration: const InputDecoration(labelText: 'prefix')),
                    ],
                  ),
                  const SizedBox(height: 8),
                  ResponsiveFormRow(
                    mobileColumns: 2,
                    children: [
                      TextField(controller: _s3KeyCtrl, decoration: const InputDecoration(labelText: 'access_key_id')),
                      TextField(controller: _s3SecretCtrl, obscureText: true, decoration: const InputDecoration(labelText: 'secret_access_key')),
                    ],
                  ),
                  const SizedBox(height: 8),
                  TextField(controller: _s3PublicUrlCtrl, decoration: InputDecoration(labelText: context.tr('assets_s3_public_url'))),
                  const SizedBox(height: 4),
                  Align(
                    alignment: Alignment.centerLeft,
                    child: Wrap(
                      spacing: 12,
                      runSpacing: 4,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Checkbox(
                              value: s3['path_style'] != false,
                              onChanged: (v) {
                                setState(() {
                                  final updated = Map<String, dynamic>.from(cfg);
                                  final m = _buildS3Map()..['path_style'] = v ?? true;
                                  updated['s3_assets'] = m;
                                  _config = updated;
                                });
                              },
                            ),
                            const Text('Path-Style'),
                          ],
                        ),
                        Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Checkbox(
                              value: s3['allow_insecure_tls'] == true,
                              onChanged: (v) {
                                setState(() {
                                  final updated = Map<String, dynamic>.from(cfg);
                                  final m = _buildS3Map()..['allow_insecure_tls'] = v ?? false;
                                  updated['s3_assets'] = m;
                                  _config = updated;
                                });
                              },
                            ),
                            Text(context.tr('assets_allow_insecure_tls')),
                          ],
                        ),
                        OutlinedButton(
                          onPressed: _testingKind != null ? null : () => _testStorage('s3'),
                          child: Text(_testingKind == 's3' ? context.tr('common_testing') : context.tr('assets_test_s3')),
                        ),
                      ],
                    ),
                  ),
                  if (_s3TestMsg != null) ...[
                    const SizedBox(height: 4),
                    Align(
                      alignment: Alignment.centerLeft,
                      child: Text(_s3TestMsg!, style: const TextStyle(fontSize: 12)),
                    ),
                  ],
                ],
              ),
            ],
          ),
        ],
      ),
    );
  }

  String _describeSource(Map<String, dynamic> s) {
    switch (s['type']) {
      case 'local_zip_dir':
        return '${s['path'] ?? ''}';
      case 'git_hub_release':
        final mirror = (s['mirror_prefix'] ?? '').toString();
        return '${s['repo']}@${s['tag']}${mirror.isNotEmpty ? ' · $mirror' : ''}';
      default:
        return '${s['manifest_url'] ?? ''}';
    }
  }
}

class _AddSourcePage extends StatefulWidget {
  const _AddSourcePage();

  @override
  State<_AddSourcePage> createState() => _AddSourcePageState();
}

class _AddSourcePageState extends State<_AddSourcePage> {
  final _nameCtrl = TextEditingController();
  final _primaryCtrl = TextEditingController();
  final _secondaryCtrl = TextEditingController();
  final _localDirCtrl = TextEditingController();
  String _mode = 'custom_zip_manifest';
  bool _nameInitialized = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!_nameInitialized) {
      _nameInitialized = true;
      _nameCtrl.text = context.tr('assets_custom_source_default');
    }
  }

  @override
  void dispose() {
    _nameCtrl.dispose();
    _primaryCtrl.dispose();
    _secondaryCtrl.dispose();
    _localDirCtrl.dispose();
    super.dispose();
  }

  void _save() {
    final id = 'src_${DateTime.now().millisecondsSinceEpoch}';
    if (_mode == 'local_zip_dir') {
      Navigator.of(context).pop(<String, dynamic>{
        'type': 'local_zip_dir',
        'id': id,
        'name': _nameCtrl.text.trim(),
        'path': _localDirCtrl.text.trim(),
        'enabled': true,
      });
    } else if (_mode == 'github_release') {
      Navigator.of(context).pop(<String, dynamic>{
        'type': 'git_hub_release',
        'id': id,
        'name': _nameCtrl.text.trim(),
        'repo': _primaryCtrl.text.trim().isEmpty
            ? 'Ryota537/asset-of-dreams'
            : _primaryCtrl.text.trim(),
        'tag': 'latest',
        'mirror_prefix': _secondaryCtrl.text.trim(),
        'token': '',
        'platforms': ['android', 'ios'],
        'enabled': true,
      });
    } else {
      final zipUrl = _secondaryCtrl.text.trim();
      Navigator.of(context).pop(<String, dynamic>{
        'type': 'custom_zip_manifest',
        'id': id,
        'name': _nameCtrl.text.trim(),
        'manifest_url': _primaryCtrl.text.trim(),
        'base_url': '',
        'entries': zipUrl.isEmpty
            ? <Map<String, dynamic>>[]
            : [
                {'category': '', 'platform': '', 'url': zipUrl, 'name': ''},
              ],
        'enabled': true,
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: Text(context.tr('assets_add_source'))),
      body: ResponsiveBody(
        children: [
          SegmentedButton<String>(
            segments: [
              const ButtonSegment(value: 'custom_zip_manifest', label: Text('HTTP ZIP')),
              const ButtonSegment(value: 'github_release', label: Text('GitHub')),
              ButtonSegment(value: 'local_zip_dir', label: Text(context.tr('assets_local_dir_mode'))),
            ],
            selected: {_mode},
            onSelectionChanged: (v) => setState(() => _mode = v.first),
          ),
          const SizedBox(height: 16),
          TextField(
            controller: _nameCtrl,
            decoration: InputDecoration(labelText: context.tr('assets_source_name')),
          ),
          const SizedBox(height: 12),
          if (_mode == 'custom_zip_manifest') ...[
            TextField(
              controller: _primaryCtrl,
              decoration: const InputDecoration(labelText: 'Manifest URL'),
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _secondaryCtrl,
              decoration: const InputDecoration(labelText: 'ZIP URL'),
            ),
          ] else if (_mode == 'github_release') ...[
            TextField(
              controller: _primaryCtrl,
              decoration: const InputDecoration(
                labelText: 'Repo',
                hintText: 'Ryota537/asset-of-dreams',
              ),
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _secondaryCtrl,
              decoration: InputDecoration(
                labelText: context.tr('assets_mirror_prefix'),
                hintText: 'https://gh-proxy.com/',
              ),
            ),
          ] else ...[
            TextField(
              controller: _localDirCtrl,
              decoration: InputDecoration(labelText: context.tr('assets_local_path')),
            ),
          ],
          const SizedBox(height: 24),
          SizedBox(
            width: double.infinity,
            child: FilledButton(
              onPressed: _save,
              child: Text(context.tr('common_save')),
            ),
          ),
        ],
      ),
    );
  }
}
