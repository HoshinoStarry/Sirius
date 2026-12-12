import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/player_api.dart';
import '../ui/app_widgets.dart';
import '../widgets/game_asset_image.dart';

class PortalFriendsScreen extends StatefulWidget {
  final PlayerApi api;
  const PortalFriendsScreen({super.key, required this.api});

  @override
  State<PortalFriendsScreen> createState() => _PortalFriendsScreenState();
}

class _PortalFriendsScreenState extends State<PortalFriendsScreen>
    with AutomaticKeepAliveClientMixin {
  final _searchCtrl = TextEditingController();
  bool _loading = true;
  bool _searching = false;
  bool _busy = false;
  String _myHashId = '';
  int _section = 0; // 0=friends, 1=incoming, 2=outgoing, 3=blocked
  List<Map<String, dynamic>> _friends = [];
  List<Map<String, dynamic>> _incoming = [];
  List<Map<String, dynamic>> _outgoing = [];
  List<Map<String, dynamic>> _blocked = [];
  List<Map<String, dynamic>>? _searchResults;

  @override
  bool get wantKeepAlive => true;

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  @override
  void dispose() {
    _searchCtrl.dispose();
    super.dispose();
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _refresh() async {
    if (!widget.api.isLoggedIn || widget.api.activeGameUserId == null) {
      if (mounted) setState(() => _loading = false);
      return;
    }
    setState(() => _loading = true);
    final res = await widget.api.fetchFriendsOverview();
    if (!mounted) return;
    if (res['ok'] == true) {
      setState(() {
        _myHashId = (res['my_hash_id'] ?? '').toString();
        _friends = (res['friends'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _incoming = (res['incoming'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _outgoing = (res['outgoing'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _blocked = (res['blocked'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _loading = false;
      });
    } else {
      setState(() => _loading = false);
    }
  }

  Future<void> _runSearch() async {
    final q = _searchCtrl.text.trim();
    if (q.isEmpty) {
      setState(() => _searchResults = null);
      return;
    }
    setState(() => _searching = true);
    final res = await widget.api.searchFriends(q);
    if (!mounted) return;
    setState(() {
      _searching = false;
      _searchResults = res['ok'] == true
          ? (res['results'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>()
          : <Map<String, dynamic>>[];
    });
  }

  Future<void> _performAction(
    Future<Map<String, dynamic>> Function() action, {
    String? successMsg,
  }) async {
    final failMsg = context.tr('common_op_failed');
    setState(() => _busy = true);
    final res = await action();
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      if (successMsg != null && successMsg.isNotEmpty) {
        _snack(successMsg);
      }
      await _refresh();
      if (_searchCtrl.text.trim().isNotEmpty && _searchResults != null) {
        await _runSearch();
      }
    } else {
      _snack((res['error'] ?? failMsg).toString());
    }
  }

  Future<void> _confirmRemove(int uid, String name) async {
    final yes = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(ctx.tr('friends_remove')),
        content: Text(ctx.trFmt('friends_remove_confirm', {'name': name})),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: Text(ctx.tr('common_cancel')),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: Text(ctx.tr('common_confirm')),
          ),
        ],
      ),
    );
    if (yes == true && mounted) {
      await _performAction(() => widget.api.removeFriend(uid));
    }
  }

  Future<void> _confirmBlock(int uid, String name) async {
    final yes = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(ctx.tr('friends_block')),
        content: Text(ctx.trFmt('friends_block_confirm', {'name': name})),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: Text(ctx.tr('common_cancel')),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: Text(ctx.tr('common_confirm')),
          ),
        ],
      ),
    );
    if (yes == true && mounted) {
      await _performAction(() => widget.api.blockFriend(uid));
    }
  }

  Future<void> _showPlayerProfile(int userId) async {
    final errMsg = context.tr('portal_profile_err');
    final res = await widget.api.fetchPublicProfile(userId);
    if (!mounted) return;
    if (res['ok'] != true) {
      _snack(errMsg);
      return;
    }
    final p = (res['profile'] as Map<String, dynamic>?) ?? {};
    final st = (res['stats'] as Map<String, dynamic>?) ?? {};
    final circle = res['circle'] as Map<String, dynamic>?;
    final hashId = (res['hash_user_id'] ?? '').toString();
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
                  borderRadius: 12,
                  fallbackIcon: Icons.person,
                ),
                const SizedBox(width: 12),
              ],
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (hashId.isNotEmpty)
                      Text(
                        '${ctx.tr('portal_friend_code')}: $hashId',
                        style: Theme.of(ctx).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                      ),
                    if ((p['introduction'] ?? '').toString().trim().isNotEmpty)
                      Text(p['introduction'].toString()),
                    if (circle != null)
                      Text(
                        ctx.trFmt('portal_circle_name', {'name': circle['name'] ?? ''}),
                        style: Theme.of(ctx).textTheme.bodySmall?.copyWith(color: cs.primary),
                      ),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          MetricGrid(
            mobileColumns: 3,
            wideColumns: 3,
            items: [
              MetricItem(label: 'Rank', value: 'Lv.${p['rank'] ?? 1}'),
              MetricItem(
                label: 'Rate',
                value: p['is_public_player_rate'] == true ? '${p['player_rate'] ?? 0}' : ctx.tr('portal_rate_private'),
              ),
              MetricItem(
                label: 'AP / FC',
                value: '${st['ap_count'] ?? 0} / ${st['fc_count'] ?? 0}',
              ),
            ],
          ),
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(context.tr('common_close'))),
      ],
    );
  }

  Widget _playerAvatar(Map<String, dynamic> item, String name) {
    final charId = (item['main_character_master_id'] as num?)?.toInt() ?? 0;
    if (charId > 0) {
      return GameAssetImage.asset(
        kind: 'character',
        id: charId,
        baseUrl: widget.api.baseUrl,
        thumbWidth: 96,
        width: 42,
        height: 42,
        borderRadius: 12,
        enableLightbox: false,
        fallbackIcon: Icons.person,
        caption: name,
      );
    }
    return CircleAvatar(
      radius: 21,
      child: Text(name.isNotEmpty ? name[0].toUpperCase() : 'A'),
    );
  }

  String _playerSubtitle(BuildContext context, Map<String, dynamic> item) {
    final rank = item['player_rank'] ?? 1;
    final hashId = (item['hash_user_id'] ?? '').toString();
    final isPub = item['is_public_player_rate'] != false;
    final rate = item['player_rate'];
    final intro = (item['introduction'] ?? '').toString().trim();
    return [
      'Lv.$rank',
      if (isPub && rate != null) 'Rate ${(rate as num).toStringAsFixed(2)}',
      if (hashId.isNotEmpty) hashId,
      if (intro.isNotEmpty) intro,
    ].join(' · ');
  }

  Widget _buildSearchResultTile(BuildContext context, Map<String, dynamic> item) {
    final uid = (item['user_id'] as num?)?.toInt() ?? 0;
    final name = (item['name'] ?? 'Actor').toString();
    final rel = (item['relation'] ?? 'none').toString();
    final cs = Theme.of(context).colorScheme;

    Widget trailing;
    if (rel == 'friend') {
      trailing = InlineBadge(
        label: context.tr('friends_already'),
        backgroundColor: cs.primaryContainer,
        foregroundColor: cs.onPrimaryContainer,
      );
    } else if (rel == 'outgoing') {
      trailing = InlineBadge(label: context.tr('friends_req_sent'));
    } else if (rel == 'incoming') {
      trailing = FilledButton.tonal(
        onPressed: _busy ? null : () => _performAction(() => widget.api.acceptFriendRequest(uid)),
        child: Text(context.tr('friends_accept')),
      );
    } else if (rel == 'blocked') {
      trailing = OutlinedButton(
        onPressed: _busy ? null : () => _performAction(() => widget.api.unblockFriend(uid)),
        child: Text(context.tr('friends_unblock')),
      );
    } else {
      trailing = FilledButton.tonalIcon(
        onPressed: _busy
            ? null
            : () => _performAction(
                  () => widget.api.sendFriendRequest(targetUserId: uid),
                  successMsg: context.tr('friends_req_sent'),
                ),
        icon: const Icon(Icons.person_add_outlined, size: 16),
        label: Text(context.tr('friends_add_btn')),
      );
    }

    return ListTile(
      leading: _playerAvatar(item, name),
      title: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis),
      subtitle: Text(
        _playerSubtitle(context, item),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
      ),
      trailing: trailing,
      onTap: () => _showPlayerProfile(uid),
    );
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    final cs = Theme.of(context).colorScheme;

    if (_loading) {
      return const Center(child: CircularProgressIndicator());
    }

    Widget listBody;
    if (_section == 0) {
      listBody = _friends.isEmpty
          ? EmptyStateBox(message: context.tr('friends_empty'), icon: Icons.people_outline)
          : ExpressiveListGroup(
              children: _friends.map((f) {
                final uid = (f['user_id'] as num?)?.toInt() ?? 0;
                final name = (f['name'] ?? 'Actor').toString();
                final fav = f['is_favorite'] == true;
                return ListTile(
                  leading: _playerAvatar(f, name),
                  title: Row(
                    children: [
                      Expanded(
                        child: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis),
                      ),
                      if (fav) Icon(Icons.star, size: 16, color: cs.primary),
                    ],
                  ),
                  subtitle: Text(
                    _playerSubtitle(context, f),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                  onTap: () => _showPlayerProfile(uid),
                  trailing: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      IconButton(
                        tooltip: context.tr('friends_favorite'),
                        onPressed: _busy
                            ? null
                            : () => _performAction(() => widget.api.setFriendFavorite(uid, !fav)),
                        icon: Icon(
                          fav ? Icons.star : Icons.star_outline,
                          size: 20,
                          color: fav ? cs.primary : cs.onSurfaceVariant,
                        ),
                      ),
                      PopupMenuButton<String>(
                        onSelected: (act) {
                          if (act == 'remove') {
                            _confirmRemove(uid, name);
                          } else if (act == 'block') {
                            _confirmBlock(uid, name);
                          }
                        },
                        itemBuilder: (ctx) => [
                          PopupMenuItem(
                            value: 'remove',
                            child: Text(ctx.tr('friends_remove')),
                          ),
                          PopupMenuItem(
                            value: 'block',
                            child: Text(
                              ctx.tr('friends_block'),
                              style: TextStyle(color: Theme.of(ctx).colorScheme.error),
                            ),
                          ),
                        ],
                      ),
                    ],
                  ),
                );
              }).toList(),
            );
    } else if (_section == 1) {
      listBody = _incoming.isEmpty
          ? EmptyStateBox(message: context.tr('friends_incoming_empty'), icon: Icons.inbox_outlined)
          : ExpressiveListGroup(
              children: _incoming.map((r) {
                final uid = (r['user_id'] as num?)?.toInt() ?? 0;
                final name = (r['name'] ?? 'Actor').toString();
                return ListTile(
                  leading: _playerAvatar(r, name),
                  title: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: Text(
                    _playerSubtitle(context, r),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                  onTap: () => _showPlayerProfile(uid),
                  trailing: Wrap(
                    spacing: 6,
                    children: [
                      FilledButton.tonal(
                        onPressed: _busy ? null : () => _performAction(() => widget.api.acceptFriendRequest(uid)),
                        child: Text(context.tr('friends_accept')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _performAction(() => widget.api.denyFriendRequest(uid)),
                        child: Text(context.tr('friends_deny')),
                      ),
                    ],
                  ),
                );
              }).toList(),
            );
    } else if (_section == 2) {
      listBody = _outgoing.isEmpty
          ? EmptyStateBox(message: context.tr('friends_outgoing_empty'), icon: Icons.outbox_outlined)
          : ExpressiveListGroup(
              children: _outgoing.map((r) {
                final uid = (r['user_id'] as num?)?.toInt() ?? 0;
                final name = (r['name'] ?? 'Actor').toString();
                return ListTile(
                  leading: _playerAvatar(r, name),
                  title: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: Text(
                    _playerSubtitle(context, r),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                  onTap: () => _showPlayerProfile(uid),
                  trailing: OutlinedButton(
                    onPressed: _busy ? null : () => _performAction(() => widget.api.cancelFriendRequest(uid)),
                    child: Text(context.tr('friends_cancel')),
                  ),
                );
              }).toList(),
            );
    } else {
      listBody = _blocked.isEmpty
          ? EmptyStateBox(message: context.tr('friends_blocked_empty'), icon: Icons.block_outlined)
          : ExpressiveListGroup(
              children: _blocked.map((b) {
                final uid = (b['user_id'] as num?)?.toInt() ?? 0;
                final name = (b['name'] ?? 'Actor').toString();
                return ListTile(
                  leading: _playerAvatar(b, name),
                  title: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: Text(
                    _playerSubtitle(context, b),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                  trailing: OutlinedButton(
                    onPressed: _busy ? null : () => _performAction(() => widget.api.unblockFriend(uid)),
                    child: Text(context.tr('friends_unblock')),
                  ),
                );
              }).toList(),
            );
    }

    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        children: [
          ExpressiveHeroCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (_myHashId.isNotEmpty) ...[
                  ActionChip(
                    avatar: const Icon(Icons.copy, size: 16),
                    label: Text('${context.tr('friends_my_code')}: $_myHashId'),
                    onPressed: () async {
                      final copiedMsg = context.tr('common_copied');
                      final ok = await copyTextToClipboard(_myHashId);
                      if (!mounted || !ok) return;
                      _snack(copiedMsg);
                    },
                  ),
                  const SizedBox(height: 12),
                ],
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: _searchCtrl,
                        onSubmitted: (_) => _runSearch(),
                        decoration: InputDecoration(
                          labelText: context.tr('friends_search_hint'),
                          suffixIcon: _searchCtrl.text.trim().isEmpty
                              ? null
                              : IconButton(
                                  icon: const Icon(Icons.close, size: 18),
                                  onPressed: () {
                                    _searchCtrl.clear();
                                    setState(() => _searchResults = null);
                                  },
                                ),
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    FilledButton.tonal(
                      onPressed: _searching ? null : _runSearch,
                      child: Text(context.tr('friends_search_btn')),
                    ),
                  ],
                ),
                if (_searching) ...[
                  const SizedBox(height: 10),
                  const LinearProgressIndicator(),
                ] else if (_searchResults != null) ...[
                  const SizedBox(height: 12),
                  if (_searchResults!.isEmpty)
                    EmptyStateBox(
                      message: context.tr('friends_search_empty'),
                      icon: Icons.person_search_outlined,
                    )
                  else
                    ExpressiveListGroup(
                      itemColor: cs.surface,
                      children: _searchResults!
                          .map((item) => _buildSearchResultTile(context, item))
                          .toList(),
                    ),
                ],
              ],
            ),
          ),
          const SizedBox(height: 16),
          HorizontalFilterBar(
            children: [
              ExpressiveFilterChip(
                label: context.trFmt('friends_list_tab', {'n': _friends.length}),
                selected: _section == 0,
                onSelected: () => setState(() => _section = 0),
              ),
              ExpressiveFilterChip(
                label: context.trFmt('friends_incoming_tab', {'n': _incoming.length}),
                selected: _section == 1,
                onSelected: () => setState(() => _section = 1),
              ),
              ExpressiveFilterChip(
                label: context.trFmt('friends_outgoing_tab', {'n': _outgoing.length}),
                selected: _section == 2,
                onSelected: () => setState(() => _section = 2),
              ),
              ExpressiveFilterChip(
                label: context.trFmt('friends_blocked_tab', {'n': _blocked.length}),
                selected: _section == 3,
                onSelected: () => setState(() => _section = 3),
              ),
            ],
          ),
          const SizedBox(height: 12),
          listBody,
        ],
      ),
    );
  }
}
