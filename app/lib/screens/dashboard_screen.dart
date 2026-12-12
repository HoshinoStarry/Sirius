import 'dart:async';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/sod_bridge.dart';
import '../ui/app_widgets.dart';

class DashboardScreen extends StatefulWidget {
  final SodBridge bridge;
  const DashboardScreen({super.key, required this.bridge});

  @override
  State<DashboardScreen> createState() => _DashboardScreenState();
}

class _DashboardScreenState extends State<DashboardScreen> {
  Map<String, dynamic>? _status;
  Map<String, dynamic>? _config;
  Map<String, dynamic>? _perms;
  bool _busy = false;
  Timer? _timer;

  final _lanIpCtrl = TextEditingController();
  final _dnsPortCtrl = TextEditingController(text: '5353');
  final _httpsPortCtrl = TextEditingController(text: '18443');
  final _rtPortCtrl = TextEditingController(text: '18444');

  // Remote Forward controllers
  final _rfApiCtrl = TextEditingController();
  final _rfAssetCtrl = TextEditingController();
  final _rfRtCtrl = TextEditingController();
  bool _rfTesting = false;
  bool _rfTestOk = false;
  String? _rfTestStatus;

  @override
  void initState() {
    super.initState();
    _refresh();
    _timer = Timer.periodic(const Duration(seconds: 2), (_) => _refresh());
  }

  @override
  void dispose() {
    _timer?.cancel();
    _lanIpCtrl.dispose();
    _dnsPortCtrl.dispose();
    _httpsPortCtrl.dispose();
    _rtPortCtrl.dispose();
    _rfApiCtrl.dispose();
    _rfAssetCtrl.dispose();
    _rfRtCtrl.dispose();
    super.dispose();
  }

  Future<void> _refresh() async {
    final st = await widget.bridge.fetchStatus();
    final fetchedCfg = await widget.bridge.fetchConfig();
    final perms = (!kIsWeb && defaultTargetPlatform == TargetPlatform.android)
        ? await widget.bridge.fetchPermissionStatus()
        : null;
    if (!mounted) return;
    setState(() {
      if (st != null) _status = st;
      if (perms != null) _perms = perms;
      if (fetchedCfg != null) {
        final firstLoad = _config == null;
        _config = fetchedCfg;
        if (firstLoad) {
          _lanIpCtrl.text = (fetchedCfg['lan_ip_override'] ?? '').toString();
          _dnsPortCtrl.text = (fetchedCfg['lan_dns_port'] ?? 5353).toString();
          _httpsPortCtrl.text = (fetchedCfg['lan_https_port'] ?? 18443).toString();
          _rtPortCtrl.text = (fetchedCfg['lan_realtime_port'] ?? 18444).toString();
          final rf = (fetchedCfg['remote_forward'] as Map<String, dynamic>?) ?? {};
          _rfApiCtrl.text = (rf['api_url'] ?? '').toString();
          _rfAssetCtrl.text = (rf['asset_url'] ?? '').toString();
          _rfRtCtrl.text = (rf['realtime_target'] ?? '').toString();
        }
      }
    });
    if (!kIsWeb && st != null && ((_config?['live_notifications_enabled'] ?? true) == true)) {
      await widget.bridge.updateLiveActivity(st);
    }
  }

  Future<void> _requestAllAndroidPermissions() async {
    await widget.bridge.requestNotificationsPermission();
    await widget.bridge.requestVpnPermission();
    await _refresh();
  }

  Future<void> _toggleVpn() async {
    setState(() => _busy = true);
    final running = _status?['vpn_running'] == true;
    if (running) {
      await widget.bridge.stopVpn();
      await widget.bridge.endLiveActivity();
      if (defaultTargetPlatform == TargetPlatform.iOS) {
        await Future.delayed(const Duration(milliseconds: 350));
        await widget.bridge.startLocalServer();
      }
      await _refresh();
    } else {
      final ok = await widget.bridge.startVpn();
      for (int i = 0; i < 6; i++) {
        await Future.delayed(const Duration(milliseconds: 300));
        await _refresh();
        if (_status?['vpn_running'] == true) break;
      }
      if (mounted && (!ok || _status?['vpn_running'] != true)) {
        final err = await widget.bridge.getLastVpnError();
        if (mounted && err.isNotEmpty) {
          ScaffoldMessenger.of(context).showSnackBar(
            SnackBar(content: Text(context.trFmt('dash_vpn_failed', {'err': err}))),
          );
        }
      }
    }
    if (mounted) setState(() => _busy = false);
  }

  Future<void> _toggleServerOnly() async {
    setState(() => _busy = true);
    final running = _status?['server_running'] == true;
    if (running) {
      await widget.bridge.stopLocalServer();
    } else {
      await widget.bridge.startLocalServer();
    }
    await _refresh();
    if (mounted) setState(() => _busy = false);
  }

  Future<void> _saveLanSettings(bool lanEnabled) async {
    final cfg = Map<String, dynamic>.from(_config ?? {});
    cfg['lan_enabled'] = lanEnabled;
    cfg['lan_ip_override'] = _lanIpCtrl.text.trim();
    cfg['lan_dns_port'] = int.tryParse(_dnsPortCtrl.text.trim()) ?? 5353;
    cfg['lan_https_port'] = int.tryParse(_httpsPortCtrl.text.trim()) ?? 18443;
    cfg['lan_realtime_port'] = int.tryParse(_rtPortCtrl.text.trim()) ?? 18444;
    await widget.bridge.saveConfig(cfg);
    if (!mounted) return;
    setState(() => _config = cfg);
    if (_status?['server_running'] == true) {
      await widget.bridge.stopLocalServer();
      await widget.bridge.startLocalServer();
    }
    await _refresh();
  }

  Future<void> _saveRemoteForward(Map<String, dynamic> rfPatch) async {
    if (_config == null) return;
    final cfg = Map<String, dynamic>.from(_config!);
    final existing = (cfg['remote_forward'] as Map<String, dynamic>?) ?? {};
    final next = <String, dynamic>{
      'enabled': existing['enabled'] == true,
      'api_url': _rfApiCtrl.text.trim(),
      'asset_url': _rfAssetCtrl.text.trim(),
      'realtime_target': _rfRtCtrl.text.trim(),
      'forward_assets': existing['forward_assets'] != false,
      'forward_realtime': existing['forward_realtime'] != false,
      'allow_insecure_tls': existing['allow_insecure_tls'] != false,
      ...rfPatch,
    };
    cfg['remote_forward'] = next;
    final ok = await widget.bridge.saveConfig(cfg);
    if (!mounted) return;
    setState(() => _config = cfg);
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(ok ? context.tr('dash_saved_mode') : context.tr('common_save_failed'))),
    );
  }

  Future<void> _testRemoteForward({VoidCallback? onChanged}) async {
    final url = _rfApiCtrl.text.trim();
    if (url.isEmpty) {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(context.tr('dash_enter_remote_url'))),
      );
      return;
    }
    final rf = (_config?['remote_forward'] as Map<String, dynamic>?) ?? {};
    final allowInsecure = rf['allow_insecure_tls'] != false;
    setState(() {
      _rfTesting = true;
      _rfTestStatus = null;
      _rfTestOk = false;
    });
    onChanged?.call();
    final res = await widget.bridge.testRemoteForward(
      apiUrl: url,
      allowInsecureTls: allowInsecure,
    );
    if (!mounted) return;
    setState(() {
      _rfTesting = false;
      if (res?['ok'] == true) {
        _rfTestOk = true;
        _rfTestStatus = context.trFmt('dash_rf_conn_ok', {
          'ms': res?['latency_ms'] ?? 0,
          'status': res?['status'] ?? 200,
        });
      } else {
        _rfTestOk = false;
        _rfTestStatus = context.trFmt('dash_rf_conn_fail', {
          'err': res?['error'] ?? context.tr('dash_rf_cannot_connect'),
        });
      }
    });
    onChanged?.call();
  }

  void _openRemoteForwardSheet(BuildContext context) {
    final okColor = _statusGreen(context);
    showResponsiveSheet<void>(
      context: context,
      title: context.tr('dash_mode_remote'),
      builder: (ctx) {
        return StatefulBuilder(
          builder: (ctx, setSheetState) {
            final cs = Theme.of(ctx).colorScheme;
            final rf = (_config?['remote_forward'] as Map<String, dynamic>?) ?? {};
            return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                TextField(
                  controller: _rfApiCtrl,
                  decoration: InputDecoration(
                    labelText: ctx.tr('dash_rf_api_url'),
                    hintText: 'https://example.com:18443',
                  ),
                ),
                const SizedBox(height: 10),
                TextField(
                  controller: _rfAssetCtrl,
                  decoration: InputDecoration(
                    labelText: ctx.tr('dash_rf_asset_url'),
                  ),
                ),
                const SizedBox(height: 10),
                TextField(
                  controller: _rfRtCtrl,
                  decoration: InputDecoration(
                    labelText: ctx.tr('dash_rf_rt_target'),
                  ),
                ),
                const SizedBox(height: 6),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  dense: true,
                  title: Text(ctx.tr('dash_rf_fwd_assets')),
                  value: rf['forward_assets'] != false,
                  onChanged: (v) async {
                    await _saveRemoteForward({'forward_assets': v});
                    if (ctx.mounted) setSheetState(() {});
                  },
                ),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  dense: true,
                  title: Text(ctx.tr('dash_rf_fwd_rt')),
                  value: rf['forward_realtime'] != false,
                  onChanged: (v) async {
                    await _saveRemoteForward({'forward_realtime': v});
                    if (ctx.mounted) setSheetState(() {});
                  },
                ),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  dense: true,
                  title: Text(ctx.tr('dash_rf_insecure_tls')),
                  value: rf['allow_insecure_tls'] != false,
                  onChanged: (v) async {
                    await _saveRemoteForward({'allow_insecure_tls': v});
                    if (ctx.mounted) setSheetState(() {});
                  },
                ),
                if (_rfTestStatus != null) ...[
                  const SizedBox(height: 6),
                  Text(
                    _rfTestStatus!,
                    style: TextStyle(
                      fontSize: 12,
                      fontWeight: FontWeight.w600,
                      color: _rfTestOk ? okColor : cs.error,
                    ),
                  ),
                ],
                const SizedBox(height: 12),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  alignment: WrapAlignment.end,
                  children: [
                    OutlinedButton.icon(
                      onPressed: _rfTesting
                          ? null
                          : () => _testRemoteForward(
                                onChanged: () {
                                  if (ctx.mounted) setSheetState(() {});
                                },
                              ),
                      icon: const Icon(Icons.network_check, size: 16),
                      label: Text(_rfTesting ? ctx.tr('common_testing') : ctx.tr('dash_rf_test_conn')),
                    ),
                    FilledButton(
                      onPressed: () async {
                        await _saveRemoteForward({'enabled': true});
                        if (ctx.mounted) Navigator.of(ctx).pop();
                      },
                      child: Text(ctx.tr('dash_rf_save_btn')),
                    ),
                  ],
                ),
              ],
            );
          },
        );
      },
    );
  }

  void _openLanConfigSheet(BuildContext context, bool lanEnabled) {
    showResponsiveSheet<void>(
      context: context,
      title: context.tr('dash_lan'),
      builder: (ctx) {
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(
                  controller: _lanIpCtrl,
                  decoration: InputDecoration(labelText: ctx.tr('dash_local_ip')),
                ),
                TextField(
                  controller: _dnsPortCtrl,
                  keyboardType: TextInputType.number,
                  decoration: const InputDecoration(labelText: 'DNS'),
                ),
              ],
            ),
            const SizedBox(height: 10),
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(
                  controller: _httpsPortCtrl,
                  keyboardType: TextInputType.number,
                  decoration: const InputDecoration(labelText: 'HTTPS'),
                ),
                TextField(
                  controller: _rtPortCtrl,
                  keyboardType: TextInputType.number,
                  decoration: const InputDecoration(labelText: 'Realtime'),
                ),
              ],
            ),
            const SizedBox(height: 16),
            SizedBox(
              width: double.infinity,
              child: FilledButton(
                onPressed: () async {
                  await _saveLanSettings(lanEnabled);
                  if (ctx.mounted) Navigator.of(ctx).pop();
                },
                child: Text(ctx.tr('common_apply')),
              ),
            ),
          ],
        );
      },
    );
  }

  Color _statusGreen(BuildContext context) {
    return Theme.of(context).brightness == Brightness.dark
        ? const Color(0xFF4ADE80)
        : const Color(0xFF16A34A);
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final okColor = _statusGreen(context);
    final vpnOn = _status?['vpn_running'] == true;
    final srvOn = _status?['server_running'] == true;
    final active = kIsWeb ? srvOn : vpnOn;
    final heroFg = active ? cs.onPrimaryContainer : cs.onSurface;
    final heroSubFg = active ? cs.onPrimaryContainer.withValues(alpha: 0.8) : cs.onSurfaceVariant;

    final tel = (_status?['telemetry'] as Map<String, dynamic>?) ?? {};
    final lanDnsOn = tel['lan_dns_running'] == true;
    final lanEnabled = _config?['lan_enabled'] == true;
    final lanIp = (tel['lan_ip'] ?? '').toString().isNotEmpty ? tel['lan_ip'].toString() : '0.0.0.0';
    final liveNotifOn = _config?['live_notifications_enabled'] != false;
    final autoStartVpn = (_config?['auto_start_vpn'] ?? _status?['auto_start_vpn']) == true;
    final rf = (_config?['remote_forward'] as Map<String, dynamic>?) ?? {};
    final rfEnabled = rf['enabled'] == true;
    final rfApiUrl = (rf['api_url'] ?? '').toString().trim();
    final routeSummary = rfEnabled
        ? context.trFmt('dash_route_remote', {
            'target': rfApiUrl.isEmpty ? context.tr('dash_route_unconfigured') : rfApiUrl,
          })
        : context.tr('dash_route_local');
    final curAsset = (tel['current_asset'] ?? '').toString();
    final progress = ((tel['current_asset_progress'] ?? 0.0) as num).toDouble();
    final bps = ((tel['bytes_per_sec'] ?? 0) as num).toInt();
    final proxyPort = _status?['proxy_port'] ?? 18888;
    final httpsPort = _status?['https_port'] ?? 18443;
    final rtPort = _status?['realtime_port'] ?? 18444;
    final totalIndexed = (_status?['total_indexed_assets'] as num?)?.toInt() ?? 0;
    final catalogCachedCount = (_status?['catalog_cached_count'] as num?)?.toInt() ?? 0;
    final syncRunning = (_status?['sync'] as Map?)?['running'] == true;
    final hideLocalAssetWarnings = kIsWeb && _config?['disable_zip_streaming'] == true;
    final isAndroid = !kIsWeb && defaultTargetPlatform == TargetPlatform.android;
    final vpnGranted = _perms?['vpn'] != false;
    final notifGranted = _perms?['notifications'] != false;
    final sdkInt = (_perms?['sdk_int'] as num?)?.toInt() ?? 0;
    final liveGranted = sdkInt < 36 || _perms?['live_updates'] != false;
    final showPermCard = isAndroid && _perms != null && (!vpnGranted || !notifGranted || !liveGranted);

    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        children: [
          ExpressiveHeroCard(
            radius: 28,
            color: active ? cs.primaryContainer : cs.surfaceContainerHigh,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Container(
                      width: 11,
                      height: 11,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: active ? okColor : cs.outline,
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        kIsWeb
                            ? (srvOn ? context.tr('dash_running') : context.tr('dash_disconnected'))
                            : (vpnOn
                                ? context.tr('dash_vpn_running')
                                : (srvOn ? context.tr('dash_running') : context.tr('dash_stopped'))),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context).textTheme.headlineSmall?.copyWith(
                              fontWeight: FontWeight.w800,
                              letterSpacing: -0.4,
                              color: heroFg,
                            ),
                      ),
                    ),
                    if (srvOn) ...[
                      const SizedBox(width: 8),
                      InlineBadge(
                        label: vpnOn ? 'TUN' : ':$httpsPort',
                        backgroundColor: okColor.withValues(alpha: 0.18),
                        foregroundColor: okColor,
                      ),
                    ],
                  ],
                ),
                if (!kIsWeb || srvOn) ...[
                  const SizedBox(height: 6),
                  Text(
                    !kIsWeb
                        ? (srvOn ? '$routeSummary · HTTPS :$httpsPort · RT :$rtPort' : routeSummary)
                        : 'HTTPS :$httpsPort · RT :$rtPort',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.bodySmall?.copyWith(
                          color: rfEnabled && !active ? cs.primary : heroSubFg,
                          fontWeight: rfEnabled ? FontWeight.w600 : FontWeight.normal,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                  ),
                ],
                if (!kIsWeb) ...[
                  const SizedBox(height: 16),
                  Row(
                    children: [
                      Expanded(
                        child: FilledButton.icon(
                          onPressed: _busy ? null : _toggleVpn,
                          icon: Icon(vpnOn ? Icons.stop : Icons.play_arrow, size: 18),
                          label: Text(
                            vpnOn ? context.tr('dash_stop_vpn') : context.tr('dash_start_vpn'),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: OutlinedButton(
                          onPressed: _busy ? null : _toggleServerOnly,
                          child: Text(
                            srvOn ? context.tr('dash_stop_server') : context.tr('dash_start_server_only'),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          context.tr('dash_auto_vpn'),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: Theme.of(context).textTheme.bodySmall?.copyWith(
                                color: heroSubFg,
                              ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Switch(
                        value: autoStartVpn,
                        onChanged: (_config == null)
                            ? null
                            : (v) async {
                                final cfg = Map<String, dynamic>.from(_config!);
                                cfg['auto_start_vpn'] = v;
                                await widget.bridge.saveConfig(cfg);
                                if (mounted) setState(() => _config = cfg);
                              },
                      ),
                    ],
                  ),
                ] else if (_status?['unauthorized'] == true) ...[
                  const SizedBox(height: 10),
                  Text(
                    context.tr('dash_need_admin_token'),
                    style: TextStyle(color: cs.error, fontSize: 13, fontWeight: FontWeight.w600),
                  ),
                ],
              ],
            ),
          ),
          if (srvOn && totalIndexed == 0 && !hideLocalAssetWarnings) ...[
            const SizedBox(height: 10),
            _alertStrip(
              context,
              icon: Icons.warning_amber_rounded,
              message: context.tr('dash_assets_unindexed'),
              actionLabel: syncRunning ? context.tr('dash_syncing') : context.tr('dash_sync'),
              onAction: syncRunning
                  ? null
                  : () async {
                      await widget.bridge.triggerAssetSync();
                      await _refresh();
                    },
            ),
          ],
          if (srvOn && totalIndexed > 0 && catalogCachedCount == 0 && !hideLocalAssetWarnings) ...[
            const SizedBox(height: 10),
            _alertStrip(
              context,
              icon: Icons.bolt_rounded,
              message: context.tr('dash_catalog_uncached'),
              actionLabel: syncRunning ? context.tr('dash_building') : context.tr('dash_build'),
              onAction: syncRunning
                  ? null
                  : () async {
                      await widget.bridge.triggerCatalogPrebuild();
                      await _refresh();
                    },
            ),
          ],
          if (showPermCard) ...[
            const SizedBox(height: 10),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
              decoration: BoxDecoration(
                color: cs.tertiaryContainer.withValues(alpha: 0.45),
                borderRadius: BorderRadius.circular(18),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Icon(Icons.verified_user_outlined, size: 18, color: cs.onTertiaryContainer),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          context.tr('dash_sys_perms'),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: Theme.of(context).textTheme.titleSmall?.copyWith(
                                fontWeight: FontWeight.w700,
                                color: cs.onTertiaryContainer,
                              ),
                        ),
                      ),
                      if (!vpnGranted || !notifGranted) ...[
                        const SizedBox(width: 8),
                        FilledButton.tonal(
                          onPressed: _requestAllAndroidPermissions,
                          child: Text(context.tr('dash_req_all_perms')),
                        ),
                      ],
                    ],
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 8,
                    runSpacing: 6,
                    children: [
                      if (!vpnGranted)
                        ActionChip(
                          avatar: const Icon(Icons.vpn_key_outlined, size: 16),
                          label: Text(context.tr('dash_perm_vpn')),
                          onPressed: () async {
                            await widget.bridge.requestVpnPermission();
                            await _refresh();
                          },
                        ),
                      if (!notifGranted)
                        ActionChip(
                          avatar: const Icon(Icons.notifications_outlined, size: 16),
                          label: Text(context.tr('dash_perm_notif')),
                          onPressed: () async {
                            await widget.bridge.requestNotificationsPermission();
                            await _refresh();
                          },
                        ),
                      if (!liveGranted)
                        ActionChip(
                          avatar: const Icon(Icons.live_tv_outlined, size: 16),
                          label: Text(context.tr('dash_perm_live')),
                          onPressed: () async {
                            await widget.bridge.openLiveUpdatesSettings();
                          },
                        ),
                    ],
                  ),
                ],
              ),
            ),
          ],
          if (!kIsWeb && _config != null) ...[
            const SizedBox(height: 12),
            Card(
              child: Padding(
                padding: const EdgeInsets.all(16),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    SectionHeader(title: context.tr('dash_run_mode')),
                    const SizedBox(height: 10),
                    SizedBox(
                      width: double.infinity,
                      child: SegmentedButton<bool>(
                        segments: [
                          ButtonSegment(
                            value: false,
                            label: Text(
                              context.tr('dash_route_local'),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                            icon: const Icon(Icons.smartphone, size: 16),
                          ),
                          ButtonSegment(
                            value: true,
                            label: Text(
                              context.tr('dash_mode_remote'),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                            icon: const Icon(Icons.cloud_sync, size: 16),
                          ),
                        ],
                        selected: {rfEnabled},
                        onSelectionChanged: (s) => _saveRemoteForward({'enabled': s.first}),
                      ),
                    ),
                    if (rfEnabled) ...[
                      const SizedBox(height: 10),
                      Row(
                        children: [
                          Expanded(
                            child: Text(
                              rfApiUrl.isEmpty ? context.tr('dash_route_unconfigured') : rfApiUrl,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                                    color: rfApiUrl.isEmpty ? cs.error : cs.onSurfaceVariant,
                                    fontWeight: FontWeight.w600,
                                  ),
                            ),
                          ),
                          const SizedBox(width: 8),
                          FilledButton.tonal(
                            onPressed: () => _openRemoteForwardSheet(context),
                            child: Text(context.tr('dash_configure')),
                          ),
                        ],
                      ),
                    ],
                  ],
                ),
              ),
            ),
          ],
          const SizedBox(height: 12),
          MetricGrid(
            mobileColumns: 2,
            wideColumns: 4,
            items: [
              MetricItem(
                label: context.tr('dash_stat_assets'),
                value: '$totalIndexed',
                containerColor: totalIndexed > 0
                    ? cs.primaryContainer.withValues(alpha: 0.55)
                    : cs.surfaceContainerLow,
                contentColor: totalIndexed > 0 ? cs.onPrimaryContainer : cs.onSurfaceVariant,
              ),
              MetricItem(
                label: context.tr('dash_stat_accounts'),
                value: '${_status?['account_count'] ?? 0}',
                containerColor: cs.secondaryContainer.withValues(alpha: 0.55),
                contentColor: cs.onSecondaryContainer,
              ),
              MetricItem(
                label: context.tr('dash_stat_charts'),
                value: '${_status?['custom_chart_count'] ?? 0}',
                containerColor: cs.tertiaryContainer.withValues(alpha: 0.55),
                contentColor: cs.onTertiaryContainer,
              ),
              MetricItem(
                label: context.tr('dash_stat_events'),
                value: '${_status?['custom_event_count'] ?? 0}',
                containerColor: cs.surfaceContainerHigh,
                contentColor: cs.primary,
              ),
            ],
          ),
          const SizedBox(height: 12),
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
                          flex: 3,
                          child: Text(
                            context.tr('dash_live_monitor'),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                          ),
                        ),
                        if (!kIsWeb) ...[
                          const SizedBox(width: 8),
                          Flexible(
                            flex: 2,
                            child: Text(
                              context.tr('dash_dynamic_island'),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              textAlign: TextAlign.end,
                              style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                            ),
                          ),
                          const SizedBox(width: 6),
                          Switch(
                            value: liveNotifOn,
                            onChanged: (v) async {
                              final cfg = Map<String, dynamic>.from(_config ?? {});
                              cfg['live_notifications_enabled'] = v;
                              await widget.bridge.saveConfig(cfg);
                              if (!mounted) return;
                              setState(() => _config = cfg);
                              if (!v) await widget.bridge.endLiveActivity();
                            },
                          ),
                        ],
                      ],
                    ),
                    const SizedBox(height: 10),
                    Row(
                      children: [
                        _counterItem(context, 'API', '${tel['api_requests'] ?? 0}'),
                        _counterItem(context, 'DNS', '${tel['dns_intercepted'] ?? 0}'),
                        _counterItem(context, context.tr('dash_hits'), '${tel['cache_hits'] ?? 0}'),
                      ],
                    ),
                    const SizedBox(height: 10),
                    if (curAsset.isNotEmpty) ...[
                      Text(
                        '${tel['current_source_kind'] ?? ''} · $curAsset',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                      const SizedBox(height: 6),
                    ],
                    LinearProgressIndicator(
                      value: curAsset.isNotEmpty ? progress.clamp(0.0, 1.0) : 0.0,
                    ),
                    if (curAsset.isNotEmpty) ...[
                      const SizedBox(height: 4),
                      Text(
                        '${_formatSpeed(bps)} · ${(progress * 100).toStringAsFixed(0)}%',
                        style: Theme.of(context).textTheme.bodySmall?.copyWith(
                              fontFeatures: const [FontFeature.tabularFigures()],
                            ),
                      ),
                    ],
                  ],
                ),
              ),
              if (!kIsWeb || (srvOn && lanIp != '0.0.0.0'))
                Padding(
                  padding: const EdgeInsets.all(16),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: Text(
                              context.tr('dash_lan'),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                            ),
                          ),
                          if (!kIsWeb)
                            Switch(
                              value: lanEnabled,
                              onChanged: (v) => _saveLanSettings(v),
                            ),
                        ],
                      ),
                      if (kIsWeb ? (srvOn && lanIp != '0.0.0.0') : lanEnabled) ...[
                        const SizedBox(height: 8),
                        Row(
                          children: [
                            Expanded(
                              child: Align(
                                alignment: Alignment.centerLeft,
                                child: InkWell(
                                  borderRadius: BorderRadius.circular(10),
                                  onTap: () async {
                                    final addr = kIsWeb && !lanEnabled
                                        ? '$lanIp:$httpsPort'
                                        : '$lanIp:$proxyPort';
                                    final ok = await copyTextToClipboard(addr);
                                    if (!context.mounted) return;
                                    ScaffoldMessenger.of(context).showSnackBar(
                                      SnackBar(content: Text(context.tr(ok ? 'common_copied' : 'common_op_failed'))),
                                    );
                                  },
                                  child: Container(
                                    padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                                    decoration: BoxDecoration(
                                      color: okColor.withValues(alpha: 0.14),
                                      borderRadius: BorderRadius.circular(10),
                                    ),
                                    child: Row(
                                      mainAxisSize: MainAxisSize.min,
                                      children: [
                                        Icon(Icons.copy, size: 14, color: okColor),
                                        const SizedBox(width: 6),
                                        Flexible(
                                          child: Text(
                                            kIsWeb && !lanEnabled
                                                ? '$lanIp:$httpsPort'
                                                : '$lanIp:$proxyPort${lanDnsOn ? ' · DNS :${tel['lan_dns_port']}' : ''}',
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                            style: TextStyle(
                                              color: okColor,
                                              fontSize: 12,
                                              fontWeight: FontWeight.w700,
                                              fontFeatures: const [FontFeature.tabularFigures()],
                                            ),
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                ),
                              ),
                            ),
                            if (!kIsWeb) ...[
                              const SizedBox(width: 8),
                              FilledButton.tonal(
                                onPressed: () => _openLanConfigSheet(context, lanEnabled),
                                child: Text(context.tr('dash_configure')),
                              ),
                            ],
                          ],
                        ),
                      ],
                    ],
                  ),
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _alertStrip(
    BuildContext context, {
    required IconData icon,
    required String message,
    required String actionLabel,
    required VoidCallback? onAction,
  }) {
    final cs = Theme.of(context).colorScheme;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 6),
      decoration: BoxDecoration(
        color: Colors.amber.withValues(alpha: 0.14),
        borderRadius: BorderRadius.circular(18),
      ),
      child: Row(
        children: [
          Icon(icon, size: 18, color: Colors.amber.shade700),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              message,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: 13,
                fontWeight: FontWeight.w600,
                color: cs.onSurface,
              ),
            ),
          ),
          TextButton(
            onPressed: onAction,
            child: Text(actionLabel),
          ),
        ],
      ),
    );
  }

  Widget _counterItem(BuildContext context, String label, String value) {
    return Expanded(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: Theme.of(context).textTheme.labelSmall?.copyWith(
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
                ),
          ),
          const SizedBox(height: 2),
          Text(
            value,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: Theme.of(context).textTheme.titleMedium?.copyWith(
                  fontWeight: FontWeight.w700,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
          ),
        ],
      ),
    );
  }

  String _formatSpeed(int bps) {
    if (bps < 1024) return '$bps B/s';
    if (bps < 1024 * 1024) return '${(bps / 1024).toStringAsFixed(1)} KB/s';
    return '${(bps / 1024 / 1024).toStringAsFixed(2)} MB/s';
  }
}
