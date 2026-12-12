import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/player_api.dart';
import '../ui/app_widgets.dart';
import '../widgets/game_asset_image.dart';

const List<String> kBoxCategories = [
  'characters',
  'posters',
  'accessories',
  'costumes',
  'musics',
  'photos',
  'items',
];

enum PortalBoxMode { owned, gacha }

class PortalBoxScreen extends StatefulWidget {
  final PlayerApi api;
  final VoidCallback? onOpenLogin;
  final PortalBoxMode? fixedMode;
  const PortalBoxScreen({
    super.key,
    required this.api,
    this.onOpenLogin,
    this.fixedMode,
  });

  @override
  State<PortalBoxScreen> createState() => _PortalBoxScreenState();
}

class _PortalBoxScreenState extends State<PortalBoxScreen>
    with AutomaticKeepAliveClientMixin {
  @override
  bool get wantKeepAlive => true;
  final _searchCtrl = TextEditingController();
  String _category = 'characters';
  bool _showGacha = false;
  bool _loading = false;
  int _ownedCount = 0;
  int _totalMaster = 0;
  List<Map<String, dynamic>> _items = [];
  List<Map<String, dynamic>> _histories = [];
  String _search = '';

  @override
  void initState() {
    super.initState();
    if (widget.fixedMode != null) {
      _showGacha = widget.fixedMode == PortalBoxMode.gacha;
    }
    widget.api.addListener(_onApiChanged);
    _load();
  }

  @override
  void dispose() {
    widget.api.removeListener(_onApiChanged);
    _searchCtrl.dispose();
    super.dispose();
  }

  void _onApiChanged() {
    if (mounted) _load();
  }

  String _fmtGachaTs(dynamic raw) {
    if (raw == null) return '';
    int? ts;
    if (raw is num) {
      ts = raw.toInt();
    } else if (raw is String) {
      final s = raw.trim();
      if (s.isEmpty) return '';
      ts = int.tryParse(s);
      if (ts == null) {
        final parsed = DateTime.tryParse(s);
        if (parsed != null) {
          final l = parsed.toLocal();
          String p2(int n) => n.toString().padLeft(2, '0');
          return '${l.year}-${p2(l.month)}-${p2(l.day)} ${p2(l.hour)}:${p2(l.minute)}';
        }
        return '';
      }
    }
    if (ts == null || ts <= 0) return '';
    final int ms;
    if (ts >= 1000000000000000) {
      ms = ts ~/ 1000;
    } else if (ts >= 1000000000000) {
      ms = ts;
    } else {
      ms = ts * 1000;
    }
    final dt = DateTime.fromMillisecondsSinceEpoch(ms).toLocal();
    String p2(int n) => n.toString().padLeft(2, '0');
    return '${dt.year}-${p2(dt.month)}-${p2(dt.day)} ${p2(dt.hour)}:${p2(dt.minute)}';
  }

  Future<void> _load() async {
    if (!widget.api.isLoggedIn || widget.api.activeGameUserId == null) {
      if (mounted) {
        setState(() {
          _items = [];
          _histories = [];
        });
      }
      return;
    }
    setState(() => _loading = true);
    if (_showGacha) {
      final res = await widget.api.fetchMyGachaHistory();
      if (!mounted) return;
      setState(() {
        _histories = (res['histories'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _loading = false;
      });
    } else {
      final res = await widget.api.fetchMyBox(_category);
      if (!mounted) return;
      setState(() {
        _ownedCount = (res['owned_count'] as num?)?.toInt() ?? 0;
        _totalMaster = (res['total_master'] as num?)?.toInt() ?? 0;
        _items = (res['items'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _loading = false;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    final cs = Theme.of(context).colorScheme;
    if (!widget.api.isLoggedIn || widget.api.activeGameUserId == null) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 420),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                EmptyStateBox(
                  message: context.tr('portal_need_login_box'),
                  icon: Icons.inventory_2_outlined,
                ),
                if (widget.onOpenLogin != null) ...[
                  const SizedBox(height: 16),
                  FilledButton.tonalIcon(
                    onPressed: widget.onOpenLogin,
                    icon: const Icon(Icons.login_rounded, size: 18),
                    label: Text(context.tr('portal_login_btn')),
                  ),
                ],
              ],
            ),
          ),
        ),
      );
    }

    final filtered = _items.where((it) {
      if (_search.trim().isEmpty) return true;
      final q = _search.trim().toLowerCase();
      final name = (it['name'] ?? it['title'] ?? '').toString().toLowerCase();
      final id = (it['master_id'] ?? it['id'] ?? '').toString();
      return name.contains(q) || id.contains(q);
    }).toList();

    return ResponsiveBody(
      children: [
        if (widget.fixedMode == null) ...[
          Wrap(
            spacing: 8,
            runSpacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              SegmentedButton<bool>(
                segments: [
                  ButtonSegment(value: false, label: Text(context.tr('portal_box_owned'))),
                  ButtonSegment(value: true, label: Text(context.tr('portal_box_gacha'))),
                ],
                selected: {_showGacha},
                onSelectionChanged: (s) {
                  setState(() => _showGacha = s.first);
                  _load();
                },
              ),
              if (!_showGacha)
                InlineBadge(
                  label: context.trFmt('portal_box_progress', {'owned': _ownedCount, 'total': _totalMaster}),
                  backgroundColor: cs.secondaryContainer,
                  foregroundColor: cs.onSecondaryContainer,
                ),
            ],
          ),
          const SizedBox(height: 12),
        ] else if (!_showGacha) ...[
          Align(
            alignment: Alignment.centerLeft,
            child: InlineBadge(
              label: context.trFmt('portal_box_progress', {'owned': _ownedCount, 'total': _totalMaster}),
              backgroundColor: cs.secondaryContainer,
              foregroundColor: cs.onSecondaryContainer,
            ),
          ),
          const SizedBox(height: 10),
        ],
        if (!_showGacha) ...[
          HorizontalFilterBar(
            children: kBoxCategories.map((catKey) {
              return ExpressiveFilterChip(
                label: context.tr('portal_box_cat_$catKey'),
                selected: _category == catKey,
                onSelected: () {
                  setState(() => _category = catKey);
                  _load();
                },
              );
            }).toList(),
          ),
          const SizedBox(height: 10),
          ExpressiveSearchField(
            controller: _searchCtrl,
            hintText: context.tr('portal_box_search'),
            onChanged: (v) => setState(() => _search = v),
            onClear: () => setState(() => _search = ''),
          ),
          const SizedBox(height: 12),
          if (_loading)
            const Center(child: Padding(padding: EdgeInsets.all(24), child: CircularProgressIndicator()))
          else if (filtered.isEmpty)
            EmptyStateBox(
              message: context.tr('portal_box_empty'),
              icon: Icons.inventory_2_outlined,
            )
          else
            ExpressiveListGroup(
              children: filtered.take(150).map((it) {
                final title = (it['name'] ?? it['title'] ?? 'ID #${it['master_id'] ?? it['id'] ?? ''}').toString();
                final mid = it['master_id'] ?? it['id'] ?? '';
                final level = it['level'];
                final qty = it['quantity'] ?? it['count'];
                final talent = it['talent_stage'];
                final awaken = it['awakening_phase'];
                final sense = it['sense_level'];
                final bt = it['breakthrough_phase'];
                final composer = (it['composer'] ?? '').toString();
                final stella = it['stella_released'] == true;
                final olivier = (it['olivier_status'] as num?)?.toInt() ?? 0;
                final desc = (it['description'] ?? '').toString();
                final parts = <String>['ID $mid'];
                if (level != null) parts.add('Lv.$level');
                if (talent != null) parts.add(context.trFmt('ud_talent', {'n': talent}));
                if (awaken != null && (awaken as num) > 0) parts.add(context.trFmt('ud_awakening', {'n': awaken}));
                if (sense != null && (sense as num) > 1) parts.add('Sense $sense');
                if (bt != null && (bt as num) > 0) parts.add(context.trFmt('ud_breakthrough', {'n': bt}));
                if (qty != null) parts.add('${context.tr('mail_qty')} $qty');
                if (composer.isNotEmpty) parts.add(composer);
                if (stella) parts.add('Stella');
                if (olivier > 0) parts.add('Olivier');
                if (it['locked'] == true) parts.add(context.tr('ud_locked'));
                if (desc.isNotEmpty) parts.add(desc);
                final String? imgKind = _category == 'characters'
                    ? 'character'
                    : (_category == 'posters'
                        ? 'poster'
                        : (_category == 'musics' ? 'jacket' : null));
                final imgVariant = (awaken is num && awaken > 0) ? 1 : 0;
                return ListTile(
                  dense: true,
                  leading: imgKind != null
                      ? GameAssetImage.asset(
                          kind: imgKind,
                          id: mid,
                          baseUrl: widget.api.baseUrl,
                          thumbWidth: 160,
                          variant: imgVariant,
                          width: _category == 'musics' ? 46 : 56,
                          height: 46,
                          borderRadius: 8,
                          caption: title,
                          fallbackIcon: _category == 'musics'
                              ? Icons.music_note_outlined
                              : (_category == 'posters' ? Icons.photo_outlined : Icons.person_outline),
                        )
                      : null,
                  title: Text(title, maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: Text(parts.join(' · '), maxLines: 2, overflow: TextOverflow.ellipsis),
                  trailing: it['rarity'] != null
                      ? InlineBadge(
                          label: '★${it['rarity']}',
                          backgroundColor: cs.secondaryContainer,
                          foregroundColor: cs.onSecondaryContainer,
                        )
                      : null,
                );
              }).toList(),
            ),
        ] else ...[
          if (_loading)
            const Center(child: Padding(padding: EdgeInsets.all(24), child: CircularProgressIndicator()))
          else if (_histories.isEmpty)
            EmptyStateBox(
              message: context.tr('portal_gacha_empty'),
              icon: Icons.casino_outlined,
            )
          else
            ExpressiveListGroup(
              children: _histories.map((h) {
                final results = (h['results'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
                final drawCount = (h['draw_count'] as num?)?.toInt() ?? results.length;
                final timeText = _fmtGachaTs(h['created_at']);
                final gachaName = (h['gacha_name'] ?? 'Gacha #${h['gacha_master_id'] ?? ''}').toString();
                final star4Count = results.where((r) => ((r['rarity'] as num?)?.toInt() ?? 0) >= 4).length;
                return Padding(
                  padding: const EdgeInsets.all(14),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  gachaName,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                                ),
                                if (timeText.isNotEmpty)
                                  Text(
                                    timeText,
                                    style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                  ),
                              ],
                            ),
                          ),
                          const SizedBox(width: 8),
                          Wrap(
                            spacing: 6,
                            children: [
                              InlineBadge(
                                label: (h['summary'] ?? '$drawCount').toString(),
                                backgroundColor: cs.surfaceContainerHighest,
                                foregroundColor: cs.onSurfaceVariant,
                              ),
                              if (star4Count > 0)
                                InlineBadge(
                                  label: '★4 ×$star4Count',
                                  backgroundColor: cs.primaryContainer,
                                  foregroundColor: cs.onPrimaryContainer,
                                ),
                            ],
                          ),
                        ],
                      ),
                      if (results.isNotEmpty) ...[
                        const SizedBox(height: 10),
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          children: results.map((r) {
                            final tid = r['thing_id'] ?? 0;
                            final tt = (r['thing_type'] as num?)?.toInt() ?? 0;
                            final rarity = (r['rarity'] as num?)?.toInt() ?? 0;
                            final qty = (r['quantity'] as num?)?.toInt() ?? 1;
                            final itemName = (r['name'] ?? '#$tid').toString();
                            final assetKind = r['asset_kind']?.toString() ??
                                (tt == 2 ? 'character' : (tt == 3 ? 'poster' : null));
                            final Color bg;
                            final Color fg;
                            if (rarity >= 4) {
                              bg = cs.primaryContainer;
                              fg = cs.onPrimaryContainer;
                            } else if (rarity == 3) {
                              bg = cs.secondaryContainer;
                              fg = cs.onSecondaryContainer;
                            } else {
                              bg = cs.surfaceContainerHigh;
                              fg = cs.onSurface;
                            }
                            return Container(
                              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                              decoration: BoxDecoration(
                                color: bg,
                                borderRadius: BorderRadius.circular(12),
                              ),
                              child: Row(
                                mainAxisSize: MainAxisSize.min,
                                children: [
                                  if (assetKind != null && tid != 0) ...[
                                    GameAssetImage.asset(
                                      kind: assetKind,
                                      id: tid,
                                      baseUrl: widget.api.baseUrl,
                                      thumbWidth: 96,
                                      width: 28,
                                      height: 28,
                                      borderRadius: 6,
                                      fallbackIcon: assetKind == 'poster' ? Icons.photo_outlined : Icons.person_outline,
                                      caption: itemName,
                                    ),
                                    const SizedBox(width: 8),
                                  ],
                                  Flexible(
                                    child: Text(
                                      itemName,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: Theme.of(context).textTheme.bodySmall?.copyWith(
                                            color: fg,
                                            fontWeight: FontWeight.w600,
                                          ),
                                    ),
                                  ),
                                  if (rarity > 0) ...[
                                    const SizedBox(width: 6),
                                    Text(
                                      '★$rarity',
                                      style: Theme.of(context).textTheme.labelSmall?.copyWith(
                                            color: fg,
                                            fontWeight: FontWeight.w800,
                                          ),
                                    ),
                                  ],
                                  if (qty > 1)
                                    Text(
                                      ' ×$qty',
                                      style: Theme.of(context).textTheme.labelSmall?.copyWith(
                                            color: fg,
                                            fontWeight: FontWeight.w700,
                                          ),
                                    ),
                                ],
                              ),
                            );
                          }).toList(),
                        ),
                      ],
                    ],
                  ),
                );
              }).toList(),
            ),
        ],
      ],
    );
  }
}
