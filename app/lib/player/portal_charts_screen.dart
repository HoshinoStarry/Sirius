import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/player_api.dart';
import '../ui/app_widgets.dart';
import '../widgets/chart_viewer.dart';
import '../widgets/game_asset_image.dart';
import 'portal_profile_screen.dart';

Color _diffColor(int diff) {
  switch (diff) {
    case 1:
      return const Color(0xFF43A047);
    case 2:
      return const Color(0xFFFB8C00);
    case 3:
      return const Color(0xFFE53935);
    case 4:
      return const Color(0xFFAB47BC);
    case 5:
      return const Color(0xFF29B6F6);
    default:
      return const Color(0xFF78909C);
  }
}

String _diffShort(int diff) {
  switch (diff) {
    case 1:
      return 'N';
    case 2:
      return 'H';
    case 3:
      return 'E';
    case 4:
      return 'S';
    case 5:
      return 'O';
    default:
      return 'D';
  }
}

bool _chartHasAudio(Map<String, dynamic> c) {
  return c['has_audio'] == true ||
      (c['audio_status'] ?? 'none').toString() == 'converted';
}

Set<int> _parsePushedIds(Map<String, dynamic> res, int? activeGameUserId) {
  final list = (res['charts'] ?? res['pushes'] ?? []) as List<dynamic>;
  final ids = <int>{};
  for (final item in list) {
    if (item is Map) {
      final cid = (item['chart_id'] ?? item['id'] as num?)?.toInt();
      final gid = (item['game_user_id'] as num?)?.toInt();
      if (cid != null && (gid == null || gid == activeGameUserId)) {
        ids.add(cid);
      }
    } else if (item is num) {
      ids.add(item.toInt());
    }
  }
  return ids;
}

class PortalChartsScreen extends StatefulWidget {
  final PlayerApi api;
  const PortalChartsScreen({super.key, required this.api});

  @override
  State<PortalChartsScreen> createState() => _PortalChartsScreenState();
}

class _PortalChartsScreenState extends State<PortalChartsScreen> {
  final TextEditingController _searchCtrl = TextEditingController();
  List<Map<String, dynamic>> _charts = [];
  Set<int> _pushedChartIds = {};
  final Set<int> _unpushingMusicIds = {};
  String _searchQuery = '';
  bool _onlyPushed = false;
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    widget.api.addListener(_onApiChanged);
    _refresh();
  }

  @override
  void dispose() {
    _searchCtrl.dispose();
    widget.api.removeListener(_onApiChanged);
    super.dispose();
  }

  void _onApiChanged() {
    if (mounted) _loadPushed();
  }

  Future<void> _loadPushed() async {
    final activeUid = widget.api.activeGameUserId;
    if (!widget.api.isLoggedIn || activeUid == null) {
      if (mounted && _pushedChartIds.isNotEmpty) {
        setState(() => _pushedChartIds = {});
      }
      return;
    }
    final res = await widget.api.fetchPushedCharts(gameUserId: activeUid);
    if (!mounted) return;
    if (res['ok'] == true) {
      setState(() => _pushedChartIds = _parsePushedIds(res, activeUid));
    }
  }

  Future<void> _refresh() async {
    setState(() => _loading = true);
    final list = await widget.api.fetchPublicCharts(
      query: _searchQuery.trim().isEmpty ? null : _searchQuery.trim(),
    );
    if (!mounted) return;
    setState(() {
      _charts = list;
      _loading = false;
    });
    await _loadPushed();
  }

  Future<void> _unpushSong(int musicId, int firstChartId) async {
    final activeUid = widget.api.activeGameUserId;
    if (activeUid == null || _unpushingMusicIds.contains(musicId)) return;
    setState(() => _unpushingMusicIds.add(musicId));
    final res = await widget.api.unpushChartFromAccount(
      firstChartId,
      gameUserId: activeUid,
    );
    if (!mounted) return;
    setState(() => _unpushingMusicIds.remove(musicId));
    if (res['ok'] == true) {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(context.trFmt('chart_unpush_ok', {'uid': activeUid})),
        ),
      );
      await _loadPushed();
    } else {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text((res['error'] ?? context.tr('common_op_failed')).toString()),
        ),
      );
    }
  }

  Future<void> _openSongDetail(List<Map<String, dynamic>> chartsInSong) async {
    await Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => PortalChartDetailPage(
          api: widget.api,
          charts: chartsInSong,
          initialPushedChartIds: _pushedChartIds,
        ),
      ),
    );
    if (mounted) {
      await _loadPushed();
    }
  }

  Future<void> _openSubmitPage() async {
    final submitted = await Navigator.of(context).push<bool>(
      MaterialPageRoute(
        builder: (_) => PortalChartSubmitPage(api: widget.api),
      ),
    );
    if (submitted == true && mounted) {
      await _refresh();
    }
  }

  bool _matchesSearch(List<Map<String, dynamic>> chartsInSong, String needle) {
    if (needle.isEmpty) return true;
    final first = chartsInSong.first;
    final mid = (first['music_id'] ?? '').toString().toLowerCase();
    final title = (first['title'] ?? '').toString().toLowerCase();
    final composer = (first['composer'] ?? '').toString().toLowerCase();
    final lyricWriter = (first['lyric_writer'] ?? '').toString().toLowerCase();
    final arranger = (first['arranger'] ?? '').toString().toLowerCase();
    final author = (first['author_name'] ?? '').toString().toLowerCase();
    if (mid.contains(needle) ||
        title.contains(needle) ||
        composer.contains(needle) ||
        lyricWriter.contains(needle) ||
        arranger.contains(needle) ||
        author.contains(needle)) {
      return true;
    }
    return chartsInSong.any(
      (c) => (c['filename'] ?? '').toString().toLowerCase().contains(needle),
    );
  }

  List<List<Map<String, dynamic>>> _groupBySong() {
    final grouped = <int, List<Map<String, dynamic>>>{};
    final order = <int>[];
    for (final c in _charts) {
      final mid = (c['music_id'] as num?)?.toInt() ?? 0;
      if (!grouped.containsKey(mid)) {
        grouped[mid] = [];
        order.add(mid);
      }
      grouped[mid]!.add(c);
    }
    return [
      for (final mid in order)
        grouped[mid]!
          ..sort((a, b) =>
              ((a['difficulty'] as num?)?.toInt() ?? 0)
                  .compareTo((b['difficulty'] as num?)?.toInt() ?? 0)),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final allowSubmit = widget.api.portalConfig['allow_chart_submissions'] != false;
    final activeUid = widget.api.activeGameUserId;
    final showPushedControls = widget.api.isLoggedIn && activeUid != null;
    final allSongGroups = _groupBySong();
    final pushedSongCount = allSongGroups
        .where(
          (g) => g.any(
            (c) => _pushedChartIds.contains((c['id'] as num?)?.toInt() ?? 0),
          ),
        )
        .length;
    final needle = _searchQuery.trim().toLowerCase();
    final songGroups = allSongGroups.where((g) {
      if (_onlyPushed && showPushedControls) {
        final anyPushed = g.any(
          (c) => _pushedChartIds.contains((c['id'] as num?)?.toInt() ?? 0),
        );
        if (!anyPushed) return false;
      }
      return _matchesSearch(g, needle);
    }).toList();

    return Scaffold(
      backgroundColor: Colors.transparent,
      floatingActionButton: (allowSubmit && widget.api.isLoggedIn)
          ? FloatingActionButton.extended(
              onPressed: _openSubmitPage,
              icon: const Icon(Icons.upload_file),
              label: Text(context.tr('portal_charts_submit_title')),
            )
          : null,
      body: RefreshIndicator(
        onRefresh: _refresh,
        child: ResponsiveBody(
          padding: EdgeInsets.fromLTRB(
            16,
            12,
            16,
            (allowSubmit && widget.api.isLoggedIn) ? 92 : 24,
          ),
          children: [
            SectionHeader(
              title: context.trFmt('portal_charts_lib', {'n': songGroups.length}),
              trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
            ),
            const SizedBox(height: 8),
            TextField(
              controller: _searchCtrl,
              decoration: InputDecoration(
                hintText: context.tr('portal_charts_search_hint'),
                prefixIcon: const Icon(Icons.search_rounded),
                suffixIcon: _searchQuery.isNotEmpty
                    ? IconButton(
                        icon: const Icon(Icons.clear_rounded),
                        onPressed: () {
                          _searchCtrl.clear();
                          setState(() => _searchQuery = '');
                          _refresh();
                        },
                      )
                    : null,
                isDense: true,
                filled: true,
                fillColor: cs.surfaceContainerHighest.withValues(alpha: 0.45),
                border: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(14),
                  borderSide: BorderSide.none,
                ),
              ),
              textInputAction: TextInputAction.search,
              onChanged: (v) => setState(() => _searchQuery = v),
              onSubmitted: (_) => _refresh(),
            ),
            if (showPushedControls) ...[
              const SizedBox(height: 10),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                decoration: BoxDecoration(
                  color: cs.primaryContainer.withValues(alpha: 0.35),
                  borderRadius: BorderRadius.circular(14),
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Icon(Icons.library_music_rounded, size: 18, color: cs.primary),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Text(
                            context.trFmt('portal_charts_pushed_summary', {
                              'uid': activeUid,
                              'songs': pushedSongCount,
                              'charts': _pushedChartIds.length,
                            }),
                            style: Theme.of(context)
                                .textTheme
                                .bodySmall
                                ?.copyWith(fontWeight: FontWeight.w700),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 8),
                    Wrap(
                      spacing: 8,
                      children: [
                        ChoiceChip(
                          label: Text(
                            context.trFmt('portal_charts_filter_all', {
                              'n': allSongGroups.length,
                            }),
                          ),
                          selected: !_onlyPushed,
                          onSelected: (_) => setState(() => _onlyPushed = false),
                        ),
                        ChoiceChip(
                          label: Text(
                            context.trFmt('portal_charts_filter_pushed', {
                              'n': pushedSongCount,
                            }),
                          ),
                          selected: _onlyPushed,
                          onSelected: (_) => setState(() => _onlyPushed = true),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ],
            const SizedBox(height: 10),
            if (_loading)
              const Center(
                child: Padding(
                  padding: EdgeInsets.all(24),
                  child: CircularProgressIndicator(),
                ),
              )
            else if (songGroups.isEmpty)
              EmptyStateBox(
                message: _onlyPushed
                    ? context.tr('portal_charts_pushed_empty')
                    : (needle.isNotEmpty
                        ? context.tr('portal_charts_search_empty')
                        : context.tr('portal_charts_empty')),
                icon: Icons.music_note_outlined,
              )
            else
              ExpressiveListGroup(
                children: songGroups.map((chartsInSong) {
                  final first = chartsInSong.first;
                  final firstId = (first['id'] as num?)?.toInt() ?? 0;
                  final mid = (first['music_id'] as num?)?.toInt() ?? 0;
                  final title = (first['title'] ?? 'Song #$mid').toString();
                  final composer = (first['composer'] ?? '').toString().trim();
                  final author = (first['author_name'] ?? '').toString().trim();
                  final hasAudio = chartsInSong.any(_chartHasAudio);
                  final anyPushed = chartsInSong.any(
                    (c) => _pushedChartIds.contains((c['id'] as num?)?.toInt() ?? 0),
                  );
                  final unpushing = _unpushingMusicIds.contains(mid);
                  final subtitle = [
                    if (composer.isNotEmpty) composer,
                    if (author.isNotEmpty) '@$author',
                  ].join(' · ');

                  return InkWell(
                    onTap: () => _openSongDetail(chartsInSong),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
                      child: Row(
                        children: [
                          GameAssetImage.asset(
                            kind: 'jacket',
                            id: mid,
                            baseUrl: widget.api.baseUrl,
                            thumbWidth: 160,
                            width: 64,
                            height: 64,
                            borderRadius: 14,
                            fallbackIcon: Icons.music_note,
                            caption: title,
                          ),
                          const SizedBox(width: 14),
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Row(
                                  children: [
                                    Flexible(
                                      child: Text(
                                        title,
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: Theme.of(context)
                                            .textTheme
                                            .titleMedium
                                            ?.copyWith(fontWeight: FontWeight.w700),
                                      ),
                                    ),
                                    if (hasAudio) ...[
                                      const SizedBox(width: 6),
                                      Icon(
                                        Icons.graphic_eq_rounded,
                                        size: 15,
                                        color: cs.primary,
                                      ),
                                    ],
                                    if (anyPushed) ...[
                                      const SizedBox(width: 6),
                                      InlineBadge(
                                        label: context.tr('chart_pushed'),
                                        backgroundColor: cs.primaryContainer,
                                        foregroundColor: cs.onPrimaryContainer,
                                      ),
                                    ],
                                  ],
                                ),
                                if (subtitle.isNotEmpty) ...[
                                  const SizedBox(height: 2),
                                  Text(
                                    subtitle,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: Theme.of(context)
                                        .textTheme
                                        .bodySmall
                                        ?.copyWith(color: cs.onSurfaceVariant),
                                  ),
                                ],
                                const SizedBox(height: 8),
                                Wrap(
                                  spacing: 5,
                                  runSpacing: 4,
                                  children: chartsInSong.map((c) {
                                    final cDiff = (c['difficulty'] as num?)?.toInt() ?? 4;
                                    final dc = _diffColor(cDiff);
                                    return Container(
                                      padding: const EdgeInsets.symmetric(
                                        horizontal: 7,
                                        vertical: 2,
                                      ),
                                      decoration: BoxDecoration(
                                        color: dc.withValues(alpha: 0.14),
                                        borderRadius: BorderRadius.circular(8),
                                        border: Border.all(
                                          color: dc.withValues(alpha: 0.35),
                                        ),
                                      ),
                                      child: Text(
                                        '${_diffShort(cDiff)} ${c['level'] ?? '?'}',
                                        style: TextStyle(
                                          fontSize: 11,
                                          fontWeight: FontWeight.w700,
                                          color: dc,
                                        ),
                                      ),
                                    );
                                  }).toList(),
                                ),
                              ],
                            ),
                          ),
                          if (anyPushed && showPushedControls) ...[
                            const SizedBox(width: 8),
                            IconButton(
                              tooltip: context.tr('chart_unpush_short'),
                              onPressed: unpushing
                                  ? null
                                  : () => _unpushSong(mid, firstId),
                              icon: unpushing
                                  ? const SizedBox(
                                      width: 16,
                                      height: 16,
                                      child: CircularProgressIndicator(strokeWidth: 2),
                                    )
                                  : Icon(
                                      Icons.remove_circle_outline,
                                      color: cs.error,
                                    ),
                            ),
                          ],
                          const SizedBox(width: 4),
                          Icon(Icons.chevron_right_rounded, color: cs.onSurfaceVariant),
                        ],
                      ),
                    ),
                  );
                }).toList(),
              ),
          ],
        ),
      ),
    );
  }
}

class PortalChartDetailPage extends StatefulWidget {
  final PlayerApi api;
  final List<Map<String, dynamic>> charts;
  final Set<int> initialPushedChartIds;

  const PortalChartDetailPage({
    super.key,
    required this.api,
    required this.charts,
    required this.initialPushedChartIds,
  });

  @override
  State<PortalChartDetailPage> createState() => _PortalChartDetailPageState();
}

class _PortalChartDetailPageState extends State<PortalChartDetailPage> {
  late int _selectedChartId;
  late Set<int> _pushedChartIds;
  bool _pushing = false;

  @override
  void initState() {
    super.initState();
    _pushedChartIds = {...widget.initialPushedChartIds};
    final stella = widget.charts.where((c) => (c['difficulty'] as num?)?.toInt() == 4);
    final fallback = stella.isNotEmpty ? stella.first : widget.charts.last;
    _selectedChartId = (fallback['id'] as num?)?.toInt() ?? 0;
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _refreshPushed() async {
    if (!widget.api.isLoggedIn || widget.api.activeGameUserId == null) return;
    final res = await widget.api.fetchPushedCharts();
    if (!mounted) return;
    if (res['ok'] == true) {
      setState(() => _pushedChartIds = _parsePushedIds(res, widget.api.activeGameUserId));
    }
  }

  Future<void> _togglePush(int chartId, bool isPushed) async {
    final targetUid = widget.api.activeGameUserId;
    final okMsg = isPushed
        ? context.trFmt('chart_unpush_ok', {'uid': targetUid ?? ''})
        : context.trFmt('chart_push_ok', {'uid': targetUid ?? ''});
    final failMsg = context.tr('common_op_failed');
    setState(() => _pushing = true);
    final res = isPushed
        ? await widget.api.unpushChartFromAccount(chartId, gameUserId: targetUid)
        : await widget.api.pushChartToAccount(chartId, gameUserId: targetUid);
    if (!mounted) return;
    if (res['ok'] == true) {
      _snack(okMsg);
      await _refreshPushed();
    } else {
      _snack((res['error'] ?? failMsg).toString());
    }
    if (mounted) setState(() => _pushing = false);
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final canPush = widget.api.isLoggedIn && widget.api.bindings.isNotEmpty;
    final first = widget.charts.first;
    final firstId = (first['id'] as num?)?.toInt() ?? 0;
    final mid = (first['music_id'] as num?)?.toInt() ?? 0;
    final title = (first['title'] ?? 'Song #$mid').toString();
    final composer = (first['composer'] ?? '').toString().trim();
    final lyricWriter = (first['lyric_writer'] ?? '').toString().trim();
    final arranger = (first['arranger'] ?? '').toString().trim();
    final author = (first['author_name'] ?? '').toString().trim();
    final hasAudio = widget.charts.any(_chartHasAudio);
    final songPushed = widget.charts.any(
      (c) => _pushedChartIds.contains((c['id'] as num?)?.toInt() ?? 0),
    );

    final selectedChart = widget.charts.firstWhere(
      (c) => (c['id'] as num?)?.toInt() == _selectedChartId,
      orElse: () => widget.charts.last,
    );
    final id = (selectedChart['id'] as num?)?.toInt() ?? 0;
    final diff = (selectedChart['difficulty'] as num?)?.toInt() ?? 4;
    final diffName = kPortalDiffNames[diff] ?? 'Diff $diff';
    final diffColor = _diffColor(diff);
    final selectedHasAudio = _chartHasAudio(selectedChart);
    final viewerUrl = (widget.api.portalConfig['chart_viewer_url'] ??
            'https://teamopensirius.github.io/SiriusChartViewer/')
        .toString();
    final viewerHeight =
        (MediaQuery.sizeOf(context).height * 0.58).clamp(400.0, 620.0);

    final creditParts = [
      if (composer.isNotEmpty) '${context.tr('portal_charts_composer_label')}: $composer',
      if (lyricWriter.isNotEmpty) '${context.tr('chart_lyric_writer')}: $lyricWriter',
      if (arranger.isNotEmpty) '${context.tr('chart_arranger')}: $arranger',
    ];

    return Scaffold(
      appBar: AppBar(title: Text(title)),
      body: ResponsiveBody(
        maxWidth: 960,
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 32),
        children: [
          ExpressiveHeroCard(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                GameAssetImage.asset(
                  kind: 'jacket',
                  id: mid,
                  baseUrl: widget.api.baseUrl,
                  thumbWidth: 240,
                  width: 92,
                  height: 92,
                  borderRadius: 18,
                  fallbackIcon: Icons.music_note,
                  caption: title,
                ),
                const SizedBox(width: 16),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        title,
                        style: Theme.of(context)
                            .textTheme
                            .titleLarge
                            ?.copyWith(fontWeight: FontWeight.w800),
                      ),
                      if (creditParts.isNotEmpty) ...[
                        const SizedBox(height: 4),
                        Text(
                          creditParts.join(' · '),
                          style: Theme.of(context)
                              .textTheme
                              .bodySmall
                              ?.copyWith(color: cs.onSurfaceVariant),
                        ),
                      ],
                      if (author.isNotEmpty) ...[
                        const SizedBox(height: 2),
                        Text(
                          '${context.tr('content_author')}: $author',
                          style: Theme.of(context)
                              .textTheme
                              .bodySmall
                              ?.copyWith(color: cs.onSurfaceVariant),
                        ),
                      ],
                      const SizedBox(height: 10),
                      Wrap(
                        spacing: 8,
                        runSpacing: 6,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          InlineBadge(label: '#$mid'),
                          if (hasAudio)
                            InlineBadge(
                              icon: Icons.graphic_eq_rounded,
                              label: context.tr('chart_has_audio'),
                            ),
                          if (songPushed)
                            InlineBadge(
                              label: context.tr('chart_pushed'),
                              backgroundColor: cs.primaryContainer,
                              foregroundColor: cs.onPrimaryContainer,
                            ),
                          if (canPush)
                            songPushed
                                ? OutlinedButton.icon(
                                    onPressed: _pushing
                                        ? null
                                        : () => _togglePush(firstId, true),
                                    icon: const Icon(
                                      Icons.remove_circle_outline,
                                      size: 16,
                                    ),
                                    label: Text(context.tr('chart_unpush')),
                                  )
                                : FilledButton.icon(
                                    onPressed: _pushing
                                        ? null
                                        : () => _togglePush(firstId, false),
                                    icon: const Icon(
                                      Icons.send_to_mobile,
                                      size: 16,
                                    ),
                                    label: Text(
                                      context.tr('chart_push_to_account'),
                                    ),
                                  ),
                        ],
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 18),
          SectionHeader(
            title: context.trFmt('chart_section_diffs', {'n': widget.charts.length}),
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: widget.charts.map((c) {
              final cid = (c['id'] as num?)?.toInt() ?? 0;
              final cDiff = (c['difficulty'] as num?)?.toInt() ?? 4;
              final cName = kPortalDiffNames[cDiff] ?? 'D$cDiff';
              final dc = _diffColor(cDiff);
              final selected = cid == id;
              return Material(
                color: selected ? dc.withValues(alpha: 0.22) : cs.surfaceContainerLow,
                borderRadius: BorderRadius.circular(14),
                clipBehavior: Clip.antiAlias,
                child: InkWell(
                  onTap: () => setState(() => _selectedChartId = cid),
                  child: Container(
                    padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 9),
                    decoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(14),
                      border: Border.all(
                        color: selected ? dc : dc.withValues(alpha: 0.3),
                        width: selected ? 1.8 : 1,
                      ),
                    ),
                    child: Text(
                      '$cName Lv.${c['level'] ?? '?'}',
                      style: TextStyle(
                        fontSize: 13,
                        fontWeight: selected ? FontWeight.w800 : FontWeight.w600,
                        color: selected ? dc : cs.onSurface,
                      ),
                    ),
                  ),
                ),
              );
            }).toList(),
          ),
          const SizedBox(height: 14),
          Row(
            children: [
              _DetailStatTile(
                label: context.tr('content_chart_diff'),
                value: diffName,
                valueColor: diffColor,
              ),
              const SizedBox(width: 8),
              _DetailStatTile(
                label: context.tr('content_chart_level'),
                value: 'Lv.${selectedChart['level'] ?? '?'}',
              ),
              const SizedBox(width: 8),
              _DetailStatTile(
                label: 'Notes',
                value: '${selectedChart['note_count'] ?? 0}',
              ),
            ],
          ),
          const SizedBox(height: 14),
          ExpressiveHeroCard(
            padding: const EdgeInsets.all(14),
            child: SizedBox(
              height: viewerHeight,
              child: ChartViewerFrame(
                key: ValueKey('portal_viewer_${id}_$diff'),
                viewerBaseUrl: viewerUrl,
                chartRawUrl: widget.api.publicChartRawUrl(id),
                audioUrl:
                    selectedHasAudio ? widget.api.publicChartAudioUrl(id) : null,
                chartFileName: '${mid}_$diff.txt',
                showHeader: false,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _DetailStatTile extends StatelessWidget {
  final String label;
  final String value;
  final Color? valueColor;

  const _DetailStatTile({
    required this.label,
    required this.value,
    this.valueColor,
  });

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Expanded(
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
        decoration: BoxDecoration(
          color: cs.surfaceContainer,
          borderRadius: BorderRadius.circular(14),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: Theme.of(context)
                  .textTheme
                  .labelSmall
                  ?.copyWith(color: cs.onSurfaceVariant),
            ),
            const SizedBox(height: 2),
            FittedBox(
              fit: BoxFit.scaleDown,
              alignment: Alignment.centerLeft,
              child: Text(
                value,
                style: Theme.of(context).textTheme.titleMedium?.copyWith(
                      fontWeight: FontWeight.w800,
                      color: valueColor ?? cs.onSurface,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _DiffDraft {
  final TextEditingController levelCtrl;
  final TextEditingController contentCtrl;
  bool isEncrypted = false;
  String filename = '';

  _DiffDraft()
      : levelCtrl = TextEditingController(text: '28'),
        contentCtrl = TextEditingController();

  void dispose() {
    levelCtrl.dispose();
    contentCtrl.dispose();
  }
}

class PortalChartSubmitPage extends StatefulWidget {
  final PlayerApi api;
  const PortalChartSubmitPage({super.key, required this.api});

  @override
  State<PortalChartSubmitPage> createState() => _PortalChartSubmitPageState();
}

class _PortalChartSubmitPageState extends State<PortalChartSubmitPage> {
  final _titleCtrl = TextEditingController();
  final _composerCtrl = TextEditingController();
  final _lyricCtrl = TextEditingController();
  final _arrangerCtrl = TextEditingController();

  final Set<int> _enabledDiffs = {4};
  final Map<int, _DiffDraft> _drafts = {
    for (final d in kPortalDiffNames.keys) d: _DiffDraft(),
  };

  String? _audioFilename;
  String? _audioBase64;
  int _audioBytes = 0;
  String? _coverFilename;
  String? _coverBase64;
  Uint8List? _coverBytes;
  bool _submitting = false;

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

  Future<void> _pickAudio() async {
    final picked = await widget.api.pickAudioFile();
    if (picked == null || !mounted) return;
    setState(() {
      _audioFilename = picked.name;
      _audioBase64 = base64Encode(picked.bytes);
      _audioBytes = picked.bytes.length;
    });
  }

  Future<void> _pickCover() async {
    final picked = await widget.api.pickSystemFile();
    if (picked == null || !mounted) return;
    setState(() {
      _coverFilename = picked.name;
      _coverBytes = picked.bytes;
      _coverBase64 = base64Encode(picked.bytes);
    });
  }

  Future<void> _pickChartFileForDiff(int diff) async {
    final picked = await widget.api.pickSystemFile();
    if (picked == null || !mounted) return;
    final draft = _drafts[diff]!;
    final lower = picked.name.toLowerCase();
    draft.filename = picked.name;
    if (lower.endsWith('.enc')) {
      setState(() {
        draft.isEncrypted = true;
        draft.contentCtrl.text = base64Encode(picked.bytes);
      });
    } else {
      try {
        final txt = utf8.decode(picked.bytes);
        setState(() {
          draft.isEncrypted = false;
          draft.contentCtrl.text = txt;
        });
      } catch (_) {
        setState(() {
          draft.isEncrypted = true;
          draft.contentCtrl.text = base64Encode(picked.bytes);
        });
      }
    }
  }

  Future<void> _submit() async {
    final needFieldsMsg = context.tr('portal_charts_need_fields');
    final needDiffContentMsg = context.tr('chart_need_diff_content');
    final blockedMsg = context.tr('sw_blocked_error');
    final okApprovedMsg = context.tr('portal_charts_ok_approved');
    final failMsg = context.tr('portal_charts_fail');

    final title = _titleCtrl.text.trim();
    if (title.isEmpty || _enabledDiffs.isEmpty) {
      _snack(needFieldsMsg);
      return;
    }

    final sortedDiffs = _enabledDiffs.toList()..sort();
    for (final diff in sortedDiffs) {
      if (_drafts[diff]!.contentCtrl.text.trim().isEmpty) {
        _snack(needDiffContentMsg);
        return;
      }
    }

    final blocked = await widget.api.validateSensitiveInputs([
      title,
      _composerCtrl.text.trim(),
      _lyricCtrl.text.trim(),
      _arrangerCtrl.text.trim(),
    ]);
    if (!mounted) return;
    if (blocked != null) {
      _snack(blockedMsg);
      return;
    }

    setState(() => _submitting = true);
    final chartPayloads = [
      for (final diff in sortedDiffs)
        {
          'difficulty': diff,
          'level': int.tryParse(_drafts[diff]!.levelCtrl.text.trim()) ?? 28,
          'filename': _drafts[diff]!.filename,
          'content': _drafts[diff]!.contentCtrl.text.trim(),
          'is_encrypted_base64': _drafts[diff]!.isEncrypted,
        },
    ];
    final res = await widget.api.submitCustomChart(
      {
        'title': title,
        'composer': _composerCtrl.text.trim(),
        'lyric_writer': _lyricCtrl.text.trim(),
        'arranger': _arrangerCtrl.text.trim(),
        'difficulty': sortedDiffs.first,
        'charts': chartPayloads,
      },
      audioBase64: _audioBase64,
      audioFilename: _audioFilename,
      coverBase64: _coverBase64,
      coverFilename: _coverFilename,
    );
    if (!mounted) return;
    setState(() => _submitting = false);
    if (res['ok'] == true) {
      final status = (res['approval_status'] ?? 'pending').toString();
      _snack(status == 'approved'
          ? okApprovedMsg
          : context.trFmt('portal_charts_ok_pending', {'status': status}));
      Navigator.of(context).pop(true);
    } else {
      _snack((res['error'] ?? failMsg).toString());
    }
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final sortedDiffs = _enabledDiffs.toList()..sort();

    return Scaffold(
      appBar: AppBar(
        title: Text(context.tr('portal_charts_submit_title')),
      ),
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _submitting ? null : _submit,
        icon: const Icon(Icons.publish),
        label: Text(
          _submitting
              ? context.tr('common_submitting')
              : context.tr('portal_charts_submit_btn'),
        ),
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
                  style: Theme.of(context)
                      .textTheme
                      .bodySmall
                      ?.copyWith(color: cs.onSurfaceVariant),
                ),
                const SizedBox(height: 12),
                ResponsiveFormRow(
                  mobileColumns: 1,
                  children: [
                    TextField(
                      controller: _titleCtrl,
                      decoration: InputDecoration(
                        labelText: context.tr('portal_charts_title_label'),
                      ),
                    ),
                    TextField(
                      controller: _composerCtrl,
                      decoration: InputDecoration(
                        labelText: context.tr('portal_charts_composer_label'),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                ResponsiveFormRow(
                  mobileColumns: 2,
                  children: [
                    TextField(
                      controller: _lyricCtrl,
                      decoration: InputDecoration(
                        labelText: context.tr('chart_lyric_writer'),
                      ),
                    ),
                    TextField(
                      controller: _arrangerCtrl,
                      decoration: InputDecoration(
                        labelText: context.tr('chart_arranger'),
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
          if (kIsWeb) ...[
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
                        onPressed: _pickCover,
                        icon: const Icon(Icons.image_outlined, size: 18),
                        label: Text(context.tr('chart_pick_cover')),
                      ),
                      OutlinedButton.icon(
                        onPressed: _pickAudio,
                        icon: const Icon(Icons.audiotrack, size: 18),
                        label: Text(context.tr('chart_pick_audio')),
                      ),
                      if (_audioFilename != null)
                        InputChip(
                          label: Text(
                            context.trFmt('chart_audio_selected', {
                              'name': _audioFilename!,
                              'kb': (_audioBytes / 1024).toStringAsFixed(0),
                            }),
                          ),
                          deleteButtonTooltipMessage: context.tr('chart_clear_audio'),
                          onDeleted: () => setState(() {
                            _audioFilename = null;
                            _audioBase64 = null;
                            _audioBytes = 0;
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
          ],
          const SizedBox(height: 18),
          SectionHeader(
            title: context.trFmt('chart_section_diffs', {'n': sortedDiffs.length}),
          ),
          const SizedBox(height: 8),
          HorizontalFilterBar(
            children: kPortalDiffNames.entries.map((entry) {
              final d = entry.key;
              final selected = _enabledDiffs.contains(d);
              return ExpressiveFilterChip(
                label: '$d · ${entry.value}',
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
              final dName = kPortalDiffNames[diff] ?? 'Diff $diff';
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
                            onPressed: () => _pickChartFileForDiff(diff),
                            icon: const Icon(Icons.folder_open, size: 18),
                            label: Text(context.tr('chart_import_file')),
                          ),
                        ],
                      ),
                      const SizedBox(height: 8),
                      Row(
                        children: [
                          SizedBox(
                            width: 120,
                            child: TextField(
                              controller: draft.levelCtrl,
                              keyboardType: TextInputType.number,
                              decoration: InputDecoration(
                                labelText: context.tr('content_chart_level'),
                              ),
                            ),
                          ),
                          const SizedBox(width: 12),
                          Expanded(
                            child: SwitchListTile(
                              contentPadding: EdgeInsets.zero,
                              title: Text(context.tr('portal_charts_is_enc')),
                              value: draft.isEncrypted,
                              onChanged: (v) => setState(() => draft.isEncrypted = v),
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 10),
                      TextField(
                        controller: draft.contentCtrl,
                        minLines: 6,
                        maxLines: 14,
                        style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
                        decoration: InputDecoration(
                          labelText: draft.isEncrypted
                              ? context.tr('portal_charts_content_b64')
                              : context.tr('portal_charts_content_plain'),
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
