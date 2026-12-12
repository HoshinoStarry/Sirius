import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../player/portal_home_screen.dart';
import '../services/clipboard_helper.dart';
import '../services/player_storage_stub.dart'
    if (dart.library.js_interop) '../services/player_storage_web.dart' as storage;
import '../services/sod_bridge.dart';
import '../ui/app_widgets.dart';
import '../widgets/chart_viewer.dart';
import '../widgets/game_asset_image.dart';
import 'users_screen.dart';

const Map<int, String> kDifficultyNames = {
  1: 'Normal',
  2: 'Hard',
  3: 'Extra',
  4: 'Stella',
  5: 'Olivier',
};

const Map<int, String> kEventTypeNames = {
  20: '剧情活动 (Story)',
  21: '积分活动 (Special)',
  22: '角色推活动 (Character)',
  23: '里谱面活动 (Another)',
  24: '社团活动 (Circle)',
  25: '轮盘活动 (Roulette)',
  26: '露营活动 (Camp)',
  30: '演唱会 (Concert)',
  31: '段位认定 (Course)',
  32: '儒艮跑酷 (Dugong)',
  33: '试炼 (Trial)',
  34: '竞赛 (Concours)',
};

String localizedEventTypeName(BuildContext context, int type) {
  final key = 'event_type_$type';
  final res = context.tr(key);
  return res == key ? (kEventTypeNames[type] ?? '#$type') : res;
}

class ContentStudioScreen extends StatefulWidget {
  final SodBridge bridge;
  final int? initialTab;
  const ContentStudioScreen({super.key, required this.bridge, this.initialTab});

  @override
  State<ContentStudioScreen> createState() => _ContentStudioScreenState();
}

class _ContentStudioScreenState extends State<ContentStudioScreen> with SingleTickerProviderStateMixin {
  late final TabController _tabCtrl;
  List<Map<String, dynamic>> _charts = [];
  List<Map<String, dynamic>> _events = [];
  List<Map<String, dynamic>> _announcements = [];
  List<Map<String, dynamic>> _loginBonuses = [];
  List<Map<String, dynamic>> _cdkeys = [];
  List<Map<String, dynamic>> _webShopOffers = [];
  List<Map<String, dynamic>> _staticMedia = [];
  String _chartViewerUrl = 'https://teamopensirius.github.io/SiriusChartViewer/';
  bool _loading = true;
  final Map<int, int> _selectedAdminChartByMusic = {};
  int _annFilterCat = 0;
  final _annSearchCtrl = TextEditingController();
  String _annSearch = '';

  @override
  void initState() {
    super.initState();
    final len = kIsWeb ? 6 : 2;
    _tabCtrl = TabController(
      length: len,
      initialIndex: (widget.initialTab ?? 0).clamp(0, len - 1),
      vsync: this,
    );
    _tabCtrl.addListener(() {
      if (mounted) setState(() {});
    });
    _refresh();
  }

  @override
  void dispose() {
    _tabCtrl.dispose();
    _annSearchCtrl.dispose();
    super.dispose();
  }

  Future<void> _refresh() async {
    setState(() => _loading = true);
    final charts = await widget.bridge.fetchCustomCharts();
    final events = await widget.bridge.fetchCustomEvents();
    final cfg = kIsWeb ? await widget.bridge.fetchConfig() : null;
    final announcements = kIsWeb
        ? await widget.bridge.fetchAnnouncements()
        : <Map<String, dynamic>>[];
    final cdkeys = kIsWeb
        ? await widget.bridge.fetchCdkeys()
        : <Map<String, dynamic>>[];
    final loginBonuses = kIsWeb
        ? await widget.bridge.fetchLoginBonuses()
        : <Map<String, dynamic>>[];
    final webShopOffers = kIsWeb
        ? await widget.bridge.fetchWebShopOffers()
        : <Map<String, dynamic>>[];
    final staticMedia = kIsWeb
        ? await widget.bridge.fetchStaticMedia()
        : <Map<String, dynamic>>[];
    if (!mounted) return;
    final portal = (cfg?['player_portal'] as Map<String, dynamic>?) ?? const {};
    final viewerUrl = (portal['chart_viewer_url'] ?? '').toString().trim();
    setState(() {
      _charts = charts;
      _events = events;
      if (viewerUrl.isNotEmpty) {
        _chartViewerUrl = viewerUrl;
      }
      _announcements = announcements;
      _cdkeys = cdkeys;
      _loginBonuses = loginBonuses;
      _webShopOffers = webShopOffers;
      _staticMedia = staticMedia;
      _loading = false;
    });
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _openChartEditor() async {
    final ok = await Navigator.of(context).push<bool>(
      MaterialPageRoute(builder: (_) => _ChartEditorPage(bridge: widget.bridge)),
    );
    if (ok == true && mounted) {
      _snack(context.tr('content_chart_published'));
      await _refresh();
    }
  }

  Future<void> _openChartPreview(int id, String title) async {
    final res = await widget.bridge.previewCustomChart(id);
    if (!mounted) return;
    if (res == null || res['ok'] != true) {
      _snack(context.tr('content_cannot_decrypt'));
      return;
    }
    await Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => _ChartPreviewPage(
          title: title,
          text: (res['text'] ?? '').toString(),
        ),
      ),
    );
  }

  Future<void> _openChart3dPreview(Map<String, dynamic> c) async {
    final id = (c['id'] as num?)?.toInt() ?? 0;
    final mid = c['music_id'] ?? 0;
    final diff = (c['difficulty'] as num?)?.toInt() ?? 4;
    final title = (c['title'] ?? 'Chart #$id').toString();
    final hasAudio = c['has_audio'] == true;
    await showDialog<void>(
      context: context,
      builder: (ctx) {
        final isNarrow = MediaQuery.sizeOf(ctx).width < kMobileBreakpoint;
        void openExternal() {
          final audio = hasAudio
              ? '&audio=${Uri.encodeComponent(widget.bridge.customChartAudioUrl(id))}'
              : '';
          final raw = Uri.encodeComponent(widget.bridge.customChartRawUrl(id));
          final name = Uri.encodeComponent('${mid}_$diff.txt');
          widget.bridge.openDownloadUrl('$_chartViewerUrl?chart=$raw$audio&filename=$name');
        }

        return Dialog.fullscreen(
          child: Scaffold(
            appBar: AppBar(
              title: Text(
                '$title · ${ctx.tr('chart_3d_admin_preview')}',
                overflow: TextOverflow.ellipsis,
              ),
              actions: [
                if (isNarrow)
                  IconButton(
                    tooltip: ctx.tr('chart_open_new_tab'),
                    onPressed: openExternal,
                    icon: const Icon(Icons.open_in_new),
                  )
                else
                  TextButton.icon(
                    onPressed: openExternal,
                    icon: const Icon(Icons.open_in_new, size: 18),
                    label: Text(ctx.tr('chart_open_new_tab')),
                  ),
                IconButton(
                  onPressed: () => Navigator.of(ctx).pop(),
                  icon: const Icon(Icons.close),
                ),
              ],
            ),
            body: ChartViewerFrame(
              viewerBaseUrl: _chartViewerUrl,
              chartRawUrl: widget.bridge.customChartRawUrl(id),
              audioUrl: hasAudio ? widget.bridge.customChartAudioUrl(id) : null,
              chartFileName: '${mid}_$diff.txt',
            ),
          ),
        );
      },
    );
  }

  Future<void> _openEventEditor({Map<String, dynamic>? existing}) async {
    final ok = await Navigator.of(context).push<bool>(
      MaterialPageRoute(
        builder: (_) => _EventEditorPage(
          bridge: widget.bridge,
          existing: existing,
        ),
      ),
    );
    if (ok == true && mounted) {
      _snack(context.tr('content_event_saved'));
      await _refresh();
    }
  }

  Future<void> _openLeaderboard(Map<String, dynamic> ev) async {
    final eid = (ev['event_id'] as num?)?.toInt() ?? 0;
    await Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => _EventLeaderboardPage(
          bridge: widget.bridge,
          eventId: eid,
          name: (ev['name'] ?? '').toString(),
        ),
      ),
    );
    await _refresh();
  }

  Future<void> _uploadStaticMediaAction() async {
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null) return;
    final res = await widget.bridge.uploadStaticMedia(
      name: picked.name,
      bytes: picked.bytes,
    );
    if (!mounted) return;
    final err = (res?['error'] ?? '').toString().trim();
    _snack(
      res?['ok'] == true
          ? context.trFmt('content_media_uploaded', {'name': picked.name})
          : (err.isEmpty ? context.tr('content_media_upload_fail') : err),
    );
    await _refresh();
  }

  Widget? _buildContentFab(BuildContext context) {
    if (_loading) return null;
    switch (_tabCtrl.index) {
      case 0:
        return FloatingActionButton.extended(
          onPressed: _openChartEditor,
          icon: const Icon(Icons.add),
          label: Text(context.tr('common_add')),
        );
      case 1:
        return FloatingActionButton.extended(
          onPressed: () => _openEventEditor(),
          icon: const Icon(Icons.add),
          label: Text(context.tr('common_add')),
        );
      case 2:
        if (!kIsWeb) return null;
        return FloatingActionButton.extended(
          onPressed: () => _openAnnouncementDialog(),
          icon: const Icon(Icons.add),
          label: Text(context.tr('content_ann_new')),
        );
      case 3:
        if (!kIsWeb) return null;
        return FloatingActionButton.extended(
          onPressed: _openLoginBonusDialog,
          icon: const Icon(Icons.add),
          label: Text(context.tr('content_lb_new')),
        );
      case 4:
        if (!kIsWeb) return null;
        return FloatingActionButton.extended(
          onPressed: _openCdkeyDialog,
          icon: const Icon(Icons.add),
          label: Text(context.tr('content_cdkey_new')),
        );
      case 5:
        if (!kIsWeb) return null;
        return FloatingActionButton.extended(
          onPressed: _uploadStaticMediaAction,
          icon: const Icon(Icons.upload),
          label: Text(context.tr('common_upload')),
        );
      default:
        return null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final tabs = kIsWeb
        ? [
            Tab(text: context.tr('content_tab_charts')),
            Tab(text: context.tr('content_tab_events')),
            Tab(text: context.tr('content_tab_ann')),
            Tab(text: context.tr('content_tab_login')),
            Tab(text: context.tr('content_tab_cdkey_shop')),
            Tab(text: context.tr('content_tab_media')),
          ]
        : [
            Tab(text: context.tr('content_tab_charts')),
            Tab(text: context.tr('content_tab_events')),
          ];
    final views = kIsWeb
        ? [
            _buildChartsTab(),
            _buildEventsTab(),
            _buildAnnouncementsTab(),
            _buildLoginBonusesTab(),
            _buildCdkeyAndShopTab(includeShop: true),
            _buildStaticMediaTab(),
          ]
        : [
            _buildChartsTab(),
            _buildEventsTab(),
          ];
    return Scaffold(
      backgroundColor: Colors.transparent,
      floatingActionButton: _buildContentFab(context),
      body: Column(
        children: [
          Padding(
            padding: EdgeInsets.symmetric(
              horizontal: MediaQuery.sizeOf(context).width >= kMobileBreakpoint ? 20 : 8,
            ),
            child: TabBar(
              controller: _tabCtrl,
              isScrollable: true,
              tabs: tabs,
            ),
          ),
          Expanded(
            child: _loading
                ? const Center(child: CircularProgressIndicator())
                : TabBarView(controller: _tabCtrl, children: views),
          ),
        ],
      ),
    );
  }

  Widget _buildChartsTab() {
    final cs = Theme.of(context).colorScheme;
    final songGroups = <List<Map<String, dynamic>>>[];
    final songById = <int, List<Map<String, dynamic>>>{};
    final songOrder = <int>[];
    for (final c in _charts) {
      final mid = (c['music_id'] as num?)?.toInt() ?? 0;
      if (!songById.containsKey(mid)) {
        songById[mid] = [];
        songOrder.add(mid);
      }
      songById[mid]!.add(c);
    }
    for (final mid in songOrder) {
      final list = songById[mid]!
        ..sort((a, b) =>
            ((a['difficulty'] as num?)?.toInt() ?? 0)
                .compareTo((b['difficulty'] as num?)?.toInt() ?? 0));
      songGroups.add(list);
    }

    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
        children: [
          SectionHeader(
            title: context.trFmt('content_chart_count', {'n': songGroups.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 12),
          if (songGroups.isEmpty)
            EmptyStateBox(message: context.tr('content_no_charts'), icon: Icons.music_note_outlined)
          else
            ExpressiveListGroup(
              children: songGroups.map((chartsInSong) {
                final first = chartsInSong.first;
                final mid = (first['music_id'] as num?)?.toInt() ?? 0;
                final title = (first['title'] ?? '').toString();
                final composer = (first['composer'] ?? '').toString();
                final author = (first['author_name'] ?? '').toString();

                final storedId = _selectedAdminChartByMusic[mid];
                final c = chartsInSong.firstWhere(
                  (item) => (item['id'] as num?)?.toInt() == storedId,
                  orElse: () => chartsInSong.last,
                );
                final id = (c['id'] as num?)?.toInt() ?? 0;
                final diff = (c['difficulty'] as num?)?.toInt() ?? 4;
                final diffName = kDifficultyNames[diff] ?? 'Diff $diff';
                final enabled = c['enabled'] == true;
                final status = (c['approval_status'] ?? 'approved').toString();
                final hasAudio = c['has_audio'] == true;
                final audioStatus = (c['audio_status'] ?? 'none').toString();
                final audioErr = (c['audio_error'] ?? '').toString();
                final isPending = status == 'pending';

                return Padding(
                  padding: const EdgeInsets.all(14),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          GameAssetImage.asset(
                            kind: 'jacket',
                            id: mid,
                            baseUrl: widget.bridge.baseUrl,
                            thumbWidth: 160,
                            width: 54,
                            height: 54,
                            borderRadius: 12,
                            fallbackIcon: Icons.music_note,
                            caption: title,
                          ),
                          const SizedBox(width: 12),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  '$title · #$mid',
                                  style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                                ),
                                const SizedBox(height: 2),
                                Text(
                                  [
                                    if (composer.isNotEmpty) composer,
                                    '${chartsInSong.length} charts',
                                    if (author.isNotEmpty) '${context.tr('content_author')}: $author',
                                  ].join(' · '),
                                  style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                ),
                              ],
                            ),
                          ),
                          const SizedBox(width: 8),
                          Switch(
                            value: enabled,
                            onChanged: (v) async {
                              await widget.bridge.toggleCustomChart(id, v);
                              await _refresh();
                            },
                          ),
                        ],
                      ),
                      const SizedBox(height: 10),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: chartsInSong.map((item) {
                          final cid = (item['id'] as num?)?.toInt() ?? 0;
                          final cDiff = (item['difficulty'] as num?)?.toInt() ?? 4;
                          final cName = kDifficultyNames[cDiff] ?? 'D$cDiff';
                          final cLv = item['level'] ?? '?';
                          final cEnabled = item['enabled'] == true;
                          return ChoiceChip(
                            label: Text('$cName Lv.$cLv${cEnabled ? '' : ' (off)'}'),
                            selected: cid == id,
                            onSelected: (_) {
                              setState(() => _selectedAdminChartByMusic[mid] = cid);
                            },
                          );
                        }).toList(),
                      ),
                      const SizedBox(height: 8),
                      Text(
                        '$diffName Lv.${c['level']} · ${c['note_count']} notes · ${c['size_bytes']} B',
                        style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                      ),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 6,
                        runSpacing: 4,
                        children: [
                          InlineBadge(
                            label: '${context.tr('content_status')}: $status',
                            backgroundColor: status == 'approved'
                                ? cs.primaryContainer
                                : (status == 'rejected' ? cs.errorContainer : cs.surfaceContainerHighest),
                            foregroundColor: status == 'approved'
                                ? cs.onPrimaryContainer
                                : (status == 'rejected' ? cs.onErrorContainer : cs.onSurfaceVariant),
                          ),
                          if (hasAudio || audioStatus != 'none')
                            InlineBadge(
                              icon: Icons.audiotrack_outlined,
                              label: '${context.tr('chart_audio_status')}: $audioStatus',
                              backgroundColor: cs.secondaryContainer,
                              foregroundColor: cs.onSecondaryContainer,
                            ),
                          if (audioErr.isNotEmpty)
                            InlineBadge(
                              icon: Icons.error_outline,
                              label: audioErr,
                              backgroundColor: cs.errorContainer,
                              foregroundColor: cs.onErrorContainer,
                            ),
                        ],
                      ),
                      const SizedBox(height: 10),
                      Wrap(
                        spacing: 8,
                        runSpacing: 6,
                        children: [
                          OutlinedButton.icon(
                            onPressed: () => _openChartPreview(id, '$title · $diffName'),
                            icon: const Icon(Icons.visibility_outlined, size: 16),
                            label: Text(context.tr('common_preview')),
                          ),
                          if (kIsWeb) ...[
                            OutlinedButton.icon(
                              onPressed: () => _openChart3dPreview(c),
                              icon: const Icon(Icons.view_in_ar_outlined, size: 16),
                              label: Text(context.tr('chart_3d_admin_preview')),
                            ),
                            if (hasAudio) ...[
                              OutlinedButton.icon(
                                onPressed: () async {
                                  final okMsg = context.tr('chart_reconvert_ok');
                                  final failMsg = context.tr('common_op_failed');
                                  final res = await widget.bridge.reconvertCustomChartAudio(id);
                                  if (!mounted) return;
                                  _snack(res?['ok'] == true ? okMsg : '${res?['error'] ?? failMsg}');
                                  await _refresh();
                                },
                                icon: const Icon(Icons.audiotrack_outlined, size: 16),
                                label: Text(context.tr('chart_reconvert_audio')),
                              ),
                              TextButton.icon(
                                onPressed: () => widget.bridge.openDownloadUrl(
                                  widget.bridge.customChartAudioUrl(id, kind: 'source'),
                                ),
                                icon: const Icon(Icons.download, size: 16),
                                label: Text(context.tr('chart_dl_source_audio')),
                              ),
                              if (audioStatus == 'ready' || audioStatus == 'converted') ...[
                                TextButton.icon(
                                  onPressed: () => widget.bridge.openDownloadUrl(
                                    widget.bridge.customChartAudioUrl(id, kind: 'acb'),
                                  ),
                                  icon: const Icon(Icons.download, size: 16),
                                  label: Text(context.tr('chart_dl_acb')),
                                ),
                                TextButton.icon(
                                  onPressed: () => widget.bridge.openDownloadUrl(
                                    widget.bridge.customChartAudioUrl(id, kind: 'awb'),
                                  ),
                                  icon: const Icon(Icons.download, size: 16),
                                  label: Text(context.tr('chart_dl_awb')),
                                ),
                              ],
                            ],
                          ],
                          OutlinedButton.icon(
                            onPressed: () async {
                              await widget.bridge.deleteCustomChart(id);
                              await _refresh();
                            },
                            icon: const Icon(Icons.delete_outline, size: 16),
                            label: Text(context.tr('common_delete')),
                          ),
                        ],
                      ),
                      if (isPending || status == 'rejected') ...[
                        const SizedBox(height: 8),
                        Wrap(
                          spacing: 8,
                          runSpacing: 6,
                          children: [
                            FilledButton.tonalIcon(
                              onPressed: () async {
                                final ok = await widget.bridge.approveCustomChart(id);
                                if (!mounted) return;
                                _snack(ok ? context.tr('content_approved') : context.tr('common_op_failed'));
                                await _refresh();
                              },
                              icon: const Icon(Icons.check, size: 16),
                              label: Text(context.tr('content_approve')),
                            ),
                            if (isPending)
                              OutlinedButton.icon(
                                onPressed: () async {
                                  final ok = await widget.bridge.rejectCustomChart(id);
                                  if (!mounted) return;
                                  _snack(ok ? context.tr('content_rejected') : context.tr('common_op_failed'));
                                  await _refresh();
                                },
                                icon: const Icon(Icons.close, size: 16),
                                label: Text(context.tr('content_reject')),
                              ),
                          ],
                        ),
                      ],
                    ],
                  ),
                );
              }).toList(),
            ),
        ],
      ),
    );
  }

  Widget _buildEventsTab() {
    final cs = Theme.of(context).colorScheme;
    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
        children: [
          SectionHeader(
            title: context.trFmt('content_event_count', {'n': _events.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 12),
          if (_events.isEmpty)
            EmptyStateBox(message: context.tr('content_no_events'), icon: Icons.event_outlined)
          else
            ExpressiveListGroup(
              children: _events.map((ev) {
                final eid = (ev['event_id'] as num?)?.toInt() ?? 0;
                final name = (ev['name'] ?? '').toString();
                final enabled = ev['enabled'] == true;
                final active = ev['is_active'] == true;
                final ptsMult = ev['point_multiplier'] ?? 1.0;
                final participants = ev['participant_count'] ?? 0;
                return Padding(
                  padding: const EdgeInsets.all(16),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: Text(
                              '$name (#$eid)',
                              style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                            ),
                          ),
                          const SizedBox(width: 8),
                          InlineBadge(
                            label: active ? context.tr('content_event_active') : context.tr('content_event_inactive'),
                            backgroundColor: active ? cs.primaryContainer : cs.surfaceContainerHighest,
                            foregroundColor: active ? cs.onPrimaryContainer : cs.onSurfaceVariant,
                          ),
                          const SizedBox(width: 6),
                          Switch(
                            value: enabled,
                            onChanged: (v) async {
                              await widget.bridge.toggleCustomEvent(eid, v);
                              await _refresh();
                            },
                          ),
                        ],
                      ),
                      const SizedBox(height: 2),
                      Text(
                        context.trFmt('content_event_people', {'mult': ptsMult, 'n': participants}),
                        style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                      ),
                      const SizedBox(height: 10),
                      Wrap(
                        spacing: 8,
                        runSpacing: 6,
                        children: [
                          FilledButton.tonalIcon(
                            onPressed: () => _openLeaderboard(ev),
                            icon: const Icon(Icons.leaderboard, size: 16),
                            label: Text(context.tr('content_event_ranking')),
                          ),
                          OutlinedButton.icon(
                            onPressed: () => _openEventEditor(existing: ev),
                            icon: const Icon(Icons.edit, size: 16),
                            label: Text(context.tr('common_edit')),
                          ),
                          OutlinedButton.icon(
                            onPressed: () async {
                              await widget.bridge.deleteCustomEvent(eid);
                              await _refresh();
                            },
                            icon: const Icon(Icons.delete_outline, size: 16),
                            label: Text(context.tr('common_delete')),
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
    );
  }

  void _openAnnouncementPreviewDialog(Map<String, dynamic> ann) {
    final title = (ann['title'] ?? '').toString();
    final body = (ann['body'] ?? ann['content'] ?? '').toString();
    final banner = (ann['banner_path'] ?? '').toString().trim();
    showResponsiveSheet<void>(
      context: context,
      title: title,
      builder: (ctx) => Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (banner.isNotEmpty) ...[
            GameAssetImage.fromUrl(
              path: _resolveBannerDisplayPath(banner),
              baseUrl: widget.bridge.baseUrl,
              width: double.infinity,
              fit: BoxFit.contain,
              borderRadius: 10,
              caption: title,
            ),
            const SizedBox(height: 12),
          ],
          AnnouncementRichBody(body: body, baseUrl: widget.bridge.baseUrl),
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(context.tr('common_close'))),
      ],
    );
  }

  Future<void> _openAnnouncementDialog([Map<String, dynamic>? existing]) async {
    final ok = await Navigator.of(context).push<bool>(
      MaterialPageRoute(
        builder: (_) => _AnnouncementEditorPage(
          bridge: widget.bridge,
          existing: existing,
          events: _events,
          staticMedia: _staticMedia,
          onMediaRefreshed: (list) {
            if (mounted) setState(() => _staticMedia = list);
          },
        ),
      ),
    );
    if (ok == true && mounted) {
      _snack(context.tr('content_ann_published'));
      await _refresh();
    }
  }

  Widget _buildAnnouncementsTab() {
    final cs = Theme.of(context).colorScheme;
    final filtered = _announcements.where((a) {
      final cat = ((a['notification_category'] ?? a['category']) as num?)?.toInt() ?? 1;
      if (_annFilterCat != 0 && cat != _annFilterCat) return false;
      if (_annSearch.isNotEmpty) {
        final hay = '${a['title'] ?? ''} ${a['body'] ?? a['content'] ?? ''}'.toLowerCase();
        if (!hay.contains(_annSearch.toLowerCase())) return false;
      }
      return true;
    }).toList();

    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
        children: [
          SectionHeader(
            title: context.trFmt('content_ann_total', {'n': _announcements.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 10),
          ExpressiveSearchField(
            controller: _annSearchCtrl,
            hintText: context.tr('ann_search_hint'),
            onChanged: (v) => setState(() => _annSearch = v.trim()),
          ),
          const SizedBox(height: 10),
          HorizontalFilterBar(
            children: [
              ExpressiveFilterChip(
                label: context.tr('common_all'),
                selected: _annFilterCat == 0,
                onSelected: () => setState(() => _annFilterCat = 0),
              ),
              for (final c in [1, 2, 3, 4, 5, 6])
                ExpressiveFilterChip(
                  label: context.tr('content_ann_cat$c'),
                  selected: _annFilterCat == c,
                  onSelected: () => setState(() => _annFilterCat = c),
                ),
            ],
          ),
          const SizedBox(height: 12),
          if (filtered.isEmpty)
            EmptyStateBox(message: context.tr('content_ann_empty'), icon: Icons.campaign_outlined)
          else
            ExpressiveListGroup(
              children: filtered.map((a) {
                final id = (a['id'] as num?)?.toInt() ?? 0;
                final title = (a['title'] ?? '').toString();
                final body = (a['body'] ?? a['content'] ?? '').toString();
                final banner = (a['banner_path'] ?? '').toString().trim();
                final enabled = a['enabled'] != false;
                final sortOrder = (a['sort_order'] as num?)?.toInt() ?? 0;
                final pinned = sortOrder < 0;
                final cat = ((a['notification_category'] ?? a['category']) as num?)?.toInt() ?? 1;
                final catKey = 'content_ann_cat${(cat >= 1 && cat <= 6) ? cat : 1}';
                return Padding(
                  padding: const EdgeInsets.all(14),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: Wrap(
                              spacing: 6,
                              runSpacing: 4,
                              crossAxisAlignment: WrapCrossAlignment.center,
                              children: [
                                if (pinned)
                                  InlineBadge(
                                    icon: Icons.push_pin,
                                    label: context.tr('ann_pinned'),
                                    backgroundColor: cs.primaryContainer,
                                    foregroundColor: cs.onPrimaryContainer,
                                  ),
                                InlineBadge(label: context.tr(catKey)),
                                if (!enabled)
                                  InlineBadge(
                                    label: context.tr('ann_disabled'),
                                    backgroundColor: cs.errorContainer,
                                    foregroundColor: cs.onErrorContainer,
                                  ),
                              ],
                            ),
                          ),
                          const SizedBox(width: 8),
                          Switch(
                            value: enabled,
                            onChanged: (v) async {
                              await widget.bridge.toggleAnnouncement(id);
                              await _refresh();
                            },
                          ),
                        ],
                      ),
                      const SizedBox(height: 8),
                      Row(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          if (banner.isNotEmpty) ...[
                            GameAssetImage.fromUrl(
                              path: _resolveBannerDisplayPath(banner),
                              baseUrl: widget.bridge.baseUrl,
                              width: 88,
                              height: 50,
                              borderRadius: 8,
                              caption: title,
                            ),
                            const SizedBox(width: 12),
                          ],
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  title,
                                  style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                                ),
                                if (body.isNotEmpty) ...[
                                  const SizedBox(height: 4),
                                  Text(
                                    body,
                                    maxLines: 2,
                                    overflow: TextOverflow.ellipsis,
                                    style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                  ),
                                ],
                              ],
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 10),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: [
                          OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              visualDensity: VisualDensity.compact,
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                            ),
                            onPressed: () async {
                              await widget.bridge.pinAnnouncement(id);
                              await _refresh();
                            },
                            icon: Icon(pinned ? Icons.push_pin : Icons.push_pin_outlined, size: 16),
                            label: Text(pinned ? context.tr('ann_unpin') : context.tr('ann_pin')),
                          ),
                          OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              visualDensity: VisualDensity.compact,
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                            ),
                            onPressed: () => _openAnnouncementPreviewDialog(a),
                            icon: const Icon(Icons.visibility_outlined, size: 16),
                            label: Text(context.tr('ann_preview')),
                          ),
                          OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              visualDensity: VisualDensity.compact,
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                            ),
                            onPressed: () => _openAnnouncementDialog(a),
                            icon: const Icon(Icons.edit_outlined, size: 16),
                            label: Text(context.tr('ann_edit')),
                          ),
                          OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              visualDensity: VisualDensity.compact,
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                            ),
                            onPressed: () async {
                              await widget.bridge.deleteAnnouncement(id);
                              await _refresh();
                            },
                            icon: const Icon(Icons.delete_outline, size: 16),
                            label: Text(context.tr('common_delete')),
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
    );
  }

  Future<void> _openLoginBonusDialog() async {
    final titleCtrl = TextEditingController(text: context.tr('content_lb_default_title'));
    final qtyCtrl = TextEditingController(text: '300');
    final daysCtrl = TextEditingController(text: '7');
    final ok = await showResponsiveSheet<bool>(
      context: context,
      title: context.tr('content_lb_new'),
      builder: (ctx) => Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          TextField(controller: titleCtrl, decoration: InputDecoration(labelText: ctx.tr('ud_name'))),
          const SizedBox(height: 10),
          ResponsiveFormRow(
            mobileColumns: 2,
            children: [
              TextField(controller: daysCtrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: ctx.tr('content_lb_days'))),
              TextField(controller: qtyCtrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: ctx.tr('content_lb_daily_jewel'))),
            ],
          ),
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(false), child: Text(context.tr('common_cancel'))),
        FilledButton(onPressed: () => Navigator.of(context).pop(true), child: Text(context.tr('common_save'))),
      ],
    );
    final title = titleCtrl.text.trim();
    final days = int.tryParse(daysCtrl.text.trim()) ?? 7;
    final qty = int.tryParse(qtyCtrl.text.trim()) ?? 300;
    titleCtrl.dispose();
    qtyCtrl.dispose();
    daysCtrl.dispose();
    if (ok != true || title.isEmpty) return;
    final rewards = List.generate(
      days.clamp(1, 30),
      (i) => {'day': i + 1, 'thing_type': 13, 'thing_id': 0, 'thing_quantity': qty},
    );
    final res = await widget.bridge.saveLoginBonus({
      'title': title,
      'enabled': true,
      'rewards': rewards,
    });
    if (!mounted) return;
    _snack(res?['ok'] == true ? context.tr('content_lb_saved') : context.tr('common_save_failed'));
    await _refresh();
  }

  Widget _buildLoginBonusesTab() {
    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
        children: [
          SectionHeader(
            title: context.trFmt('content_lb_title', {'n': _loginBonuses.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 12),
          if (_loginBonuses.isEmpty)
            EmptyStateBox(message: context.tr('content_lb_empty'), icon: Icons.card_giftcard_outlined)
          else
            ExpressiveListGroup(
              children: _loginBonuses.map((lb) {
                final id = (lb['id'] as num?)?.toInt() ?? 0;
                final rewards = (lb['rewards'] as List<dynamic>? ?? []);
                return ListTile(
                  title: Text('${lb['title'] ?? '#$id'}'),
                  subtitle: Text(context.trFmt('content_lb_summary', {
                    'days': rewards.length,
                    'state': lb['enabled'] == true ? context.tr('common_enabled') : context.tr('common_disabled'),
                  })),
                  trailing: IconButton(
                    icon: const Icon(Icons.delete_outline),
                    onPressed: () async {
                      await widget.bridge.deleteLoginBonus(id);
                      await _refresh();
                    },
                  ),
                );
              }).toList(),
            ),
        ],
      ),
    );
  }

  Future<void> _openCdkeyDialog() async {
    final codeCtrl = TextEditingController();
    final titleCtrl = TextEditingController(text: context.tr('content_cdkey_default_title'));
    final qtyCtrl = TextEditingController(text: '3000');
    final maxUsesCtrl = TextEditingController(text: '100');
    int tType = 13;
    final tidCtrl = TextEditingController(text: '0');
    final ok = await showResponsiveSheet<bool>(
      context: context,
      title: context.tr('content_cdkey_new'),
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setS) => Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            TextField(controller: codeCtrl, decoration: InputDecoration(labelText: ctx.tr('content_cdkey_code'))),
            const SizedBox(height: 10),
            TextField(controller: titleCtrl, decoration: InputDecoration(labelText: ctx.tr('mail_title'))),
            const SizedBox(height: 10),
            TextField(controller: maxUsesCtrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: ctx.tr('content_cdkey_max_uses'))),
            const SizedBox(height: 10),
            DropdownButtonFormField<int>(
              initialValue: tType,
              isExpanded: true,
              decoration: InputDecoration(labelText: ctx.tr('content_cdkey_reward_type')),
              items: kThingTypeLabels.keys
                  .map((k) => DropdownMenuItem(value: k, child: Text('$k · ${localizedThingTypeLabel(ctx, k)}', overflow: TextOverflow.ellipsis)))
                  .toList(),
              onChanged: (v) => setS(() => tType = v ?? 13),
            ),
            const SizedBox(height: 10),
            ResponsiveFormRow(
              mobileColumns: 2,
              children: [
                TextField(controller: tidCtrl, keyboardType: TextInputType.number, decoration: const InputDecoration(labelText: 'MasterID')),
                TextField(controller: qtyCtrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: ctx.tr('mail_qty'))),
              ],
            ),
          ],
        ),
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(false), child: Text(context.tr('common_cancel'))),
        FilledButton(onPressed: () => Navigator.of(context).pop(true), child: Text(context.tr('common_create'))),
      ],
    );
    final code = codeCtrl.text.trim();
    final title = titleCtrl.text.trim();
    final maxUses = int.tryParse(maxUsesCtrl.text.trim()) ?? 100;
    final tid = int.tryParse(tidCtrl.text.trim()) ?? 0;
    final qty = int.tryParse(qtyCtrl.text.trim()) ?? 3000;
    codeCtrl.dispose();
    titleCtrl.dispose();
    qtyCtrl.dispose();
    maxUsesCtrl.dispose();
    tidCtrl.dispose();
    if (ok != true) return;
    final res = await widget.bridge.saveCdkey({
      if (code.isNotEmpty) 'code': code,
      'title': title,
      'max_uses': maxUses,
      'rewards': [
        {'thing_type': tType, 'thing_id': tid, 'thing_quantity': qty},
      ],
    });
    if (!mounted) return;
    _snack(res?['ok'] == true ? context.trFmt('content_cdkey_created', {'code': res?['code'] ?? ''}) : context.tr('common_op_failed'));
    await _refresh();
  }

  Future<void> _openWebShopDialog() async {
    final titleCtrl = TextEditingController(text: context.tr('content_shop_default_title'));
    final descCtrl = TextEditingController(text: context.tr('content_shop_default_desc'));
    final qtyCtrl = TextEditingController(text: '1500');
    final limitCtrl = TextEditingController(text: '1');
    final ok = await showResponsiveSheet<bool>(
      context: context,
      title: context.tr('content_shop_new'),
      builder: (ctx) => Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          TextField(controller: titleCtrl, decoration: InputDecoration(labelText: ctx.tr('ud_name'))),
          const SizedBox(height: 10),
          TextField(controller: descCtrl, decoration: InputDecoration(labelText: ctx.tr('content_event_desc'))),
          const SizedBox(height: 10),
          ResponsiveFormRow(
            mobileColumns: 2,
            children: [
              TextField(controller: qtyCtrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: localizedThingTypeLabel(ctx, 13))),
              TextField(controller: limitCtrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: ctx.tr('content_shop_limit'))),
            ],
          ),
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(false), child: Text(context.tr('common_cancel'))),
        FilledButton(onPressed: () => Navigator.of(context).pop(true), child: Text(context.tr('common_create'))),
      ],
    );
    final title = titleCtrl.text.trim();
    final desc = descCtrl.text.trim();
    final qty = int.tryParse(qtyCtrl.text.trim()) ?? 1500;
    final limit = int.tryParse(limitCtrl.text.trim()) ?? 1;
    titleCtrl.dispose();
    descCtrl.dispose();
    qtyCtrl.dispose();
    limitCtrl.dispose();
    if (ok != true || title.isEmpty) return;
    final res = await widget.bridge.saveWebShopOffer({
      'title': title,
      'description': desc,
      'max_claims': limit,
      'enabled': true,
      'rewards': [
        {'thing_type': 13, 'thing_id': 0, 'thing_quantity': qty},
      ],
    });
    if (!mounted) return;
    _snack(res?['ok'] == true ? context.tr('content_shop_saved') : context.tr('common_save_failed'));
    await _refresh();
  }

  Widget _buildCdkeyAndShopTab({required bool includeShop}) {
    final cs = Theme.of(context).colorScheme;
    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
        children: [
          SectionHeader(
            title: context.trFmt('content_cdkey_title', {'n': _cdkeys.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 10),
          if (_cdkeys.isEmpty)
            EmptyStateBox(message: context.tr('content_cdkey_empty'), icon: Icons.confirmation_number_outlined)
          else
            ExpressiveListGroup(
              children: _cdkeys.map((c) {
                final code = (c['code'] ?? '').toString();
                return Padding(
                  padding: const EdgeInsets.all(14),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: Text(
                              '$code · ${c['title'] ?? ''}',
                              style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                            ),
                          ),
                          const SizedBox(width: 8),
                          InlineBadge(
                            label: '${c['used_count'] ?? 0}/${c['max_uses'] ?? 1}',
                          ),
                        ],
                      ),
                      const SizedBox(height: 2),
                      Text(
                        context.trFmt('content_cdkey_used', {'used': c['used_count'] ?? 0, 'max': c['max_uses'] ?? 1}),
                        style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                      ),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: [
                          OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              visualDensity: VisualDensity.compact,
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                            ),
                            onPressed: () async {
                              final ok = await copyTextToClipboard(code);
                              if (!mounted) return;
                              _snack(ok ? context.tr('common_copied') : context.tr('common_op_failed'));
                            },
                            icon: const Icon(Icons.copy, size: 16),
                            label: Text(context.tr('common_copy')),
                          ),
                          OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              visualDensity: VisualDensity.compact,
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                            ),
                            onPressed: () async {
                              await widget.bridge.deleteCdkey(code);
                              await _refresh();
                            },
                            icon: const Icon(Icons.delete_outline, size: 16),
                            label: Text(context.tr('common_delete')),
                          ),
                        ],
                      ),
                    ],
                  ),
                );
              }).toList(),
            ),
          if (includeShop) ...[
            const SizedBox(height: 20),
            SectionHeader(
              title: context.trFmt('content_shop_title', {'n': _webShopOffers.length}),
              trailing: FilledButton.tonalIcon(
                onPressed: _openWebShopDialog,
                icon: const Icon(Icons.add_shopping_cart, size: 18),
                label: Text(context.tr('content_shop_new')),
              ),
            ),
            const SizedBox(height: 10),
            if (_webShopOffers.isEmpty)
              EmptyStateBox(message: context.tr('content_shop_empty'), icon: Icons.storefront_outlined)
            else
              ExpressiveListGroup(
                children: _webShopOffers.map((o) {
                  final id = (o['id'] as num?)?.toInt() ?? 0;
                  return ListTile(
                    title: Text('${o['title'] ?? 'Offer #$id'}'),
                    subtitle: Text(context.trFmt('content_shop_limit_desc', {'desc': o['description'] ?? '', 'max': o['max_claims'] ?? 1})),
                    trailing: IconButton(
                      icon: const Icon(Icons.delete_outline),
                      onPressed: () async {
                        await widget.bridge.deleteWebShopOffer(id);
                        await _refresh();
                      },
                    ),
                  );
                }).toList(),
              ),
          ],
        ],
      ),
    );
  }

  Widget _buildStaticMediaTab() {
    final cs = Theme.of(context).colorScheme;
    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
        children: [
          SectionHeader(
            title: context.trFmt('content_media_title', {'n': _staticMedia.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 12),
          if (_staticMedia.isEmpty)
            EmptyStateBox(message: context.tr('content_media_empty'), icon: Icons.perm_media_outlined)
          else
            ExpressiveListGroup(
              children: _staticMedia.map((f) {
                final name = (f['name'] ?? '').toString();
                final url = (f['url'] ?? '${widget.bridge.baseUrl}/static/$name').toString();
                final size = f['size_bytes'] ?? f['size'] ?? 0;
                return Padding(
                  padding: const EdgeInsets.all(14),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          if (_isImageFilename(name))
                            GameAssetImage.fromUrl(
                              path: url,
                              baseUrl: widget.bridge.baseUrl,
                              width: 48,
                              height: 48,
                              borderRadius: 8,
                              caption: name,
                            )
                          else
                            const Icon(Icons.insert_drive_file_outlined, size: 32),
                          const SizedBox(width: 12),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  name,
                                  style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                                ),
                                const SizedBox(height: 2),
                                Text(
                                  '$size B · $url',
                                  maxLines: 2,
                                  overflow: TextOverflow.ellipsis,
                                  style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                ),
                              ],
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: [
                          OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              visualDensity: VisualDensity.compact,
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                            ),
                            onPressed: () async {
                              final ok = await copyTextToClipboard(url);
                              if (!mounted) return;
                              _snack(ok ? context.tr('common_copied') : context.tr('common_op_failed'));
                            },
                            icon: const Icon(Icons.copy, size: 16),
                            label: Text(context.tr('users_copy_link')),
                          ),
                          OutlinedButton.icon(
                            style: OutlinedButton.styleFrom(
                              visualDensity: VisualDensity.compact,
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                            ),
                            onPressed: () async {
                              await widget.bridge.deleteStaticMedia(name);
                              await _refresh();
                            },
                            icon: const Icon(Icons.delete_outline, size: 16),
                            label: Text(context.tr('common_delete')),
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
    );
  }
}

bool _isImageFilename(String name) {
  final lower = name.toLowerCase();
  return lower.endsWith('.png') ||
      lower.endsWith('.jpg') ||
      lower.endsWith('.jpeg') ||
      lower.endsWith('.webp') ||
      lower.endsWith('.gif');
}

String _resolveBannerDisplayPath(String banner) {
  final b = banner.trim();
  if (b.isEmpty) return '';
  if (b.startsWith('http://') || b.startsWith('https://') || b.startsWith('/')) {
    return b;
  }
  return '/production/static-assets/$b';
}

class _AnnouncementEditorPage extends StatefulWidget {
  final SodBridge bridge;
  final Map<String, dynamic>? existing;
  final List<Map<String, dynamic>> events;
  final List<Map<String, dynamic>> staticMedia;
  final ValueChanged<List<Map<String, dynamic>>> onMediaRefreshed;

  const _AnnouncementEditorPage({
    required this.bridge,
    this.existing,
    required this.events,
    required this.staticMedia,
    required this.onMediaRefreshed,
  });

  @override
  State<_AnnouncementEditorPage> createState() => _AnnouncementEditorPageState();
}

class _AnnouncementEditorPageState extends State<_AnnouncementEditorPage>
    with SingleTickerProviderStateMixin {
  late final TabController _tabCtrl;
  late final TextEditingController _titleCtrl;
  late final TextEditingController _bodyCtrl;
  late final TextEditingController _bannerCtrl;
  late final TextEditingController _sortCtrl;
  late final TextEditingController _startCtrl;
  late final TextEditingController _endCtrl;
  late int _cat;
  late int _tabCat;
  late bool _isConfirmation;
  late bool _enabled;
  late List<Map<String, dynamic>> _media;
  bool _uploading = false;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    _tabCtrl = TabController(length: 3, vsync: this);
    _tabCtrl.addListener(() {
      if (mounted && !_tabCtrl.indexIsChanging) {
        setState(() {});
      }
    });
    final e = widget.existing;
    _titleCtrl = TextEditingController(text: (e?['title'] ?? '').toString());
    _bodyCtrl = TextEditingController(text: (e?['body'] ?? e?['content'] ?? '').toString());
    _bannerCtrl = TextEditingController(text: (e?['banner_path'] ?? '').toString());
    _sortCtrl = TextEditingController(text: '${e?['sort_order'] ?? 0}');
    _startCtrl = TextEditingController(text: (e?['start_at'] ?? '').toString());
    _endCtrl = TextEditingController(text: (e?['end_at'] ?? '').toString());
    int c = ((e?['notification_category'] ?? e?['category']) as num?)?.toInt() ?? 1;
    if (c < 1 || c > 6) c = 1;
    _cat = c;
    int tc = ((e?['notification_tab_category']) as num?)?.toInt() ?? 1;
    if (tc < 1 || tc > 3) tc = 1;
    _tabCat = tc;
    _isConfirmation = e?['is_confirmation'] == true;
    _enabled = e == null ? true : e['enabled'] != false;
    _media = List<Map<String, dynamic>>.from(widget.staticMedia);
  }

  @override
  void dispose() {
    _tabCtrl.dispose();
    _titleCtrl.dispose();
    _bodyCtrl.dispose();
    _bannerCtrl.dispose();
    _sortCtrl.dispose();
    _startCtrl.dispose();
    _endCtrl.dispose();
    super.dispose();
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<String?> _uploadStaticImageFile() async {
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null) return null;
    final res = await widget.bridge.uploadStaticMedia(
      name: picked.name,
      bytes: picked.bytes,
    );
    if (!mounted) return null;
    if (res?['ok'] == true) {
      final url = (res?['url'] ?? '/static/${res?['name'] ?? picked.name}').toString();
      _snack(context.trFmt('content_media_uploaded', {'name': picked.name}));
      final refreshed = await widget.bridge.fetchStaticMedia();
      if (mounted) {
        setState(() => _media = refreshed);
        widget.onMediaRefreshed(refreshed);
      }
      return url;
    }
    final err = (res?['error'] ?? '').toString().trim();
    _snack(err.isEmpty ? context.tr('content_media_upload_fail') : err);
    return null;
  }

  Future<String?> _pickBannerFromLibrary() async {
    final uploadedImages = _media
        .map((m) => (m['name'] ?? '').toString())
        .where((n) => n.isNotEmpty && _isImageFilename(n))
        .toList();
    final eventPresets = <String>[
      for (final e in widget.events.take(8))
        'game_event_${e['id'] ?? e['event_id'] ?? ''}.png',
      'game_event_20001.png',
      'game_gacha_10001.png',
    ].where((s) => !s.contains('_.png')).toSet().toList();

    return showResponsiveSheet<String>(
      context: context,
      title: context.tr('ann_choose_banner'),
      builder: (ctx) => Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (uploadedImages.isNotEmpty) ...[
            Text('/static', style: Theme.of(ctx).textTheme.labelMedium),
            const SizedBox(height: 6),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: uploadedImages.map((name) {
                final path = '/static/$name';
                return InkWell(
                  onTap: () => Navigator.of(ctx).pop(path),
                  child: SizedBox(
                    width: 112,
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        GameAssetImage.fromUrl(
                          path: path,
                          baseUrl: widget.bridge.baseUrl,
                          width: 112,
                          height: 56,
                          borderRadius: 6,
                          enableLightbox: false,
                        ),
                        const SizedBox(height: 2),
                        Text(name, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 11)),
                      ],
                    ),
                  ),
                );
              }).toList(),
            ),
            const SizedBox(height: 12),
          ],
          Text(ctx.tr('ann_pick_game_banner'), style: Theme.of(ctx).textTheme.labelMedium),
          const SizedBox(height: 6),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: eventPresets.map((stem) {
              return ActionChip(
                label: Text(stem, style: const TextStyle(fontSize: 12)),
                onPressed: () => Navigator.of(ctx).pop(stem),
              );
            }).toList(),
          ),
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(context.tr('common_cancel'))),
      ],
    );
  }

  Future<void> _pickDateTime(TextEditingController ctrl) async {
    final existing = DateTime.tryParse(ctrl.text.trim())?.toLocal() ?? DateTime.now();
    final date = await showDatePicker(
      context: context,
      initialDate: existing,
      firstDate: DateTime(2020),
      lastDate: DateTime(2040),
    );
    if (date == null || !mounted) return;
    final time = await showTimePicker(
      context: context,
      initialTime: TimeOfDay.fromDateTime(existing),
    );
    if (!mounted) return;
    final combined = DateTime(
      date.year,
      date.month,
      date.day,
      time?.hour ?? existing.hour,
      time?.minute ?? existing.minute,
    );
    setState(() {
      ctrl.text = combined.toUtc().toIso8601String();
    });
  }

  String _formatDateTimeDisplay(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isEmpty) return '';
    final dt = DateTime.tryParse(trimmed)?.toLocal();
    if (dt == null) return trimmed;
    String p2(int n) => n.toString().padLeft(2, '0');
    return '${dt.year}-${p2(dt.month)}-${p2(dt.day)} ${p2(dt.hour)}:${p2(dt.minute)}';
  }

  void _insertBodySnippet(String snippet) {
    final text = _bodyCtrl.text;
    final sel = _bodyCtrl.selection;
    final int start;
    final int end;
    if (sel.isValid && sel.start >= 0 && sel.end <= text.length) {
      start = sel.start;
      end = sel.end;
    } else {
      start = text.length;
      end = text.length;
    }
    final prefix = (start > 0 && text[start - 1] != '\n' && snippet.startsWith('#'))
        ? '\n'
        : '';
    final inserted = '$prefix$snippet';
    final nextText = text.replaceRange(start, end, inserted);
    setState(() {
      _bodyCtrl.value = TextEditingValue(
        text: nextText,
        selection: TextSelection.collapsed(offset: start + inserted.length),
      );
    });
  }

  void _wrapBodySelection(String before, String after, {String placeholder = ''}) {
    final text = _bodyCtrl.text;
    final sel = _bodyCtrl.selection;
    final int start;
    final int end;
    if (sel.isValid && sel.start >= 0 && sel.end <= text.length) {
      start = sel.start;
      end = sel.end;
    } else {
      start = text.length;
      end = text.length;
    }
    final selected = text.substring(start, end);
    final inner = selected.isEmpty ? placeholder : selected;
    final replacement = '$before$inner$after';
    final nextText = text.replaceRange(start, end, replacement);
    setState(() {
      _bodyCtrl.value = TextEditingValue(
        text: nextText,
        selection: selected.isEmpty
            ? TextSelection(
                baseOffset: start + before.length,
                extentOffset: start + before.length + placeholder.length,
              )
            : TextSelection.collapsed(offset: start + replacement.length),
      );
    });
  }

  void _insertLinePrefix(String prefix) {
    final text = _bodyCtrl.text;
    final sel = _bodyCtrl.selection;
    final pos = (sel.isValid && sel.start >= 0 && sel.start <= text.length)
        ? sel.start
        : text.length;
    final lineStart = pos == 0 ? 0 : text.lastIndexOf('\n', pos - 1) + 1;
    final nextText = text.replaceRange(lineStart, lineStart, prefix);
    setState(() {
      _bodyCtrl.value = TextEditingValue(
        text: nextText,
        selection: TextSelection.collapsed(offset: pos + prefix.length),
      );
    });
  }

  Future<void> _importMarkdownFile() async {
    final importedMsg = context.tr('ann_md_imported');
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null || !mounted) return;
    var content = utf8.decode(picked.bytes, allowMalformed: true);
    if (content.startsWith('\uFEFF')) {
      content = content.substring(1);
    }
    content = content.replaceAll('\r\n', '\n');

    String? parsedTitle;
    String? parsedBanner;
    String? parsedStart;
    String? parsedEnd;
    int? parsedCat;

    final fmMatch = RegExp(r'^---\n([\s\S]*?)\n---\n?').firstMatch(content);
    if (fmMatch != null) {
      final fmBlock = fmMatch.group(1) ?? '';
      for (final rawLine in fmBlock.split('\n')) {
        final idx = rawLine.indexOf(':');
        if (idx <= 0) continue;
        final k = rawLine.substring(0, idx).trim().toLowerCase();
        var v = rawLine.substring(idx + 1).trim();
        if ((v.startsWith('"') && v.endsWith('"') && v.length >= 2) ||
            (v.startsWith("'") && v.endsWith("'") && v.length >= 2)) {
          v = v.substring(1, v.length - 1);
        }
        if (k == 'title' && v.isNotEmpty) parsedTitle = v;
        if ((k == 'banner' || k == 'banner_path') && v.isNotEmpty) parsedBanner = v;
        if (k == 'start_at' && v.isNotEmpty) parsedStart = v;
        if (k == 'end_at' && v.isNotEmpty) parsedEnd = v;
        if (k == 'category') {
          final c = int.tryParse(v);
          if (c != null && c >= 1 && c <= 6) parsedCat = c;
        }
      }
      content = content.substring(fmMatch.end).trimLeft();
    } else if (_titleCtrl.text.trim().isEmpty) {
      final lines = content.split('\n');
      final firstNonEmpty = lines.indexWhere((l) => l.trim().isNotEmpty);
      if (firstNonEmpty >= 0 && lines[firstNonEmpty].trim().startsWith('# ')) {
        parsedTitle = lines[firstNonEmpty].trim().substring(2).trim();
      }
    }

    setState(() {
      if (parsedTitle != null && parsedTitle.isNotEmpty) {
        _titleCtrl.text = parsedTitle;
      }
      if (parsedBanner != null) _bannerCtrl.text = parsedBanner;
      if (parsedStart != null) _startCtrl.text = parsedStart;
      if (parsedEnd != null) _endCtrl.text = parsedEnd;
      if (parsedCat != null) _cat = parsedCat;
      _bodyCtrl.text = content.trimRight();
    });
    _snack(importedMsg);
  }

  Future<void> _exportMarkdownFile() async {
    final copiedMsg = context.tr('common_copied');
    final rawTitle = _titleCtrl.text.trim();
    final safeBase = (rawTitle.isEmpty ? 'announcement' : rawTitle)
        .replaceAll(RegExp(r'[\\/:*?"<>|]+'), '_')
        .replaceAll(RegExp(r'\s+'), '_');
    final filename = '$safeBase.md';
    final content = _bodyCtrl.text;
    if (kIsWeb) {
      storage.downloadWebBytes(
        filename,
        Uint8List.fromList(utf8.encode(content)),
        mimeType: 'text/markdown; charset=utf-8',
      );
      return;
    }
    final ok = await copyTextToClipboard(content);
    if (!mounted || !ok) return;
    _snack(copiedMsg);
  }

  Color _catBg(ColorScheme cs, int cat) {
    switch (cat) {
      case 2:
        return cs.tertiaryContainer;
      case 3:
      case 4:
        return cs.primaryContainer;
      case 5:
        return cs.secondaryContainer;
      case 6:
        return cs.errorContainer;
      default:
        return cs.surfaceContainerHighest;
    }
  }

  Color _catFg(ColorScheme cs, int cat) {
    switch (cat) {
      case 2:
        return cs.onTertiaryContainer;
      case 3:
      case 4:
        return cs.onPrimaryContainer;
      case 5:
        return cs.onSecondaryContainer;
      case 6:
        return cs.onErrorContainer;
      default:
        return cs.onSurfaceVariant;
    }
  }

  Future<void> _submit() async {
    final t = _titleCtrl.text.trim();
    if (t.isEmpty) {
      _snack(context.tr('ann_title_required'));
      return;
    }
    final id = (widget.existing?['id'] as num?)?.toInt() ?? 0;
    setState(() => _saving = true);
    final res = await widget.bridge.saveAnnouncement({
      if (id > 0) 'id': id,
      'title': t,
      'notification_category': _cat,
      'notification_tab_category': _tabCat,
      'banner_path': _bannerCtrl.text.trim(),
      'sort_order': int.tryParse(_sortCtrl.text.trim()) ?? 0,
      'is_confirmation': _isConfirmation,
      'start_at': _startCtrl.text.trim(),
      'end_at': _endCtrl.text.trim(),
      'body': _bodyCtrl.text.trim(),
      'enabled': _enabled,
    });
    if (!mounted) return;
    setState(() => _saving = false);
    if (res?['ok'] == true) {
      Navigator.of(context).pop(true);
    } else {
      _snack(context.tr('content_ann_fail'));
    }
  }

  Widget _buildBasicTab(BuildContext context) {
    final bannerPath = _bannerCtrl.text.trim();
    final startDisplay = _formatDateTimeDisplay(_startCtrl.text);
    final endDisplay = _formatDateTimeDisplay(_endCtrl.text);

    return ResponsiveBody(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
      children: [
        SectionHeader(title: context.tr('ann_section_basic')),
        const SizedBox(height: 8),
        ExpressiveHeroCard(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              TextField(
                controller: _titleCtrl,
                decoration: InputDecoration(labelText: context.tr('mail_title')),
              ),
              const SizedBox(height: 12),
              ResponsiveFormRow(
                mobileColumns: 1,
                children: [
                  DropdownButtonFormField<int>(
                    initialValue: _cat,
                    isExpanded: true,
                    decoration: InputDecoration(labelText: context.tr('content_ann_cat')),
                    items: [
                      for (final c in [1, 2, 3, 4, 5, 6])
                        DropdownMenuItem(value: c, child: Text(context.tr('content_ann_cat$c'))),
                    ],
                    onChanged: (v) => setState(() => _cat = v ?? 1),
                  ),
                  DropdownButtonFormField<int>(
                    initialValue: _tabCat,
                    isExpanded: true,
                    decoration: InputDecoration(labelText: context.tr('ann_tab_cat')),
                    items: [
                      DropdownMenuItem(value: 1, child: Text('Tab 1 (${context.tr('content_ann_cat1')})')),
                      DropdownMenuItem(value: 2, child: Text('Tab 2 (${context.tr('content_ann_cat2')})')),
                      DropdownMenuItem(value: 3, child: Text('Tab 3 (${context.tr('content_ann_cat3')})')),
                    ],
                    onChanged: (v) => setState(() => _tabCat = v ?? 1),
                  ),
                  TextField(
                    controller: _sortCtrl,
                    keyboardType: const TextInputType.numberWithOptions(signed: true),
                    decoration: InputDecoration(labelText: context.tr('ann_sort_order')),
                  ),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(height: 18),
        SectionHeader(title: context.tr('ann_section_banner')),
        const SizedBox(height: 8),
        ExpressiveHeroCard(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (bannerPath.isNotEmpty) ...[
                Stack(
                  children: [
                    GameAssetImage.fromUrl(
                      path: _resolveBannerDisplayPath(bannerPath),
                      baseUrl: widget.bridge.baseUrl,
                      width: double.infinity,
                      height: 196,
                      fit: BoxFit.cover,
                      borderRadius: 16,
                      enableLightbox: true,
                      caption: _titleCtrl.text.trim(),
                    ),
                    Positioned(
                      top: 8,
                      right: 8,
                      child: IconButton.filledTonal(
                        tooltip: context.tr('ud_ban_clear_time'),
                        icon: const Icon(Icons.close, size: 18),
                        onPressed: () => setState(() => _bannerCtrl.clear()),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
              ],
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  FilledButton.tonalIcon(
                    onPressed: _uploading
                        ? null
                        : () async {
                            setState(() => _uploading = true);
                            final url = await _uploadStaticImageFile();
                            if (!mounted) return;
                            setState(() {
                              _uploading = false;
                              if (url != null) _bannerCtrl.text = url;
                            });
                          },
                    icon: const Icon(Icons.upload, size: 16),
                    label: Text(context.tr('ann_upload_banner')),
                  ),
                  OutlinedButton.icon(
                    onPressed: () async {
                      final picked = await _pickBannerFromLibrary();
                      if (picked != null && mounted) {
                        setState(() => _bannerCtrl.text = picked);
                      }
                    },
                    icon: const Icon(Icons.photo_library_outlined, size: 16),
                    label: Text(context.tr('ann_choose_banner')),
                  ),
                ],
              ),
              const SizedBox(height: 10),
              TextField(
                controller: _bannerCtrl,
                onChanged: (_) => setState(() {}),
                decoration: InputDecoration(
                  labelText: context.tr('ann_banner'),
                  hintText: '/static/banner.png · game_event_20001.png',
                  suffixIcon: bannerPath.isEmpty
                      ? null
                      : IconButton(
                          tooltip: context.tr('ud_ban_clear_time'),
                          icon: const Icon(Icons.close, size: 18),
                          onPressed: () => setState(() => _bannerCtrl.clear()),
                        ),
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: 18),
        SectionHeader(title: context.tr('ann_section_schedule')),
        const SizedBox(height: 8),
        ExpressiveListGroup(
          children: [
            ListTile(
              leading: const Icon(Icons.schedule_outlined, size: 20),
              title: Text(context.tr('ann_start_at')),
              subtitle: Text(
                startDisplay.isEmpty ? context.tr('ann_time_unset') : startDisplay,
              ),
              trailing: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (startDisplay.isNotEmpty)
                    IconButton(
                      tooltip: context.tr('ud_ban_clear_time'),
                      icon: const Icon(Icons.close, size: 18),
                      onPressed: () => setState(() => _startCtrl.clear()),
                    ),
                  const Icon(Icons.chevron_right, size: 20),
                ],
              ),
              onTap: () => _pickDateTime(_startCtrl),
            ),
            ListTile(
              leading: const Icon(Icons.event_busy_outlined, size: 20),
              title: Text(context.tr('ann_end_at')),
              subtitle: Text(
                endDisplay.isEmpty ? context.tr('ann_time_unset') : endDisplay,
              ),
              trailing: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (endDisplay.isNotEmpty)
                    IconButton(
                      tooltip: context.tr('ud_ban_clear_time'),
                      icon: const Icon(Icons.close, size: 18),
                      onPressed: () => setState(() => _endCtrl.clear()),
                    ),
                  const Icon(Icons.chevron_right, size: 20),
                ],
              ),
              onTap: () => _pickDateTime(_endCtrl),
            ),
            SwitchListTile(
              secondary: const Icon(Icons.visibility_outlined, size: 20),
              title: Text(context.tr('common_enabled')),
              value: _enabled,
              onChanged: (v) => setState(() => _enabled = v),
            ),
            SwitchListTile(
              secondary: const Icon(Icons.notification_important_outlined, size: 20),
              title: Text(context.tr('ann_confirmation')),
              value: _isConfirmation,
              onChanged: (v) => setState(() => _isConfirmation = v),
            ),
          ],
        ),
      ],
    );
  }

  Widget _buildEditTab(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final raw = _bodyCtrl.text;
    final lines = raw.isEmpty ? 0 : '\n'.allMatches(raw).length + 1;

    return ResponsiveBody(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
      children: [
        ExpressiveHeroCard(
          padding: const EdgeInsets.all(14),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    label: Text(context.tr('ann_fmt_h1')),
                    onPressed: () => _insertLinePrefix('# '),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    label: Text(context.tr('ann_fmt_h2')),
                    onPressed: () => _insertLinePrefix('## '),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    label: const Text('H3'),
                    onPressed: () => _insertLinePrefix('### '),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    avatar: const Icon(Icons.format_bold, size: 16),
                    label: const Text('B'),
                    onPressed: () => _wrapBodySelection('**', '**', placeholder: 'text'),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    avatar: const Icon(Icons.format_italic, size: 16),
                    label: const Text('I'),
                    onPressed: () => _wrapBodySelection('*', '*', placeholder: 'text'),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    avatar: const Icon(Icons.code, size: 16),
                    label: const Text('Code'),
                    onPressed: () => _wrapBodySelection('`', '`', placeholder: 'code'),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    avatar: const Icon(Icons.format_quote, size: 16),
                    label: const Text('>'),
                    onPressed: () => _insertLinePrefix('> '),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    avatar: const Icon(Icons.format_list_bulleted, size: 16),
                    label: const Text('•'),
                    onPressed: () => _insertLinePrefix('- '),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    avatar: const Icon(Icons.table_chart_outlined, size: 16),
                    label: const Text('Table'),
                    onPressed: () => _insertBodySnippet(
                      '\n| Col 1 | Col 2 |\n| --- | --- |\n| Value 1 | Value 2 |\n',
                    ),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    avatar: const Icon(Icons.link, size: 16),
                    label: const Text('Link'),
                    onPressed: () => _wrapBodySelection('[', '](https://)', placeholder: 'link'),
                  ),
                  ActionChip(
                    visualDensity: VisualDensity.compact,
                    label: const Text('---'),
                    onPressed: () => _insertBodySnippet('\n---\n'),
                  ),
                ],
              ),
              const Divider(height: 18),
              Wrap(
                spacing: 8,
                runSpacing: 6,
                children: [
                  FilledButton.tonalIcon(
                    onPressed: _uploading
                        ? null
                        : () async {
                            setState(() => _uploading = true);
                            final url = await _uploadStaticImageFile();
                            if (!mounted) return;
                            setState(() {
                              _uploading = false;
                              if (url != null) {
                                _insertBodySnippet('\n![image]($url)\n');
                              }
                            });
                          },
                    icon: const Icon(Icons.add_photo_alternate_outlined, size: 16),
                    label: Text(context.tr('ann_insert_image')),
                  ),
                  OutlinedButton.icon(
                    onPressed: () async {
                      final picked = await _pickBannerFromLibrary();
                      if (picked != null && mounted) {
                        _insertBodySnippet('\n![image]($picked)\n');
                      }
                    },
                    icon: const Icon(Icons.photo_library_outlined, size: 16),
                    label: Text(context.tr('ann_insert_existing')),
                  ),
                  OutlinedButton.icon(
                    onPressed: _importMarkdownFile,
                    icon: const Icon(Icons.file_open_outlined, size: 16),
                    label: Text(context.tr('ann_import_md')),
                  ),
                  OutlinedButton.icon(
                    onPressed: _exportMarkdownFile,
                    icon: const Icon(Icons.download_outlined, size: 16),
                    label: Text(context.tr('ann_export_md')),
                  ),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        ExpressiveHeroCard(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              TextField(
                controller: _bodyCtrl,
                minLines: 16,
                maxLines: null,
                keyboardType: TextInputType.multiline,
                onChanged: (_) => setState(() {}),
                style: const TextStyle(
                  fontFamily: 'monospace',
                  fontSize: 13.5,
                  height: 1.55,
                ),
                decoration: InputDecoration(
                  hintText: context.tr('ann_md_placeholder'),
                  border: InputBorder.none,
                  enabledBorder: InputBorder.none,
                  focusedBorder: InputBorder.none,
                  filled: false,
                  contentPadding: EdgeInsets.zero,
                ),
              ),
              const Divider(height: 20),
              Align(
                alignment: Alignment.centerRight,
                child: Text(
                  context.trFmt('ann_md_stats', {'lines': lines, 'chars': raw.length}),
                  style: tt.labelSmall?.copyWith(color: cs.onSurfaceVariant),
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildPreviewTab(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final bannerPath = _bannerCtrl.text.trim();
    final sortOrder = int.tryParse(_sortCtrl.text.trim()) ?? 0;
    final startDisplay = _formatDateTimeDisplay(_startCtrl.text);
    final endDisplay = _formatDateTimeDisplay(_endCtrl.text);

    return ResponsiveBody(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
      children: [
        if (bannerPath.isNotEmpty) ...[
          GameAssetImage.fromUrl(
            path: _resolveBannerDisplayPath(bannerPath),
            baseUrl: widget.bridge.baseUrl,
            width: double.infinity,
            height: 220,
            fit: BoxFit.cover,
            borderRadius: 20,
            enableLightbox: true,
            caption: _titleCtrl.text.trim(),
          ),
          const SizedBox(height: 16),
        ],
        ExpressiveHeroCard(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Wrap(
                spacing: 8,
                runSpacing: 4,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  if (sortOrder < 0)
                    Icon(Icons.push_pin, size: 16, color: cs.primary),
                  InlineBadge(
                    label: context.tr('content_ann_cat$_cat'),
                    backgroundColor: _catBg(cs, _cat),
                    foregroundColor: _catFg(cs, _cat),
                  ),
                  if (startDisplay.isNotEmpty || endDisplay.isNotEmpty)
                    Text(
                      '${startDisplay.isEmpty ? context.tr('ann_time_unset') : startDisplay} ~ ${endDisplay.isEmpty ? context.tr('ann_time_unset') : endDisplay}',
                      style: tt.labelMedium?.copyWith(color: cs.onSurfaceVariant),
                    ),
                ],
              ),
              const SizedBox(height: 10),
              Text(
                _titleCtrl.text.trim().isEmpty
                    ? context.tr('content_ann_new')
                    : _titleCtrl.text.trim(),
                style: tt.headlineSmall?.copyWith(fontWeight: FontWeight.w700),
              ),
            ],
          ),
        ),
        const SizedBox(height: 14),
        ExpressiveHeroCard(
          child: _bodyCtrl.text.trim().isEmpty
              ? EmptyStateBox(
                  message: context.tr('ann_empty_body'),
                  icon: Icons.article_outlined,
                )
              : AnnouncementRichBody(
                  body: _bodyCtrl.text,
                  baseUrl: widget.bridge.baseUrl,
                ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final isEdit = widget.existing != null;

    return Scaffold(
      appBar: AppBar(
        title: Text(isEdit ? context.tr('ann_edit') : context.tr('content_ann_new')),
        bottom: TabBar(
          controller: _tabCtrl,
          tabs: [
            Tab(
              icon: const Icon(Icons.tune_outlined, size: 18),
              text: context.tr('ann_tab_basic'),
            ),
            Tab(
              icon: const Icon(Icons.edit_note_outlined, size: 18),
              text: context.tr('ann_tab_edit'),
            ),
            Tab(
              icon: const Icon(Icons.visibility_outlined, size: 18),
              text: context.tr('ann_tab_preview'),
            ),
          ],
        ),
      ),
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _saving ? null : _submit,
        icon: Icon(isEdit ? Icons.save : Icons.publish),
        label: Text(
          _saving
              ? context.tr('common_saving')
              : (isEdit ? context.tr('common_save') : context.tr('content_ann_publish')),
        ),
      ),
      body: TabBarView(
        controller: _tabCtrl,
        children: [
          _buildBasicTab(context),
          _buildEditTab(context),
          _buildPreviewTab(context),
        ],
      ),
    );
  }
}

class _AdminDiffDraft {
  final TextEditingController levelCtrl;
  final TextEditingController filenameCtrl;
  final TextEditingController contentCtrl;
  bool alreadyEncrypted = false;

  _AdminDiffDraft({bool seedSample = false})
      : levelCtrl = TextEditingController(text: '28'),
        filenameCtrl = TextEditingController(),
        contentCtrl = TextEditingController(
          text: seedSample
              ? '# World Dai Star Custom Notation\n0.000,1,4,0\n1.000,5,4,0\n2.000,9,4,0\n'
              : '',
        );

  void dispose() {
    levelCtrl.dispose();
    filenameCtrl.dispose();
    contentCtrl.dispose();
  }
}

class _ChartEditorPage extends StatefulWidget {
  final SodBridge bridge;
  const _ChartEditorPage({required this.bridge});

  @override
  State<_ChartEditorPage> createState() => _ChartEditorPageState();
}

class _ChartEditorPageState extends State<_ChartEditorPage> {
  final _titleCtrl = TextEditingController(text: '自制演出');
  final _composerCtrl = TextEditingController(text: 'Custom Artist');
  final _lyricCtrl = TextEditingController();
  final _arrangerCtrl = TextEditingController();
  final Set<int> _enabledDiffs = {4};
  final Map<int, _AdminDiffDraft> _drafts = {
    for (final d in kDifficultyNames.keys) d: _AdminDiffDraft(seedSample: d == 4),
  };
  bool _autoUnlock = true;
  bool _saving = false;
  String? _audioFilename;
  String? _audioBase64;
  int _audioByteCount = 0;
  String? _coverFilename;
  String? _coverBase64;
  Uint8List? _coverBytes;

  @override
  void dispose() {
    _titleCtrl.dispose();
    _composerCtrl.dispose();
    _lyricCtrl.dispose();
    _arrangerCtrl.dispose();
    for (final d in _drafts.values) {
      d.dispose();
    }
    super.dispose();
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _submit() async {
    final failMsg = context.tr('common_save_failed');
    final needContentMsg = context.tr('chart_need_diff_content');
    final sortedDiffs = _enabledDiffs.toList()..sort();
    for (final d in sortedDiffs) {
      if (_drafts[d]!.contentCtrl.text.trim().isEmpty) {
        _snack(needContentMsg);
        return;
      }
    }
    setState(() => _saving = true);
    final payload = <String, dynamic>{
      'title': _titleCtrl.text.trim(),
      'composer': _composerCtrl.text.trim(),
      'lyric_writer': _lyricCtrl.text.trim(),
      'arranger': _arrangerCtrl.text.trim(),
      'auto_unlock': _autoUnlock,
      'difficulty': sortedDiffs.first,
      'charts': [
        for (final d in sortedDiffs)
          {
            'difficulty': d,
            'level': int.tryParse(_drafts[d]!.levelCtrl.text.trim()) ?? 28,
            'filename': _drafts[d]!.filenameCtrl.text.trim(),
            'already_encrypted': _drafts[d]!.alreadyEncrypted,
            if (_drafts[d]!.alreadyEncrypted)
              'chart_base64': _drafts[d]!.contentCtrl.text.trim()
            else
              'chart_text': _drafts[d]!.contentCtrl.text,
          },
      ],
    };
    if (_audioBase64 != null && _audioFilename != null) {
      payload['audio_base64'] = _audioBase64;
      payload['audio_filename'] = _audioFilename;
    }
    if (_coverBase64 != null && _coverFilename != null) {
      payload['cover_base64'] = _coverBase64;
      payload['cover_filename'] = _coverFilename;
    }
    final res = await widget.bridge.saveCustomChart(payload);
    if (!mounted) return;
    setState(() => _saving = false);
    if (res?['ok'] == true) {
      Navigator.of(context).pop(true);
    } else {
      _snack((res?['error'] ?? failMsg).toString());
    }
  }

  Future<void> _pickChartFile(int diff) async {
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null || !mounted) return;
    final draft = _drafts[diff]!;
    final lower = picked.name.toLowerCase();
    if (draft.filenameCtrl.text.trim().isEmpty) {
      draft.filenameCtrl.text = picked.name;
    }
    if (lower.endsWith('.enc')) {
      setState(() {
        draft.alreadyEncrypted = true;
        draft.contentCtrl.text = base64Encode(picked.bytes);
      });
    } else {
      try {
        final decoded = utf8.decode(picked.bytes);
        setState(() {
          draft.alreadyEncrypted = false;
          draft.contentCtrl.text = decoded;
        });
      } catch (_) {
        setState(() {
          draft.alreadyEncrypted = true;
          draft.contentCtrl.text = base64Encode(picked.bytes);
        });
      }
    }
  }

  Future<void> _pickAudioFile() async {
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null || !mounted) return;
    setState(() {
      _audioFilename = picked.name;
      _audioByteCount = picked.bytes.length;
      _audioBase64 = base64Encode(picked.bytes);
    });
  }

  Future<void> _pickCoverFile() async {
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null || !mounted) return;
    setState(() {
      _coverFilename = picked.name;
      _coverBytes = picked.bytes;
      _coverBase64 = base64Encode(picked.bytes);
    });
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final sortedDiffs = _enabledDiffs.toList()..sort();

    return Scaffold(
      appBar: AppBar(
        title: Text(context.tr('content_new_chart')),
      ),
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _saving ? null : _submit,
        icon: const Icon(Icons.publish),
        label: Text(_saving ? context.tr('common_saving') : context.tr('common_save')),
      ),
      body: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
        children: [
          SectionHeader(title: context.tr('chart_section_song')),
          const SizedBox(height: 8),
          ExpressiveHeroCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(
                  context.tr('chart_id_auto_hint'),
                  style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                ),
                const SizedBox(height: 12),
                ResponsiveFormRow(
                  mobileColumns: 1,
                  children: [
                    TextField(
                      controller: _titleCtrl,
                      decoration: InputDecoration(labelText: context.tr('mail_title')),
                    ),
                    TextField(
                      controller: _composerCtrl,
                      decoration: InputDecoration(labelText: context.tr('content_chart_composer')),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                ResponsiveFormRow(
                  mobileColumns: 2,
                  children: [
                    TextField(
                      controller: _lyricCtrl,
                      decoration: InputDecoration(labelText: context.tr('chart_lyric_writer')),
                    ),
                    TextField(
                      controller: _arrangerCtrl,
                      decoration: InputDecoration(labelText: context.tr('chart_arranger')),
                    ),
                  ],
                ),
                const SizedBox(height: 6),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: Text(context.tr('content_chart_auto_unlock')),
                  value: _autoUnlock,
                  onChanged: (v) => setState(() => _autoUnlock = v),
                ),
              ],
            ),
          ),
          const SizedBox(height: 18),
          SectionHeader(title: context.tr('chart_section_media')),
          const SizedBox(height: 8),
          ExpressiveHeroCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    OutlinedButton.icon(
                      onPressed: _pickCoverFile,
                      icon: const Icon(Icons.image_outlined, size: 18),
                      label: Text(context.tr('chart_pick_cover')),
                    ),
                    OutlinedButton.icon(
                      onPressed: _pickAudioFile,
                      icon: const Icon(Icons.audiotrack, size: 18),
                      label: Text(context.tr('chart_pick_audio')),
                    ),
                    if (_audioFilename != null)
                      InputChip(
                        label: Text(
                          context.trFmt('chart_audio_selected', {
                            'name': _audioFilename!,
                            'kb': (_audioByteCount / 1024).ceil(),
                          }),
                        ),
                        deleteButtonTooltipMessage: context.tr('chart_clear_audio'),
                        onDeleted: () => setState(() {
                          _audioFilename = null;
                          _audioBase64 = null;
                          _audioByteCount = 0;
                        }),
                      ),
                  ],
                ),
                if (_coverBytes != null) ...[
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      ClipRRect(
                        borderRadius: BorderRadius.circular(12),
                        child: Image.memory(
                          _coverBytes!,
                          width: 84,
                          height: 84,
                          fit: BoxFit.cover,
                        ),
                      ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Text(
                          context.trFmt('chart_cover_selected', {
                            'name': _coverFilename ?? 'cover',
                            'kb': (_coverBytes!.length / 1024).ceil(),
                          }),
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: Theme.of(context).textTheme.bodySmall,
                        ),
                      ),
                      IconButton(
                        tooltip: context.tr('chart_clear_cover'),
                        icon: const Icon(Icons.close, size: 18),
                        onPressed: () => setState(() {
                          _coverFilename = null;
                          _coverBase64 = null;
                          _coverBytes = null;
                        }),
                      ),
                    ],
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(height: 18),
          SectionHeader(
            title: context.trFmt('chart_section_diffs', {'n': sortedDiffs.length}),
          ),
          const SizedBox(height: 8),
          HorizontalFilterBar(
            children: kDifficultyNames.entries.map((e) {
              final d = e.key;
              final selected = _enabledDiffs.contains(d);
              return ExpressiveFilterChip(
                label: '$d · ${e.value}',
                selected: selected,
                onSelected: () {
                  setState(() {
                    if (selected) {
                      if (_enabledDiffs.length > 1) _enabledDiffs.remove(d);
                    } else {
                      _enabledDiffs.add(d);
                    }
                  });
                },
              );
            }).toList(),
          ),
          const SizedBox(height: 10),
          for (final diff in sortedDiffs) ...[
            Builder(builder: (context) {
              final draft = _drafts[diff]!;
              final dName = kDifficultyNames[diff] ?? 'Diff $diff';
              return Padding(
                padding: const EdgeInsets.only(bottom: 12),
                child: ExpressiveHeroCard(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Row(
                        children: [
                          InlineBadge(
                            label: '$diff · $dName',
                            backgroundColor: cs.primaryContainer,
                            foregroundColor: cs.onPrimaryContainer,
                          ),
                          const Spacer(),
                          TextButton.icon(
                            onPressed: () => _pickChartFile(diff),
                            icon: const Icon(Icons.folder_open, size: 18),
                            label: Text(context.tr('chart_import_file')),
                          ),
                        ],
                      ),
                      const SizedBox(height: 8),
                      ResponsiveFormRow(
                        mobileColumns: 2,
                        children: [
                          TextField(
                            controller: draft.levelCtrl,
                            keyboardType: TextInputType.number,
                            decoration: InputDecoration(
                              labelText: context.tr('content_chart_level'),
                            ),
                          ),
                          TextField(
                            controller: draft.filenameCtrl,
                            decoration: InputDecoration(
                              labelText: context.trFmt('content_chart_filename', {'diff': diff}),
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 8),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        title: Text(context.tr('content_chart_encrypted')),
                        value: draft.alreadyEncrypted,
                        onChanged: (v) => setState(() => draft.alreadyEncrypted = v),
                      ),
                      TextField(
                        controller: draft.contentCtrl,
                        minLines: 7,
                        maxLines: 14,
                        style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
                        decoration: InputDecoration(
                          labelText: draft.alreadyEncrypted
                              ? context.tr('content_chart_b64')
                              : context.tr('content_chart_text'),
                          alignLabelWithHint: true,
                        ),
                      ),
                    ],
                  ),
                ),
              );
            }),
          ],
        ],
      ),
    );
  }
}

class _ChartPreviewPage extends StatelessWidget {
  final String title;
  final String text;
  const _ChartPreviewPage({required this.title, required this.text});

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: Text(title)),
      body: SingleChildScrollView(
        padding: const EdgeInsets.all(16),
        child: SelectableText(
          text,
          style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
        ),
      ),
    );
  }
}

class _EventEditorPage extends StatefulWidget {
  final SodBridge bridge;
  final Map<String, dynamic>? existing;
  const _EventEditorPage({required this.bridge, this.existing});

  @override
  State<_EventEditorPage> createState() => _EventEditorPageState();
}

class _EventEditorPageState extends State<_EventEditorPage> {
  late final TextEditingController _nameCtrl;
  late final TextEditingController _descCtrl;
  final _daysCtrl = TextEditingController(text: '14');
  late final TextEditingController _multCtrl;
  late final TextEditingController _featuredCtrl;
  final _reqPtCtrl = TextEditingController(text: '2000');
  final _rIdCtrl = TextEditingController(text: '0');
  final _rQtyCtrl = TextEditingController(text: '1000');

  late int _eventType;
  late List<Map<String, dynamic>> _pointRewards;
  int _rType = 13;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    final e = widget.existing;
    _nameCtrl = TextEditingController(text: (e?['name'] ?? '星耀祭典').toString());
    _descCtrl = TextEditingController(text: (e?['description'] ?? '').toString());
    _eventType = (e?['event_type'] as num?)?.toInt() ?? 20;
    _multCtrl = TextEditingController(text: (e?['point_multiplier'] ?? 1.0).toString());
    _featuredCtrl = TextEditingController(
      text: ((e?['featured_music_ids'] as List<dynamic>?) ?? []).join(','),
    );
    _pointRewards = [
      for (final r in (e?['point_rewards'] as List<dynamic>?) ??
          const [
            {'id': 1, 'required_point': 1000, 'thing_type': 13, 'thing_id': 0, 'thing_quantity': 500},
            {'id': 2, 'required_point': 5000, 'thing_type': 13, 'thing_id': 0, 'thing_quantity': 1500},
            {'id': 3, 'required_point': 10000, 'thing_type': 13, 'thing_id': 0, 'thing_quantity': 3000},
          ])
        Map<String, dynamic>.from(r as Map),
    ];
  }

  @override
  void dispose() {
    _nameCtrl.dispose();
    _descCtrl.dispose();
    _daysCtrl.dispose();
    _multCtrl.dispose();
    _featuredCtrl.dispose();
    _reqPtCtrl.dispose();
    _rIdCtrl.dispose();
    _rQtyCtrl.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_nameCtrl.text.trim().isEmpty) return;
    setState(() => _saving = true);
    final featuredIds = _featuredCtrl.text
        .split(',')
        .map((s) => int.tryParse(s.trim()))
        .whereType<int>()
        .toList();
    final payload = <String, dynamic>{
      if (widget.existing != null) 'event_id': widget.existing!['event_id'],
      'name': _nameCtrl.text.trim(),
      'description': _descCtrl.text.trim(),
      'event_type': _eventType,
      'duration_days': int.tryParse(_daysCtrl.text.trim()) ?? 14,
      'point_multiplier': double.tryParse(_multCtrl.text.trim()) ?? 1.0,
      'featured_music_ids': featuredIds,
      'point_rewards': _pointRewards,
      'ranking_rewards': widget.existing?['ranking_rewards'] ??
          [
            {
              'id': 1,
              'target_highest_rank': 1,
              'target_lowest_rank': 10,
              'rewards': [
                {'thing_type': 13, 'thing_id': 0, 'thing_quantity': 3000},
              ],
            }
          ],
    };
    final res = await widget.bridge.saveCustomEvent(payload);
    if (!mounted) return;
    setState(() => _saving = false);
    if (res?['ok'] == true) {
      Navigator.of(context).pop(true);
    } else {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(context.tr('common_save_failed'))));
    }
  }

  @override
  Widget build(BuildContext context) {
    final existing = widget.existing;
    return Scaffold(
      appBar: AppBar(
        title: Text(
          existing == null
              ? context.tr('content_new_event')
              : context.trFmt('content_edit_event', {'id': existing['event_id']}),
        ),
      ),
      body: ResponsiveBody(
        children: [
          TextField(
            controller: _nameCtrl,
            decoration: InputDecoration(labelText: context.tr('ud_name')),
          ),
          const SizedBox(height: 12),
          TextField(
            controller: _descCtrl,
            maxLines: 2,
            decoration: InputDecoration(labelText: context.tr('content_event_desc')),
          ),
          const SizedBox(height: 12),
          ResponsiveFormRow(
            mobileColumns: 1,
            children: [
              DropdownButtonFormField<int>(
                initialValue: kEventTypeNames.containsKey(_eventType) ? _eventType : 20,
                isExpanded: true,
                decoration: InputDecoration(labelText: context.tr('mail_type')),
                items: kEventTypeNames.keys
                    .map((k) => DropdownMenuItem(value: k, child: Text(localizedEventTypeName(context, k), overflow: TextOverflow.ellipsis)))
                    .toList(),
                onChanged: (v) => setState(() => _eventType = v ?? 20),
              ),
              TextField(
                controller: _daysCtrl,
                keyboardType: TextInputType.number,
                decoration: InputDecoration(labelText: context.tr('content_event_days')),
              ),
            ],
          ),
          const SizedBox(height: 12),
          ResponsiveFormRow(
            mobileColumns: 2,
            children: [
              TextField(
                controller: _multCtrl,
                keyboardType: const TextInputType.numberWithOptions(decimal: true),
                decoration: InputDecoration(labelText: context.tr('content_event_mult')),
              ),
              TextField(
                controller: _featuredCtrl,
                decoration: InputDecoration(labelText: context.tr('content_event_featured')),
              ),
            ],
          ),
          const SizedBox(height: 18),
          Text(context.tr('content_event_pt_rewards'), style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700)),
          const SizedBox(height: 8),
          if (_pointRewards.isNotEmpty) ...[
            ExpressiveListGroup(
              children: [
                for (int i = 0; i < _pointRewards.length; i++)
                  ListTile(
                    dense: true,
                    title: Text(
                      '${_pointRewards[i]['required_point']} pt → ${localizedThingTypeLabel(context, (_pointRewards[i]['thing_type'] as num?)?.toInt() ?? 13)}'
                      '${((_pointRewards[i]['thing_id'] as num?)?.toInt() ?? 0) > 0 ? ' #${_pointRewards[i]['thing_id']}' : ''}'
                      ' × ${_pointRewards[i]['thing_quantity']}',
                    ),
                    trailing: IconButton(
                      icon: const Icon(Icons.close, size: 18),
                      onPressed: () => setState(() => _pointRewards.removeAt(i)),
                    ),
                  ),
              ],
            ),
            const SizedBox(height: 10),
          ],
          ResponsiveFormRow(
            mobileColumns: 2,
            children: [
              TextField(
                controller: _reqPtCtrl,
                keyboardType: TextInputType.number,
                decoration: InputDecoration(labelText: context.tr('content_event_points')),
              ),
              DropdownButtonFormField<int>(
                initialValue: _rType,
                isExpanded: true,
                decoration: InputDecoration(labelText: context.tr('content_event_reward')),
                items: [
                  DropdownMenuItem(value: 13, child: Text(localizedThingTypeLabel(context, 13), overflow: TextOverflow.ellipsis)),
                  DropdownMenuItem(value: 12, child: Text(localizedThingTypeLabel(context, 12), overflow: TextOverflow.ellipsis)),
                  DropdownMenuItem(value: 1, child: Text(localizedThingTypeLabel(context, 1), overflow: TextOverflow.ellipsis)),
                  DropdownMenuItem(value: 15, child: Text(localizedThingTypeLabel(context, 15), overflow: TextOverflow.ellipsis)),
                ],
                onChanged: (v) => setState(() => _rType = v ?? 13),
              ),
            ],
          ),
          const SizedBox(height: 10),
          ResponsiveFormRow(
            mobileColumns: 2,
            children: [
              if (_rType == 1)
                TextField(
                  controller: _rIdCtrl,
                  keyboardType: TextInputType.number,
                  decoration: const InputDecoration(labelText: 'ID'),
                ),
              TextField(
                controller: _rQtyCtrl,
                keyboardType: TextInputType.number,
                decoration: InputDecoration(labelText: context.tr('mail_qty')),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Align(
            alignment: Alignment.centerRight,
            child: FilledButton.tonalIcon(
              icon: const Icon(Icons.add),
              label: Text(context.tr('common_add')),
              onPressed: () {
                final pt = int.tryParse(_reqPtCtrl.text.trim()) ?? 0;
                final qty = int.tryParse(_rQtyCtrl.text.trim()) ?? 0;
                if (pt <= 0 || qty <= 0) return;
                setState(() {
                  _pointRewards.add({
                    'id': _pointRewards.length + 1,
                    'required_point': pt,
                    'thing_type': _rType,
                    'thing_id': _rType == 1 ? (int.tryParse(_rIdCtrl.text.trim()) ?? 0) : 0,
                    'thing_quantity': qty,
                  });
                });
              },
            ),
          ),
        ],
      ),
      bottomNavigationBar: SafeArea(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 12),
          child: FilledButton.icon(
            onPressed: _saving ? null : _submit,
            icon: const Icon(Icons.save),
            label: Text(_saving ? context.tr('common_saving') : context.tr('common_save')),
          ),
        ),
      ),
    );
  }
}

class _EventLeaderboardPage extends StatefulWidget {
  final SodBridge bridge;
  final int eventId;
  final String name;
  const _EventLeaderboardPage({
    required this.bridge,
    required this.eventId,
    required this.name,
  });

  @override
  State<_EventLeaderboardPage> createState() => _EventLeaderboardPageState();
}

class _EventLeaderboardPageState extends State<_EventLeaderboardPage> {
  List<Map<String, dynamic>> _rows = [];
  bool _loading = true;
  final _uidCtrl = TextEditingController(text: '100001');
  final _ptsCtrl = TextEditingController(text: '1000');

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void dispose() {
    _uidCtrl.dispose();
    _ptsCtrl.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    setState(() => _loading = true);
    final rows = await widget.bridge.fetchEventLeaderboard(widget.eventId);
    if (!mounted) return;
    setState(() {
      _rows = rows;
      _loading = false;
    });
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: Text(widget.name),
        actions: [
          FilledButton.tonal(
            onPressed: () async {
              final res = await widget.bridge.distributeEventRanking(widget.eventId);
              if (!context.mounted) return;
              ScaffoldMessenger.of(context).showSnackBar(
                SnackBar(
                  content: Text(
                    res?['ok'] == true
                        ? context.trFmt('content_event_rank_sent', {'n': res?['mail_count']})
                        : context.tr('content_event_settle_fail'),
                  ),
                ),
              );
            },
            child: Text(context.tr('content_event_send_rank')),
          ),
          const SizedBox(width: 12),
        ],
      ),
      body: ResponsiveBody(
        children: [
          ResponsiveFormRow(
            mobileColumns: 2,
            children: [
              TextField(
                controller: _uidCtrl,
                keyboardType: TextInputType.number,
                decoration: const InputDecoration(labelText: 'UID'),
              ),
              TextField(
                controller: _ptsCtrl,
                keyboardType: TextInputType.number,
                decoration: InputDecoration(labelText: context.tr('content_event_points')),
              ),
            ],
          ),
          const SizedBox(height: 10),
          Align(
            alignment: Alignment.centerRight,
            child: FilledButton(
              onPressed: () async {
                final uid = int.tryParse(_uidCtrl.text.trim()) ?? 0;
                final pts = int.tryParse(_ptsCtrl.text.trim()) ?? 0;
                if (uid <= 0) return;
                final res = await widget.bridge.grantEventPoints(widget.eventId, uid, pts);
                if (!context.mounted) return;
                ScaffoldMessenger.of(context).showSnackBar(
                  SnackBar(
                    content: Text(
                      res?['ok'] == true
                          ? context.trFmt('content_event_total_pt', {'pt': res?['total_points']})
                          : context.tr('common_op_failed'),
                    ),
                  ),
                );
                await _load();
              },
              child: Text(context.tr('content_event_add_pt')),
            ),
          ),
          const SizedBox(height: 14),
          if (_loading)
            const Center(child: Padding(padding: EdgeInsets.all(24), child: CircularProgressIndicator()))
          else if (_rows.isEmpty)
            EmptyStateBox(message: context.tr('common_no_records'), icon: Icons.leaderboard_outlined)
          else
            ExpressiveListGroup(
              children: _rows.map((r) {
                return ListTile(
                  leading: CircleAvatar(child: Text('#${r['rank']}')),
                  title: Text('${r['name']} (${r['user_id']})'),
                  trailing: Text('${r['points']} pt'),
                );
              }).toList(),
            ),
        ],
      ),
    );
  }
}
