import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/player_api.dart';
import '../ui/app_widgets.dart';
import '../widgets/game_asset_image.dart';

const List<String> kLeaderboardKinds = [
  'rate',
  'music',
  'event',
  'course',
  'league',
  'circle',
];

class PortalCommunityScreen extends StatefulWidget {
  final PlayerApi api;
  const PortalCommunityScreen({super.key, required this.api});

  @override
  State<PortalCommunityScreen> createState() => _PortalCommunityScreenState();
}

class _PortalCommunityScreenState extends State<PortalCommunityScreen> {
  String _kind = 'rate';
  final _idCtrl = TextEditingController();
  List<Map<String, dynamic>> _leaderboards = [];
  List<Map<String, dynamic>> _rooms = [];
  List<Map<String, dynamic>> _circles = [];
  List<Map<String, dynamic>> _albums = [];
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  @override
  void dispose() {
    _idCtrl.dispose();
    super.dispose();
  }

  Future<void> _refresh() async {
    setState(() => _loading = true);
    final id = int.tryParse(_idCtrl.text.trim());
    final lb = await widget.api.fetchLeaderboards(kind: _kind, id: id);
    final rooms = await widget.api.fetchMultiLiveRooms();
    final circles = await widget.api.fetchPublicCircles();
    final albums = await widget.api.fetchPublicAlbums();
    if (!mounted) return;
    setState(() {
      _leaderboards = lb;
      _rooms = rooms;
      _circles = circles;
      _albums = albums;
      _loading = false;
    });
  }

  Future<void> _loadLeaderboardOnly() async {
    final id = int.tryParse(_idCtrl.text.trim());
    final lb = await widget.api.fetchLeaderboards(kind: _kind, id: id);
    if (!mounted) return;
    setState(() => _leaderboards = lb);
  }

  Future<void> _showPlayerProfile(int userId) async {
    final res = await widget.api.fetchPublicProfile(userId);
    if (!mounted) return;
    if (res['ok'] != true) {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(context.tr('portal_profile_err'))));
      return;
    }
    final p = (res['profile'] as Map<String, dynamic>?) ?? {};
    final st = (res['stats'] as Map<String, dynamic>?) ?? {};
    final counts = (res['counts'] as Map<String, dynamic>?) ?? {};
    final circle = res['circle'] as Map<String, dynamic>?;
    final hashId = (res['hash_user_id'] ?? '').toString();
    final topScores = (res['top_scores'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    final cs = Theme.of(context).colorScheme;

    await showResponsiveSheet<void>(
      context: context,
      title: '${p['name'] ?? 'Actor'} (UID $userId)',
      builder: (ctx) => Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              if (p['main_character_master_id'] != null) ...[
                GameAssetImage.asset(
                  kind: 'character',
                  id: p['main_character_master_id'],
                  baseUrl: widget.api.baseUrl,
                  thumbWidth: 128,
                  width: 48,
                  height: 48,
                  borderRadius: 24,
                  caption: '${p['name'] ?? 'Actor'}',
                ),
                const SizedBox(width: 12),
              ],
              Expanded(
                child: Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    if (hashId.isNotEmpty)
                      InlineBadge(label: '${ctx.tr('portal_hash_id')}: $hashId'),
                    if (circle != null && (circle['name'] ?? '').toString().isNotEmpty)
                      InlineBadge(
                        label: ctx.trFmt('portal_circle_name', {'name': circle['name']}),
                        backgroundColor: cs.secondaryContainer,
                        foregroundColor: cs.onSecondaryContainer,
                      ),
                  ],
                ),
              ),
            ],
          ),
          if ((p['introduction'] ?? '').toString().isNotEmpty) ...[
            const SizedBox(height: 10),
            Text('${p['introduction']}'),
          ],
          const SizedBox(height: 12),
          MetricGrid(
            mobileColumns: 2,
            wideColumns: 3,
            items: [
              MetricItem(label: 'Rank', value: 'Lv.${p['rank'] ?? 1}'),
              MetricItem(
                label: 'Rate',
                value: '${p['player_rate'] ?? '-'}',
                containerColor: cs.primaryContainer,
                contentColor: cs.onPrimaryContainer,
              ),
              MetricItem(
                label: 'AP / FC / Clear',
                value: '${st['ap_count'] ?? 0} / ${st['fc_count'] ?? 0} / ${st['clear_count'] ?? 0}',
              ),
              MetricItem(label: ctx.tr('thing_type_2'), value: '${counts['characters'] ?? 0}'),
              MetricItem(label: ctx.tr('thing_type_3'), value: '${counts['posters'] ?? 0}'),
              MetricItem(label: ctx.tr('thing_type_14'), value: '${counts['musics'] ?? 0}'),
            ],
          ),
          if (topScores.isNotEmpty) ...[
            const SizedBox(height: 14),
            ExpressiveListGroup(
              children: topScores.take(5).map((s) {
                return ListTile(
                  dense: true,
                  leading: GameAssetImage.asset(
                    kind: 'jacket',
                    id: s['music_id'],
                    baseUrl: widget.api.baseUrl,
                    thumbWidth: 96,
                    width: 34,
                    height: 34,
                    borderRadius: 8,
                    fallbackIcon: Icons.music_note,
                    caption: '${s['music_title'] ?? '#${s['music_id']}'}',
                  ),
                  title: Text(
                    '${s['music_title'] ?? '#${s['music_id']}'} · Lv.${s['level'] ?? '?'}',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
                  ),
                  subtitle: Text(
                    '${s['score'] ?? ''} (${s['clear_lamp'] ?? ''})',
                    style: const TextStyle(fontSize: 12),
                  ),
                );
              }).toList(),
            ),
          ],
        ],
      ),
      actions: [
        if (widget.api.isLoggedIn &&
            widget.api.activeGameUserId != null &&
            widget.api.activeGameUserId != userId)
          FilledButton.tonalIcon(
            onPressed: () async {
              final messenger = ScaffoldMessenger.of(context);
              final sentMsg = context.tr('friends_req_sent');
              final failMsg = context.tr('common_op_failed');
              final res = await widget.api.sendFriendRequest(targetUserId: userId);
              if (mounted) {
                Navigator.of(context).pop();
              }
              messenger.showSnackBar(
                SnackBar(
                  content: Text(
                    res['ok'] == true
                        ? sentMsg
                        : (res['error'] ?? failMsg).toString(),
                  ),
                ),
              );
            },
            icon: const Icon(Icons.person_add_outlined, size: 16),
            label: Text(context.tr('friends_add_btn')),
          ),
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(context.tr('common_close'))),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    return DefaultTabController(
      length: 4,
      child: Column(
        children: [
          Padding(
            padding: EdgeInsets.symmetric(
              horizontal: MediaQuery.sizeOf(context).width >= kMobileBreakpoint ? 20 : 8,
            ),
            child: TabBar(
              isScrollable: false,
              tabAlignment: TabAlignment.fill,
              tabs: [
                Tab(text: context.tr('portal_comm_lb')),
                Tab(text: context.tr('portal_comm_rooms')),
                Tab(text: context.tr('portal_comm_circles')),
                Tab(text: context.tr('portal_comm_albums')),
              ],
            ),
          ),
          Expanded(
            child: _loading
                ? const Center(child: CircularProgressIndicator())
                : TabBarView(
                    children: [
                      _buildLeaderboardsTab(),
                      _buildRoomsTab(),
                      _buildCirclesTab(),
                      _buildAlbumsTab(),
                    ],
                  ),
          ),
        ],
      ),
    );
  }

  Widget _buildLeaderboardsTab() {
    final cs = Theme.of(context).colorScheme;
    return RefreshIndicator(
      onRefresh: _loadLeaderboardOnly,
      child: ResponsiveBody(
        children: [
          HorizontalFilterBar(
            children: kLeaderboardKinds.map((kind) {
              return ExpressiveFilterChip(
                label: context.tr('portal_lb_$kind'),
                selected: _kind == kind,
                onSelected: () {
                  setState(() => _kind = kind);
                  _loadLeaderboardOnly();
                },
              );
            }).toList(),
          ),
          if (_kind == 'music' || _kind == 'event' || _kind == 'course' || _kind == 'league') ...[
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: TextField(
                    controller: _idCtrl,
                    keyboardType: TextInputType.number,
                    decoration: InputDecoration(labelText: context.tr('portal_lb_target_id')),
                    onSubmitted: (_) => _loadLeaderboardOnly(),
                  ),
                ),
                const SizedBox(width: 8),
                FilledButton(onPressed: _loadLeaderboardOnly, child: Text(context.tr('common_search'))),
              ],
            ),
          ],
          const SizedBox(height: 12),
          if (_leaderboards.isEmpty)
            EmptyStateBox(
              message: context.tr('portal_lb_empty'),
              icon: Icons.leaderboard_outlined,
            )
          else
            ExpressiveListGroup(
              children: _leaderboards.map((item) {
                final rank = item['rank'] ?? '-';
                final name = (item['name'] ?? item['title'] ?? 'Player').toString();
                final val = item['value'] ?? item['score'] ?? item['player_rate'] ?? item['points'] ?? '';
                final uid = (item['user_id'] as num?)?.toInt();
                final mcid = item['main_character_master_id'];
                return ListTile(
                  leading: _kind != 'circle' && mcid != null
                      ? Stack(
                          clipBehavior: Clip.none,
                          children: [
                            GameAssetImage.asset(
                              kind: 'character',
                              id: mcid,
                              baseUrl: widget.api.baseUrl,
                              thumbWidth: 128,
                              width: 42,
                              height: 42,
                              borderRadius: 21,
                              enableLightbox: false,
                            ),
                            Positioned(
                              right: -4,
                              bottom: -4,
                              child: CircleAvatar(
                                radius: 10,
                                child: Text('$rank', style: const TextStyle(fontSize: 9, fontWeight: FontWeight.w700)),
                              ),
                            ),
                          ],
                        )
                      : CircleAvatar(child: Text('#$rank')),
                  title: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: uid != null ? Text('UID $uid') : null,
                  trailing: InlineBadge(
                    label: '$val',
                    backgroundColor: cs.secondaryContainer,
                    foregroundColor: cs.onSecondaryContainer,
                  ),
                  onTap: uid != null && _kind != 'circle' ? () => _showPlayerProfile(uid) : null,
                );
              }).toList(),
            ),
        ],
      ),
    );
  }

  Widget _buildRoomsTab() {
    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        children: [
          SectionHeader(
            title: context.trFmt('portal_rooms_public', {'n': _rooms.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 10),
          if (_rooms.isEmpty)
            EmptyStateBox(
              message: context.tr('portal_rooms_empty'),
              icon: Icons.meeting_room_outlined,
            )
          else
            ExpressiveListGroup(
              children: _rooms.map((r) {
                final keyCode = (r['key_code'] ?? '').toString();
                final host = (r['host_name'] ?? 'Host').toString();
                final cnt = r['member_count'] ?? 0;
                final max = r['max_members'] ?? 4;
                final isPriv = r['is_private'] == true;
                final titleText = context.trFmt('portal_rooms_host_line', {
                  'host': host,
                  'code': isPriv ? context.tr('portal_rooms_private') : keyCode,
                });
                final subText = context.trFmt('comm_room_sub', {
                  'cnt': cnt,
                  'max': max,
                  'mid': r['selected_music_id'] ?? 0,
                  'st': r['status'] ?? '',
                });
                final copyBtn = (!isPriv && keyCode.isNotEmpty)
                    ? FilledButton.tonalIcon(
                        onPressed: () async {
                          final copiedMsg = context.trFmt('portal_rooms_copied', {'code': keyCode});
                          final failMsg = context.tr('common_op_failed');
                          final ok = await copyTextToClipboard(keyCode);
                          if (!mounted) return;
                          ScaffoldMessenger.of(context).showSnackBar(
                            SnackBar(content: Text(ok ? copiedMsg : failMsg)),
                          );
                        },
                        icon: const Icon(Icons.copy, size: 16),
                        label: Text(context.tr('portal_rooms_copy_code')),
                      )
                    : null;

                return Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
                  child: LayoutBuilder(
                    builder: (context, constraints) {
                      final info = Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(titleText, style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600)),
                          const SizedBox(height: 2),
                          Text(subText, style: Theme.of(context).textTheme.bodySmall),
                        ],
                      );
                      if (copyBtn == null) return info;
                      if (constraints.maxWidth < 480) {
                        return Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            info,
                            const SizedBox(height: 8),
                            Align(alignment: Alignment.centerRight, child: copyBtn),
                          ],
                        );
                      }
                      return Row(
                        children: [
                          Expanded(child: info),
                          const SizedBox(width: 12),
                          copyBtn,
                        ],
                      );
                    },
                  ),
                );
              }).toList(),
            ),
        ],
      ),
    );
  }

  Widget _buildCirclesTab() {
    final cs = Theme.of(context).colorScheme;
    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        children: [
          SectionHeader(
            title: context.trFmt('comm_circles', {'n': _circles.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 10),
          if (_circles.isEmpty)
            EmptyStateBox(
              message: context.tr('comm_no_circles'),
              icon: Icons.groups_outlined,
            )
          else
            ExpressiveListGroup(
              children: _circles.map((c) {
                return ListTile(
                  title: Text('${c['name'] ?? 'Circle'} (#${c['circle_id'] ?? c['id'] ?? ''})',
                      maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: Text('${c['description'] ?? ''}', maxLines: 2, overflow: TextOverflow.ellipsis),
                  trailing: InlineBadge(
                    icon: Icons.people_outline,
                    label: '${c['member_count'] ?? 0}',
                    backgroundColor: cs.secondaryContainer,
                    foregroundColor: cs.onSecondaryContainer,
                  ),
                );
              }).toList(),
            ),
        ],
      ),
    );
  }

  Widget _buildAlbumsTab() {
    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        children: [
          SectionHeader(
            title: '${context.tr('portal_comm_albums')} (${_albums.length})',
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 10),
          if (_albums.isEmpty)
            EmptyStateBox(
              message: context.tr('portal_albums_empty'),
              icon: Icons.photo_library_outlined,
            )
          else
            ExpressiveListGroup(
              children: _albums.map((a) {
                return ListTile(
                  title: Text('${a['title'] ?? 'Album #${a['id'] ?? ''}'}',
                      maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: Text(context.trFmt('portal_albums_sub', {
                    'owner': a['owner_name'] ?? 'UID ${a['user_id'] ?? ''}',
                    'likes': a['like_count'] ?? 0,
                  })),
                );
              }).toList(),
            ),
        ],
      ),
    );
  }
}
