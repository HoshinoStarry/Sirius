import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/sod_bridge.dart';
import '../ui/app_widgets.dart';
import '../widgets/game_asset_image.dart';
import 'user_detail_screen.dart';

const Map<int, String> kThingTypeLabels = {
  13: '星石',
  12: '金币',
  15: '体力',
  1: '道具',
  2: '角色',
  3: '海报',
  4: '饰品',
  14: '乐曲',
  5: '服装',
  6: '称号',
  7: '贴纸',
  8: '名牌',
  9: '昵称色',
  10: '炸弹',
  11: '音符',
  16: '装饰',
  17: '相册',
  18: '名牌底色',
  19: '头像框',
  20: '背景',
};

String thingTypeLabel(int type) =>
    kThingTypeLabels[type] ?? '#$type';

String localizedThingTypeLabel(BuildContext context, int type) {
  final key = 'thing_type_$type';
  final res = context.tr(key);
  return res == key ? '#$type' : res;
}

Future<bool> showMailGiftDialog({
  required BuildContext context,
  required SodBridge bridge,
  int? targetUserId,
  String? targetName,
}) async {
  final sent = await Navigator.of(context).push<bool>(
    MaterialPageRoute(
      builder: (_) => _MailGiftPage(
        bridge: bridge,
        targetUserId: targetUserId,
        targetName: targetName,
      ),
    ),
  );
  return sent == true;
}

class _MailGiftPage extends StatefulWidget {
  final SodBridge bridge;
  final int? targetUserId;
  final String? targetName;
  const _MailGiftPage({
    required this.bridge,
    this.targetUserId,
    this.targetName,
  });

  @override
  State<_MailGiftPage> createState() => _MailGiftPageState();
}

class _MailGiftPageState extends State<_MailGiftPage> {
  int _thingType = 13;
  final _thingIdCtrl = TextEditingController(text: '0');
  final _qtyCtrl = TextEditingController(text: '3000');
  final _titleCtrl = TextEditingController();
  final _descCtrl = TextEditingController();
  final _expireCtrl = TextEditingController(text: '30');
  bool _direct = false;
  final List<Map<String, dynamic>> _queue = [];
  bool _sending = false;
  bool _initTitle = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!_initTitle) {
      _titleCtrl.text = context.tr('mail_default_title');
      _initTitle = true;
    }
  }

  bool _noIdType(int t) => t == 12 || t == 13 || t == 15;

  @override
  void dispose() {
    _thingIdCtrl.dispose();
    _qtyCtrl.dispose();
    _titleCtrl.dispose();
    _descCtrl.dispose();
    _expireCtrl.dispose();
    super.dispose();
  }

  Future<void> _send() async {
    final items = _queue.isNotEmpty
        ? List<Map<String, dynamic>>.from(_queue)
        : [
            {
              'thing_type': _thingType,
              'thing_id': _noIdType(_thingType) ? 0 : (int.tryParse(_thingIdCtrl.text.trim()) ?? 0),
              'quantity': int.tryParse(_qtyCtrl.text.trim()) ?? 1,
            }
          ];
    if (items.every((e) => (e['quantity'] as int) <= 0)) return;
    setState(() => _sending = true);
    final expire = int.tryParse(_expireCtrl.text.trim()) ?? 30;
    final Map<String, dynamic>? resp;
    if (widget.targetUserId == null) {
      resp = await widget.bridge.broadcastMail(
        items: items,
        title: _titleCtrl.text.trim(),
        description: _descCtrl.text.trim(),
        expireDays: expire,
        direct: _direct,
      );
    } else {
      resp = await widget.bridge.sendUserMail(
        widget.targetUserId!,
        items: items,
        title: _titleCtrl.text.trim(),
        description: _descCtrl.text.trim(),
        expireDays: expire,
        direct: _direct,
      );
    }
    if (!mounted) return;
    setState(() => _sending = false);
    if (resp?['ok'] == true) {
      Navigator.of(context).pop(true);
    } else {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(context.tr('common_op_failed'))));
    }
  }

  @override
  Widget build(BuildContext context) {
    final title = widget.targetUserId == null
        ? context.tr('mail_broadcast_title')
        : context.trFmt('mail_target_title', {'name': widget.targetName ?? widget.targetUserId});
    final presets = <({String label, int type, int id, int qty})>[
      (label: '3000 ${localizedThingTypeLabel(context, 13)}', type: 13, id: 0, qty: 3000),
      (label: '10000 ${localizedThingTypeLabel(context, 13)}', type: 13, id: 0, qty: 10000),
      (label: '1000000 ${localizedThingTypeLabel(context, 12)}', type: 12, id: 0, qty: 1000000),
      (label: '100 ${localizedThingTypeLabel(context, 15)}', type: 15, id: 0, qty: 100),
      (label: '100 #130001', type: 1, id: 130001, qty: 100),
      (label: '10 #210001', type: 1, id: 210001, qty: 10),
      (label: '500 #120002', type: 1, id: 120002, qty: 500),
    ];
    return Scaffold(
      appBar: AppBar(title: Text(title)),
      body: ResponsiveBody(
        children: [
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: presets.map((p) {
              return ActionChip(
                label: Text(p.label, style: const TextStyle(fontSize: 12)),
                onPressed: () {
                  setState(() {
                    _thingType = p.type;
                    _thingIdCtrl.text = '${p.id}';
                    _qtyCtrl.text = '${p.qty}';
                  });
                },
              );
            }).toList(),
          ),
          const SizedBox(height: 14),
          DropdownButtonFormField<int>(
            initialValue: _thingType,
            isExpanded: true,
            decoration: InputDecoration(labelText: context.tr('mail_type')),
            items: kThingTypeLabels.keys
                .map((k) => DropdownMenuItem(value: k, child: Text('$k · ${localizedThingTypeLabel(context, k)}')))
                .toList(),
            onChanged: (v) {
              if (v == null) return;
              setState(() {
                _thingType = v;
                if (_noIdType(v)) _thingIdCtrl.text = '0';
              });
            },
          ),
          const SizedBox(height: 10),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: ResponsiveFormRow(
                  mobileColumns: 2,
                  spacing: 8,
                  children: [
                    if (!_noIdType(_thingType))
                      TextField(
                        controller: _thingIdCtrl,
                        keyboardType: TextInputType.number,
                        decoration: const InputDecoration(labelText: 'Master ID'),
                      ),
                    TextField(
                      controller: _qtyCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(labelText: context.tr('mail_qty')),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              IconButton.filledTonal(
                tooltip: context.tr('mail_add_queue'),
                icon: const Icon(Icons.add),
                onPressed: () {
                  final tid = _noIdType(_thingType) ? 0 : (int.tryParse(_thingIdCtrl.text.trim()) ?? 0);
                  final qty = int.tryParse(_qtyCtrl.text.trim()) ?? 1;
                  if (qty <= 0) return;
                  setState(() {
                    _queue.add({'thing_type': _thingType, 'thing_id': tid, 'quantity': qty});
                  });
                },
              ),
            ],
          ),
          if (_queue.isNotEmpty) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 4,
              children: List.generate(_queue.length, (idx) {
                final item = _queue[idx];
                final tt = item['thing_type'] as int;
                final ti = item['thing_id'] as int;
                final tq = item['quantity'] as int;
                final label = ti > 0
                    ? '${localizedThingTypeLabel(context, tt)} #$ti × $tq'
                    : '${localizedThingTypeLabel(context, tt)} × $tq';
                return InputChip(
                  label: Text(label, style: const TextStyle(fontSize: 12)),
                  onDeleted: () => setState(() => _queue.removeAt(idx)),
                );
              }),
            ),
          ],
          const SizedBox(height: 12),
          TextField(
            controller: _titleCtrl,
            decoration: InputDecoration(labelText: context.tr('mail_title')),
          ),
          const SizedBox(height: 10),
          TextField(
            controller: _descCtrl,
            maxLines: 2,
            decoration: InputDecoration(labelText: context.tr('mail_body')),
          ),
          const SizedBox(height: 10),
          ResponsiveFormRow(
            mobileColumns: 1,
            children: [
              TextField(
                controller: _expireCtrl,
                keyboardType: TextInputType.number,
                decoration: InputDecoration(labelText: context.tr('mail_expire_days')),
              ),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(context.tr('mail_direct')),
                value: _direct,
                onChanged: (v) => setState(() => _direct = v),
              ),
            ],
          ),
        ],
      ),
      bottomNavigationBar: SafeArea(
        child: Align(
          alignment: Alignment.bottomCenter,
          heightFactor: 1,
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 880),
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 8, 16, 12),
              child: SizedBox(
                width: double.infinity,
                child: FilledButton.icon(
                  onPressed: _sending ? null : _send,
                  icon: const Icon(Icons.send),
                  label: Text(_sending ? context.tr('common_sending') : context.tr('common_send')),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class UsersScreen extends StatefulWidget {
  final SodBridge bridge;
  const UsersScreen({super.key, required this.bridge});

  @override
  State<UsersScreen> createState() => _UsersScreenState();
}

class _UsersScreenState extends State<UsersScreen> {
  List<Map<String, dynamic>> _users = [];
  List<Map<String, dynamic>> _webUsers = [];
  List<Map<String, dynamic>> _devApps = [];
  int? _currentAdminWebUserId;
  Map<String, dynamic>? _config;
  bool _loading = true;
  bool _busy = false;
  final _searchCtrl = TextEditingController();
  String _search = '';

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

  Future<void> _refresh() async {
    setState(() => _loading = true);
    final users = await widget.bridge.fetchUsers();
    final cfg = await widget.bridge.fetchConfig();
    final webUsers = kIsWeb ? await widget.bridge.fetchWebUsers() : <Map<String, dynamic>>[];
    final devApps = kIsWeb ? await widget.bridge.listDeveloperApplications() : <Map<String, dynamic>>[];
    final auth = kIsWeb ? await widget.bridge.checkAdminAuth() : null;
    if (!mounted) return;
    setState(() {
      _users = users;
      _webUsers = webUsers;
      _devApps = devApps;
      _currentAdminWebUserId = (auth?['web_user']?['web_user_id'] as num?)?.toInt();
      _config = cfg;
      _loading = false;
    });
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _toggleGlobalUnlockMusic(bool v) async {
    if (_config == null) return;
    final cfg = Map<String, dynamic>.from(_config!);
    cfg['unlock_all_music'] = v;
    final ok = await widget.bridge.saveConfig(cfg);
    if (!mounted) return;
    if (ok) {
      setState(() => _config = cfg);
      _snack(v ? context.tr('users_enabled_unlock') : context.tr('users_disabled_unlock'));
    } else {
      _snack(context.tr('common_save_failed'));
    }
  }

  Future<void> _unlockAllMusicEverywhere() async {
    setState(() => _busy = true);
    final res = await widget.bridge.unlockAllMusicForAll();
    if (!mounted) return;
    setState(() => _busy = false);
    if (res != null && res['ok'] == true) {
      _snack(context.trFmt('users_unlocked_all_msg', {'n': res['user_count']}));
      await _refresh();
    } else {
      _snack(context.tr('common_op_failed'));
    }
  }

  Future<void> _openCreateUserPage() async {
    final name = await Navigator.of(context).push<String>(
      MaterialPageRoute(builder: (_) => const _CreateUserPage()),
    );
    if (name == null || name.isEmpty) return;
    final created = await widget.bridge.createUser(name);
    if (!mounted) return;
    if (created != null && created['ok'] == true) {
      final uid = created['user']?['user_id'] ?? created['user_id'];
      _snack(context.trFmt('users_created_uid', {'uid': uid}));
      await _refresh();
    } else {
      _snack(context.tr('common_op_failed'));
    }
  }

  Future<void> _openImportPage() async {
    final res = await Navigator.of(context).push<({String? jsonRaw, PickedFileData? sqliteFile})>(
      MaterialPageRoute(builder: (_) => _ImportJsonPage(bridge: widget.bridge)),
    );
    if (res == null || !mounted) return;
    if (res.sqliteFile != null) {
      final dbRes = await widget.bridge.importSqliteDb(res.sqliteFile!.bytes);
      if (!mounted) return;
      if (dbRes?['ok'] == true) {
        _snack(context.tr('common_sqlite_restored'));
        await _refresh();
      } else {
        _snack(context.trFmt('common_import_failed', {'err': dbRes?['error'] ?? ''}));
      }
      return;
    }
    final raw = res.jsonRaw;
    if (raw == null || raw.isEmpty) return;
    final jsonRes = await widget.bridge.importUserJson(raw, mode: 'new');
    if (!mounted) return;
    if (jsonRes?['ok'] == true) {
      _snack(context.trFmt('users_imported_uid', {'uid': jsonRes?['user_id']}));
      await _refresh();
    } else {
      _snack(context.trFmt('common_import_failed', {'err': jsonRes?['error'] ?? ''}));
    }
  }

  Future<void> _exportAndShareAll(String format) async {
    if (kIsWeb) {
      widget.bridge.openDownloadUrl(widget.bridge.fullExportUrl(format: format));
      return;
    }
    setState(() => _busy = true);
    final res = await widget.bridge.exportAllToDisk(format: format);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res == null || res['ok'] != true) {
      _snack(context.tr('common_export_failed'));
      return;
    }
    final path = (res['path'] ?? '').toString();
    final filename = (res['filename'] ?? '').toString();
    final mime = (res['mime_type'] ?? 'application/octet-stream').toString();
    final shared = await widget.bridge.shareFile(path, mimeType: mime);
    if (!mounted) return;
    _snack(shared ? context.trFmt('common_shared_file', {'name': filename}) : context.trFmt('common_saved_path', {'path': path}));
  }

  Future<void> _exportAndShareUser(Map<String, dynamic> user, String format) async {
    final uid = (user['user_id'] as num?)?.toInt() ?? 0;
    if (uid <= 0) return;
    if (kIsWeb) {
      widget.bridge.openDownloadUrl(widget.bridge.userExportUrl(uid, format: format));
      return;
    }
    final res = await widget.bridge.exportUserToDisk(uid, format: format);
    if (!mounted) return;
    if (res == null || res['ok'] != true) {
      _snack(context.tr('common_export_failed'));
      return;
    }
    final path = (res['path'] ?? '').toString();
    final filename = (res['filename'] ?? '').toString();
    final mime = (res['mime_type'] ?? 'application/octet-stream').toString();
    final shared = await widget.bridge.shareFile(path, mimeType: mime);
    if (!mounted) return;
    _snack(shared ? context.trFmt('common_shared_file', {'name': filename}) : context.trFmt('common_saved_path', {'path': path}));
  }

  Future<void> _openExportsPage() async {
    await Navigator.of(context).push<void>(
      MaterialPageRoute(builder: (_) => _ExportsPage(bridge: widget.bridge)),
    );
  }

  Future<void> _handleMoreAction(String action, bool globalUnlock) async {
    switch (action) {
      case 'broadcast':
        final ok = await showMailGiftDialog(
          context: context,
          bridge: widget.bridge,
        );
        if (!mounted) return;
        if (ok) {
          _snack(context.tr('common_done'));
          await _refresh();
        }
        break;
      case 'toggle_unlock':
        await _toggleGlobalUnlockMusic(!globalUnlock);
        break;
      case 'unlock_all':
        await _unlockAllMusicEverywhere();
        break;
      case 'import':
        await _openImportPage();
        break;
      case 'export_zip':
        await _exportAndShareAll('zip');
        break;
      case 'export_json':
        await _exportAndShareAll('json');
        break;
      case 'export_sqlite':
        await _exportAndShareAll('sqlite');
        break;
      case 'exports_list':
        await _openExportsPage();
        break;
    }
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final globalUnlock = _config?['unlock_all_music'] == true;
    final q = _search.trim().toLowerCase();

    final usersById = <int, Map<String, dynamic>>{};
    for (final u in _users) {
      final uid = (u['user_id'] as num?)?.toInt();
      if (uid != null && uid > 0) usersById[uid] = u;
    }

    final filtered = _users.where((u) {
      if (q.isEmpty) return true;
      final name = (u['name'] ?? '').toString().toLowerCase();
      final uid = (u['user_id'] ?? '').toString();
      final hashId = (u['hash_user_id'] ?? '').toString().toLowerCase();
      return name.contains(q) || uid.contains(q) || hashId.contains(q);
    }).toList();

    final boundGameIds = <int>{};
    for (final w in _webUsers) {
      final bindings = (w['bindings'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
      for (final b in bindings) {
        final gid = (b['game_user_id'] as num?)?.toInt() ?? 0;
        if (gid > 0) boundGameIds.add(gid);
      }
    }
    for (final u in _users) {
      final uid = (u['user_id'] as num?)?.toInt() ?? 0;
      if (uid > 0 && (u['bound_web_username'] ?? '').toString().isNotEmpty) {
        boundGameIds.add(uid);
      }
    }

    final filteredWeb = _webUsers.where((w) {
      if (q.isEmpty) return true;
      final wid = (w['web_user_id'] as num?)?.toInt() ?? 0;
      final u = (w['username'] ?? '').toString().toLowerCase();
      final d = (w['display_name'] ?? '').toString().toLowerCase();
      if (u.contains(q) || d.contains(q) || wid.toString().contains(q)) return true;
      final bindings = (w['bindings'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
      for (final b in bindings) {
        final gid = (b['game_user_id'] as num?)?.toInt() ?? 0;
        final gname = (b['name'] ?? usersById[gid]?['name'] ?? '').toString().toLowerCase();
        if (gname.contains(q) || gid.toString().contains(q)) return true;
      }
      for (final app in _devApps) {
        if ((app['web_user_id'] as num?)?.toInt() == wid &&
            (app['app_name'] ?? '').toString().toLowerCase().contains(q)) {
          return true;
        }
      }
      return false;
    }).toList();

    final unboundGames = filtered.where((u) {
      final uid = (u['user_id'] as num?)?.toInt() ?? 0;
      return !boundGameIds.contains(uid);
    }).toList();

    return Scaffold(
      backgroundColor: Colors.transparent,
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _openCreateUserPage,
        icon: const Icon(Icons.person_add),
        label: Text(context.tr('users_new_btn')),
      ),
      body: RefreshIndicator(
        onRefresh: _refresh,
        child: ResponsiveBody(
          padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
          children: [
            Row(
              children: [
                Expanded(
                  child: ExpressiveSearchField(
                    controller: _searchCtrl,
                    hintText: context.tr('users_search_hint'),
                    onChanged: (v) => setState(() => _search = v),
                  ),
                ),
                const SizedBox(width: 4),
                PopupMenuButton<String>(
                  tooltip: context.tr('common_more'),
                  icon: const Icon(Icons.more_vert),
                  onSelected: (v) => _handleMoreAction(v, globalUnlock),
                  itemBuilder: (ctx) => [
                    PopupMenuItem(
                      value: 'broadcast',
                      child: ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: const Icon(Icons.mail_outline, size: 20),
                        title: Text(ctx.tr('users_broadcast_mail')),
                      ),
                    ),
                    CheckedPopupMenuItem(
                      value: 'toggle_unlock',
                      checked: globalUnlock,
                      enabled: _config != null && !_busy,
                      child: Text(ctx.tr('users_global_unlock')),
                    ),
                    PopupMenuItem(
                      value: 'unlock_all',
                      enabled: !_busy,
                      child: ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: const Icon(Icons.lock_open, size: 20),
                        title: Text(ctx.tr('users_unlock_all_btn')),
                      ),
                    ),
                    const PopupMenuDivider(),
                    PopupMenuItem(
                      value: 'import',
                      child: ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: const Icon(Icons.upload_file, size: 20),
                        title: Text(ctx.tr('common_import')),
                      ),
                    ),
                    PopupMenuItem(
                      value: 'export_zip',
                      child: ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: const Icon(Icons.folder_zip_outlined, size: 20),
                        title: Text('${ctx.tr('common_export')} · ZIP'),
                      ),
                    ),
                    PopupMenuItem(
                      value: 'export_json',
                      child: ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: const Icon(Icons.ios_share, size: 20),
                        title: Text('${ctx.tr('common_export')} · JSON'),
                      ),
                    ),
                    PopupMenuItem(
                      value: 'export_sqlite',
                      child: ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: const Icon(Icons.storage_outlined, size: 20),
                        title: Text('${ctx.tr('common_export')} · SQLite'),
                      ),
                    ),
                    PopupMenuItem(
                      value: 'exports_list',
                      child: ListTile(
                        dense: true,
                        contentPadding: EdgeInsets.zero,
                        leading: const Icon(Icons.folder_outlined, size: 20),
                        title: Text(ctx.tr('users_exports_title')),
                      ),
                    ),
                  ],
                ),
              ],
            ),
            const SizedBox(height: 12),
            if (_loading)
              const Center(
                child: Padding(
                  padding: EdgeInsets.all(24),
                  child: CircularProgressIndicator(),
                ),
              )
            else if (kIsWeb) ...[
              SectionHeader(
                title: context.trFmt('users_web_accounts', {'n': _webUsers.length}),
                trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
              ),
              const SizedBox(height: 10),
              if (filteredWeb.isEmpty)
                EmptyStateBox(
                  message: context.tr('users_empty_web'),
                  icon: Icons.language,
                )
              else
                ExpressiveListGroup(
                  children: filteredWeb.map((w) => _buildWebUserItem(context, cs, w, usersById)).toList(),
                ),
              const SizedBox(height: 18),
              SectionHeader(
                title: context.trFmt('users_unbound_games', {'n': unboundGames.length}),
              ),
              const SizedBox(height: 10),
              if (unboundGames.isEmpty)
                EmptyStateBox(
                  message: context.tr('users_empty'),
                  icon: Icons.people_outline,
                )
              else
                ExpressiveListGroup(
                  children: unboundGames.map((u) => _buildGameUserItem(context, u)).toList(),
                ),
            ] else if (filtered.isEmpty)
              EmptyStateBox(
                message: context.tr('users_empty'),
                icon: Icons.people_outline,
              )
            else
              ExpressiveListGroup(
                children: filtered.map((u) => _buildGameUserItem(context, u)).toList(),
              ),
          ],
        ),
      ),
    );
  }

  Widget _buildGameUserItem(BuildContext context, Map<String, dynamic> u) {
    final cs = Theme.of(context).colorScheme;
    final uid = (u['user_id'] as num?)?.toInt() ?? 0;
    final name = (u['name'] ?? 'Actor').toString();
    final platform = (u['platform'] ?? 'Android').toString();
    final rank = (u['player_rank'] as num?)?.toInt() ?? 1;
    final rate = (u['player_rate'] as num?)?.toDouble() ?? 0.0;
    final boundWeb = (u['bound_web_username'] ?? '').toString();
    final lastLoginTs = (u['last_login_at'] as num?)?.toInt() ?? 0;
    final ban = (u['ban_level'] as num?)?.toInt() ?? 0;
    final warnedUntil = (u['warned_until'] as num?)?.toInt();
    String fmtTs(int ts) {
      if (ts <= 0) return '-';
      final dt = DateTime.fromMillisecondsSinceEpoch(ts * 1000).toLocal();
      String p2(int n) => n.toString().padLeft(2, '0');
      return '${dt.year}-${p2(dt.month)}-${p2(dt.day)} ${p2(dt.hour)}:${p2(dt.minute)}';
    }

    return InkWell(
      onTap: () async {
        await Navigator.of(context).push(
          MaterialPageRoute<void>(
            builder: (_) => UserDetailScreen(
              bridge: widget.bridge,
              userId: uid,
              initialName: name,
            ),
          ),
        );
        await _refresh();
      },
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
        child: Row(
          children: [
            u['main_character_master_id'] != null
                ? GameAssetImage.asset(
                    kind: 'character',
                    id: u['main_character_master_id'],
                    baseUrl: widget.bridge.baseUrl,
                    thumbWidth: 128,
                    width: 44,
                    height: 44,
                    borderRadius: 22,
                    caption: name,
                  )
                : CircleAvatar(
                    radius: 22,
                    child: Text(name.isNotEmpty ? name[0] : 'A'),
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
                        name,
                        style: Theme.of(context).textTheme.titleMedium?.copyWith(
                              fontWeight: FontWeight.w700,
                            ),
                      ),
                      if (boundWeb.isNotEmpty)
                        InlineBadge(
                          label: '@$boundWeb',
                          backgroundColor: cs.secondaryContainer,
                          foregroundColor: cs.onSecondaryContainer,
                        ),
                      if (ban > 0)
                        InlineBadge(
                          label: (ban == 1 || ban == 2) && warnedUntil != null && warnedUntil > 0
                              ? '${context.tr('ud_ban_$ban')} · ${context.trFmt('ud_ban_until_short', {'time': fmtTs(warnedUntil)})}'
                              : context.tr('ud_ban_$ban'),
                          backgroundColor: cs.errorContainer,
                          foregroundColor: cs.onErrorContainer,
                        ),
                    ],
                  ),
                  const SizedBox(height: 2),
                  Text(
                    'UID $uid · Lv.$rank · Rate ${rate.toStringAsFixed(2)} · $platform${lastLoginTs > 0 ? ' · ${fmtTs(lastLoginTs)}' : ''}',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.bodySmall?.copyWith(
                          color: cs.onSurfaceVariant,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                  ),
                ],
              ),
            ),
            const SizedBox(width: 6),
            Icon(Icons.chevron_right, size: 20, color: cs.onSurfaceVariant),
          ],
        ),
      ),
    );
  }

  Widget _buildWebUserItem(
    BuildContext context,
    ColorScheme cs,
    Map<String, dynamic> w,
    Map<int, Map<String, dynamic>> usersById,
  ) {
    final wid = (w['web_user_id'] as num?)?.toInt() ?? 0;
    final username = (w['username'] ?? '').toString();
    final displayName = (w['display_name'] ?? '').toString();
    final email = (w['email'] ?? '').toString().trim();
    final role = (w['role'] ?? 'player').toString();
    final isAdmin = role == 'admin';
    final disabled = w['disabled'] == true || w['disabled'] == 1;
    final bindings = (w['bindings'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    final firstBinding = bindings.isNotEmpty ? bindings.first : null;
    final gid = (firstBinding?['game_user_id'] as num?)?.toInt();
    final full = gid != null ? usersById[gid] : null;
    final gname = (full?['name'] ?? firstBinding?['name'] ?? '').toString();
    final rank = (full?['player_rank'] as num?)?.toInt();
    final ban = (full?['ban_level'] as num?)?.toInt() ?? 0;
    final warnedUntil = (full?['warned_until'] as num?)?.toInt();
    String fmtShortTs(int ts) {
      if (ts <= 0) return '-';
      final dt = DateTime.fromMillisecondsSinceEpoch(ts * 1000).toLocal();
      String p2(int n) => n.toString().padLeft(2, '0');
      return '${dt.year}-${p2(dt.month)}-${p2(dt.day)} ${p2(dt.hour)}:${p2(dt.minute)}';
    }
    final hasDev = _devApps.any((a) => (a['web_user_id'] as num?)?.toInt() == wid);
    final isSelf = _currentAdminWebUserId == wid;

    final sub = gid != null
        ? 'Web UID #$wid · ${gname.isNotEmpty ? gname : 'UID $gid'} (UID $gid${rank != null ? ' · Lv.$rank' : ''})'
        : 'Web UID #$wid · ${context.tr('users_no_bound_games')}';

    return InkWell(
      onTap: () async {
        await Navigator.of(context).push(
          MaterialPageRoute<void>(
            builder: (_) => gid != null
                ? UserDetailScreen(
                    bridge: widget.bridge,
                    userId: gid,
                    initialName: gname.isNotEmpty ? gname : 'UID $gid',
                    webUserId: wid,
                    currentAdminWebUserId: _currentAdminWebUserId,
                  )
                : _WebUserDetailPage(
                    bridge: widget.bridge,
                    webUserId: wid,
                    initialWebUser: w,
                    currentAdminWebUserId: _currentAdminWebUserId,
                    onExportGameUser: _exportAndShareUser,
                  ),
          ),
        );
        await _refresh();
      },
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
        child: Row(
          children: [
            full != null && full['main_character_master_id'] != null
                ? GameAssetImage.asset(
                    kind: 'character',
                    id: full['main_character_master_id'],
                    baseUrl: widget.bridge.baseUrl,
                    thumbWidth: 96,
                    width: 44,
                    height: 44,
                    borderRadius: 22,
                    caption: username,
                  )
                : CircleAvatar(
                    radius: 22,
                    child: Text(username.isNotEmpty ? username[0].toUpperCase() : 'W'),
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
                        displayName.isNotEmpty ? '$displayName (@$username)' : '@$username',
                        style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                      ),
                      if (isAdmin)
                        InlineBadge(
                          label: context.tr('users_role_admin'),
                          backgroundColor: cs.primaryContainer,
                          foregroundColor: cs.onPrimaryContainer,
                        ),
                      if (isSelf)
                        InlineBadge(
                          label: 'You',
                          backgroundColor: cs.secondaryContainer,
                          foregroundColor: cs.onSecondaryContainer,
                        ),
                      if (hasDev)
                        InlineBadge(
                          label: context.tr('dev_tab_title'),
                          backgroundColor: cs.tertiaryContainer,
                          foregroundColor: cs.onTertiaryContainer,
                        ),
                      if (disabled)
                        InlineBadge(
                          label: context.tr('users_web_disabled'),
                          backgroundColor: cs.errorContainer,
                          foregroundColor: cs.onErrorContainer,
                        ),
                      if (email.isNotEmpty)
                        InlineBadge(
                          icon: Icons.mail_outline,
                          label: email,
                          backgroundColor: cs.surfaceContainerHighest,
                          foregroundColor: cs.onSurfaceVariant,
                        ),
                      if (ban > 0)
                        InlineBadge(
                          label: (ban == 1 || ban == 2) && warnedUntil != null && warnedUntil > 0
                              ? '${context.tr('ud_ban_$ban')} · ${context.trFmt('ud_ban_until_short', {'time': fmtShortTs(warnedUntil)})}'
                              : context.tr('ud_ban_$ban'),
                          backgroundColor: cs.errorContainer,
                          foregroundColor: cs.onErrorContainer,
                        ),
                    ],
                  ),
                  const SizedBox(height: 2),
                  Text(
                    sub,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                  ),
                ],
              ),
            ),
            const SizedBox(width: 6),
            Icon(Icons.chevron_right, size: 20, color: cs.onSurfaceVariant),
          ],
        ),
      ),
    );
  }
}

class _WebUserDetailPage extends StatefulWidget {
  final SodBridge bridge;
  final int webUserId;
  final Map<String, dynamic> initialWebUser;
  final int? currentAdminWebUserId;
  final Future<void> Function(Map<String, dynamic> user, String format) onExportGameUser;

  const _WebUserDetailPage({
    required this.bridge,
    required this.webUserId,
    required this.initialWebUser,
    required this.currentAdminWebUserId,
    required this.onExportGameUser,
  });

  @override
  State<_WebUserDetailPage> createState() => _WebUserDetailPageState();
}

class _WebUserDetailPageState extends State<_WebUserDetailPage> {
  late Map<String, dynamic> _webUser;
  List<Map<String, dynamic>> _allWebUsers = [];
  Map<int, Map<String, dynamic>> _usersById = {};
  List<Map<String, dynamic>> _userApps = [];
  List<Map<String, dynamic>> _userKeys = [];
  List<Map<String, dynamic>> _userCharts = [];
  bool _loading = true;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _webUser = Map<String, dynamic>.from(widget.initialWebUser);
    _refresh();
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _refresh() async {
    setState(() => _loading = true);
    final webUsers = await widget.bridge.fetchWebUsers();
    final users = await widget.bridge.fetchUsers();
    final devApps = await widget.bridge.listDeveloperApplications();
    final devKeys = await widget.bridge.listDeveloperKeys();
    final charts = await widget.bridge.fetchCustomCharts(authorWebUserId: widget.webUserId);
    if (!mounted) return;
    final matched = webUsers.where((w) => (w['web_user_id'] as num?)?.toInt() == widget.webUserId).toList();
    final map = <int, Map<String, dynamic>>{};
    for (final u in users) {
      final uid = (u['user_id'] as num?)?.toInt();
      if (uid != null && uid > 0) map[uid] = u;
    }
    setState(() {
      _allWebUsers = webUsers;
      if (matched.isNotEmpty) _webUser = matched.first;
      _usersById = map;
      _userApps = devApps.where((a) => (a['web_user_id'] as num?)?.toInt() == widget.webUserId).toList();
      _userKeys = devKeys.where((k) => (k['web_user_id'] as num?)?.toInt() == widget.webUserId).toList();
      _userCharts = charts;
      _loading = false;
    });
  }

  Future<void> _resetPasswordDialog(String username) async {
    final ctrl = TextEditingController();
    final newPass = await showDialog<String>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(ctx.trFmt('users_reset_pw_title', {'name': username})),
        content: TextField(
          controller: ctrl,
          obscureText: true,
          decoration: InputDecoration(labelText: ctx.tr('users_new_pw')),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.of(ctx).pop(), child: Text(ctx.tr('common_cancel'))),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(ctrl.text.trim()),
            child: Text(ctx.tr('common_confirm')),
          ),
        ],
      ),
    );
    ctrl.dispose();
    if (newPass == null || newPass.isEmpty) return;
    setState(() => _busy = true);
    final res = await widget.bridge.resetWebUserPassword(widget.webUserId, newPass);
    if (!mounted) return;
    setState(() => _busy = false);
    _snack(res?['ok'] == true ? context.tr('users_pw_reset_done') : context.tr('common_op_failed'));
  }

  Future<void> _setWebEmailDialog(String username, String currentEmail) async {
    final updatedMsg = context.tr('users_email_updated');
    final clearedMsg = context.tr('users_email_cleared');
    final failMsg = context.tr('common_op_failed');
    final ctrl = TextEditingController(text: currentEmail);
    final nextEmail = await showResponsiveSheet<String>(
      context: context,
      title: context.trFmt('users_set_email_title', {'name': username}),
      builder: (ctx) => TextField(
        controller: ctrl,
        keyboardType: TextInputType.emailAddress,
        decoration: InputDecoration(
          labelText: ctx.tr('portal_email'),
          helperText: ctx.tr('users_email_hint_empty'),
        ),
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(context.tr('common_cancel'))),
        FilledButton(
          onPressed: () => Navigator.of(context).pop(ctrl.text.trim()),
          child: Text(context.tr('common_confirm')),
        ),
      ],
    );
    ctrl.dispose();
    if (nextEmail == null) return;
    setState(() => _busy = true);
    final res = await widget.bridge.setWebUserEmail(widget.webUserId, nextEmail);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res?['ok'] == true) {
      _snack(nextEmail.isEmpty ? clearedMsg : updatedMsg);
      await _refresh();
    } else {
      _snack((res?['error'] ?? failMsg).toString());
    }
  }

  Future<void> _openApproveDevDialog(Map<String, dynamic> app) async {
    final id = (app['id'] as num?)?.toInt() ?? 0;
    final name = (app['app_name'] ?? 'App #$id').toString();
    final scopesCtrl = TextEditingController(text: (app['requested_scopes'] ?? 'profile,scores,box').toString());
    final rateCtrl = TextEditingController(text: '${app['rate_limit_per_min'] ?? 60}');
    final noteCtrl = TextEditingController();
    final ok = await showResponsiveSheet<bool>(
      context: context,
      title: context.trFmt('dev_admin_approve_title', {'name': name}),
      builder: (ctx) => Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          TextField(controller: scopesCtrl, decoration: InputDecoration(labelText: ctx.tr('dev_admin_scopes'))),
          const SizedBox(height: 10),
          TextField(controller: rateCtrl, keyboardType: TextInputType.number, decoration: InputDecoration(labelText: ctx.tr('dev_admin_rate'))),
          const SizedBox(height: 10),
          TextField(controller: noteCtrl, decoration: InputDecoration(labelText: ctx.tr('dev_admin_note'))),
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(false), child: Text(context.tr('common_cancel'))),
        FilledButton(onPressed: () => Navigator.of(context).pop(true), child: Text(context.tr('content_approve'))),
      ],
    );
    final scopes = scopesCtrl.text.trim();
    final rate = int.tryParse(rateCtrl.text.trim()) ?? 60;
    final note = noteCtrl.text.trim();
    scopesCtrl.dispose();
    rateCtrl.dispose();
    noteCtrl.dispose();
    if (ok != true) return;
    setState(() => _busy = true);
    final res = await widget.bridge.reviewDeveloperApplication(
      id,
      'approve',
      scopes: scopes,
      rateLimitPerMin: rate,
      reviewNote: note,
    );
    if (!mounted) return;
    setState(() => _busy = false);
    _snack(res?['ok'] == true ? context.tr('content_approved') : context.tr('common_op_failed'));
    await _refresh();
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final wid = widget.webUserId;
    final username = (_webUser['username'] ?? '').toString();
    final displayName = (_webUser['display_name'] ?? '').toString();
    final email = (_webUser['email'] ?? '').toString().trim();
    final role = (_webUser['role'] ?? 'player').toString();
    final isAdmin = role == 'admin';
    final disabled = _webUser['disabled'] == true || _webUser['disabled'] == 1;
    final bindings = (_webUser['bindings'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();

    final isSelf = widget.currentAdminWebUserId == wid;
    final activeAdmins = _allWebUsers.where((w) {
      final r = (w['role'] ?? 'player').toString();
      final dis = w['disabled'] == true || w['disabled'] == 1;
      return r == 'admin' && !dis;
    }).length;
    final isLastAdmin = isAdmin && !disabled && activeAdmins <= 1;
    final canToggleRole = !_busy && !(isAdmin && (isSelf || isLastAdmin));
    final canToggleDisable = !_busy && !(!disabled && (isSelf || isLastAdmin));
    final showProtectedHint = isAdmin && (isSelf || isLastAdmin);

    return Scaffold(
      appBar: AppBar(
        title: Text(displayName.isNotEmpty ? '$displayName (@$username)' : '@$username'),
        actions: [
          IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
        ],
      ),
      body: _loading
          ? const Center(child: CircularProgressIndicator())
          : RefreshIndicator(
              onRefresh: _refresh,
              child: ResponsiveBody(
                children: [
                  ExpressiveHeroCard(
                    color: cs.primaryContainer.withValues(alpha: 0.28),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            CircleAvatar(
                              radius: 24,
                              child: Text(username.isNotEmpty ? username[0].toUpperCase() : 'W'),
                            ),
                            const SizedBox(width: 12),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Wrap(
                                    spacing: 8,
                                    runSpacing: 4,
                                    crossAxisAlignment: WrapCrossAlignment.center,
                                    children: [
                                      Text(
                                        displayName.isNotEmpty ? '$displayName (@$username)' : '@$username',
                                        style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                                      ),
                                      InlineBadge(
                                        label: isAdmin ? context.tr('users_role_admin') : context.tr('users_role_player'),
                                        backgroundColor: isAdmin ? cs.primaryContainer : cs.surfaceContainerHighest,
                                        foregroundColor: isAdmin ? cs.onPrimaryContainer : cs.onSurfaceVariant,
                                      ),
                                      if (isSelf)
                                        InlineBadge(
                                          label: 'You',
                                          backgroundColor: cs.secondaryContainer,
                                          foregroundColor: cs.onSecondaryContainer,
                                        ),
                                      if (disabled)
                                        InlineBadge(
                                          label: context.tr('users_web_disabled'),
                                          backgroundColor: cs.errorContainer,
                                          foregroundColor: cs.onErrorContainer,
                                        ),
                                      if (email.isNotEmpty)
                                        InlineBadge(
                                          icon: Icons.mail_outline,
                                          label: email,
                                          backgroundColor: cs.surfaceContainerHighest,
                                          foregroundColor: cs.onSurfaceVariant,
                                        ),
                                    ],
                                  ),
                                  const SizedBox(height: 2),
                                  Text(
                                    'Web UID #$wid',
                                    style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 14),
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          children: [
                            OutlinedButton.icon(
                              onPressed: canToggleRole
                                  ? () async {
                                      final targetRole = isAdmin ? 'player' : 'admin';
                                      final roleLabel = isAdmin
                                          ? context.tr('users_role_player')
                                          : context.tr('users_role_admin');
                                      final okMsg = context.trFmt('users_role_updated', {'role': roleLabel});
                                      final failMsg = context.tr('common_op_failed');
                                      setState(() => _busy = true);
                                      final res = await widget.bridge.setWebUserRole(wid, targetRole);
                                      if (!mounted) return;
                                      setState(() => _busy = false);
                                      if (res?['ok'] == true) {
                                        _snack(okMsg);
                                        await _refresh();
                                      } else {
                                        _snack((res?['error'] ?? failMsg).toString());
                                      }
                                    }
                                  : null,
                              icon: Icon(
                                isAdmin ? Icons.person_outline : Icons.admin_panel_settings_outlined,
                                size: 16,
                              ),
                              label: Text(isAdmin ? context.tr('users_set_player') : context.tr('users_set_admin')),
                            ),
                            OutlinedButton(
                              onPressed: _busy ? null : () => _resetPasswordDialog(username),
                              child: Text(context.tr('users_reset_pw')),
                            ),
                            OutlinedButton.icon(
                              onPressed: _busy ? null : () => _setWebEmailDialog(username, email),
                              icon: const Icon(Icons.mail_outline, size: 16),
                              label: Text(context.tr('users_set_email')),
                            ),
                            FilledButton.tonal(
                              onPressed: canToggleDisable
                                  ? () async {
                                      final msg = disabled ? context.tr('users_enable') : context.tr('users_disable');
                                      final failMsg = context.tr('common_op_failed');
                                      setState(() => _busy = true);
                                      final res = await widget.bridge.toggleDisableWebUser(wid, disabled: !disabled);
                                      if (!mounted) return;
                                      setState(() => _busy = false);
                                      if (res?['ok'] == true) {
                                        _snack(msg);
                                        await _refresh();
                                      } else {
                                        _snack((res?['error'] ?? failMsg).toString());
                                      }
                                    }
                                  : null,
                              child: Text(disabled ? context.tr('users_enable') : context.tr('users_disable')),
                            ),
                          ],
                        ),
                        if (showProtectedHint) ...[
                          const SizedBox(height: 10),
                          Text(
                            context.tr('users_admin_protected'),
                            style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                          ),
                        ],
                      ],
                    ),
                  ),
                  const SizedBox(height: 16),
                  SectionHeader(title: context.tr('portal_bound_single_title')),
                  const SizedBox(height: 10),
                  if (bindings.isEmpty)
                    EmptyStateBox(
                      message: context.tr('users_no_bound_games'),
                      icon: Icons.sports_esports_outlined,
                    )
                  else
                    ExpressiveListGroup(
                      children: bindings.map((b) {
                        final gid = (b['game_user_id'] as num?)?.toInt() ?? 0;
                        final full = _usersById[gid];
                        final gname = (full?['name'] ?? b['name'] ?? 'UID $gid').toString();
                        final rank = (full?['player_rank'] as num?)?.toInt() ?? 1;
                        final rate = (full?['player_rate'] as num?)?.toDouble() ?? 0.0;
                        final jewel = ((full?['free_jewel'] as num?)?.toInt() ?? 0) +
                            ((full?['paid_jewel'] as num?)?.toInt() ?? 0);
                        final coin = (full?['coin'] as num?)?.toInt() ?? 0;

                        return Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            InkWell(
                              onTap: () async {
                                await Navigator.of(context).push(
                                  MaterialPageRoute<void>(
                                    builder: (_) => UserDetailScreen(
                                      bridge: widget.bridge,
                                      userId: gid,
                                      initialName: gname,
                                    ),
                                  ),
                                );
                                await _refresh();
                              },
                              child: Padding(
                                padding: const EdgeInsets.fromLTRB(16, 14, 16, 10),
                                child: Row(
                                  children: [
                                    full != null && full['main_character_master_id'] != null
                                        ? GameAssetImage.asset(
                                            kind: 'character',
                                            id: full['main_character_master_id'],
                                            baseUrl: widget.bridge.baseUrl,
                                            thumbWidth: 96,
                                            width: 44,
                                            height: 44,
                                            borderRadius: 22,
                                            caption: gname,
                                          )
                                        : CircleAvatar(
                                            radius: 22,
                                            child: Text(gname.isNotEmpty ? gname[0] : 'A'),
                                          ),
                                    const SizedBox(width: 12),
                                    Expanded(
                                      child: Column(
                                        crossAxisAlignment: CrossAxisAlignment.start,
                                        children: [
                                          Text(
                                            '$gname · UID $gid',
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                            style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                                          ),
                                          const SizedBox(height: 2),
                                          Text(
                                            'Lv.$rank · Rate ${rate.toStringAsFixed(2)} · ${context.tr('thing_type_13')} $jewel · ${context.tr('ud_coin')} $coin',
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                            style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                          ),
                                        ],
                                      ),
                                    ),
                                    Icon(Icons.chevron_right, size: 20, color: cs.onSurfaceVariant),
                                  ],
                                ),
                              ),
                            ),
                            Padding(
                              padding: const EdgeInsets.fromLTRB(16, 0, 16, 14),
                              child: Wrap(
                                spacing: 8,
                                runSpacing: 6,
                                children: [
                                  FilledButton.tonalIcon(
                                    onPressed: () async {
                                      final doneMsg = context.tr('common_done');
                                      final ok = await showMailGiftDialog(
                                        context: context,
                                        bridge: widget.bridge,
                                        targetUserId: gid,
                                        targetName: gname,
                                      );
                                      if (!context.mounted) return;
                                      if (ok) {
                                        _snack(doneMsg);
                                        await _refresh();
                                      }
                                    },
                                    icon: const Icon(Icons.mail_outline, size: 16),
                                    label: Text(context.tr('users_send_gift')),
                                  ),
                                  OutlinedButton(
                                    onPressed: () async {
                                      final failMsg = context.tr('common_failed');
                                      final res = await widget.bridge.unlockAllMusicForUser(gid);
                                      if (!context.mounted) return;
                                      if (res?['ok'] == true) {
                                        final rep = (res!['report'] as Map<String, dynamic>?) ?? {};
                                        _snack(context.trFmt('users_added_songs', {'n': rep['added'] ?? 0}));
                                        await _refresh();
                                      } else {
                                        _snack(failMsg);
                                      }
                                    },
                                    child: Text(context.tr('users_unlock_all_btn')),
                                  ),
                                  PopupMenuButton<String>(
                                    onSelected: (fmt) => widget.onExportGameUser(full ?? {'user_id': gid}, fmt),
                                    itemBuilder: (_) => const [
                                      PopupMenuItem(value: 'json', child: Text('JSON')),
                                      PopupMenuItem(value: 'zip', child: Text('ZIP')),
                                    ],
                                    child: IgnorePointer(
                                      child: OutlinedButton(
                                        onPressed: () {},
                                        child: Text(context.tr('common_export')),
                                      ),
                                    ),
                                  ),
                                  OutlinedButton(
                                    style: OutlinedButton.styleFrom(
                                      foregroundColor: cs.error,
                                      side: BorderSide(color: cs.error.withValues(alpha: 0.4)),
                                    ),
                                    onPressed: () async {
                                      final unboundMsg = context.trFmt('users_unbound', {'gid': gid});
                                      final failMsg = context.tr('users_unbind_failed');
                                      final ok = await widget.bridge.unbindWebUserGameAccount(wid, gid);
                                      if (!context.mounted) return;
                                      if (ok) {
                                        _snack(unboundMsg);
                                        await _refresh();
                                      } else {
                                        _snack(failMsg);
                                      }
                                    },
                                    child: Text(context.tr('portal_unbind_tip')),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        );
                      }).toList(),
                    ),
                  if (_userApps.isNotEmpty || _userKeys.any((k) => k['enabled'] == true || k['enabled'] == 1)) ...[
                    const SizedBox(height: 18),
                    SectionHeader(title: context.tr('dev_tab_title')),
                    const SizedBox(height: 10),
                    ExpressiveListGroup(
                      children: [
                        for (final app in _userApps)
                          Builder(
                            builder: (ctx) {
                              final id = (app['id'] as num?)?.toInt() ?? 0;
                              final name = (app['app_name'] ?? 'App #$id').toString();
                              final status = (app['status'] ?? 'pending').toString();
                              final rate = (app['rate_limit_per_min'] as num?)?.toInt() ?? 60;
                              return Padding(
                                padding: const EdgeInsets.all(14),
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    Row(
                                      children: [
                                        Expanded(
                                          child: Text(
                                            '$name (#$id)',
                                            style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                                          ),
                                        ),
                                        const SizedBox(width: 8),
                                        InlineBadge(
                                          label: status,
                                          backgroundColor: status == 'approved'
                                              ? cs.primaryContainer
                                              : (status == 'rejected' ? cs.errorContainer : cs.surfaceContainerHighest),
                                          foregroundColor: status == 'approved'
                                              ? cs.onPrimaryContainer
                                              : (status == 'rejected' ? cs.onErrorContainer : cs.onSurfaceVariant),
                                        ),
                                      ],
                                    ),
                                    const SizedBox(height: 4),
                                    Text(
                                      '${app['requested_scopes'] ?? ''} · ${context.trFmt('dev_rate_limit', {'n': rate})}'
                                      '${(app['description'] ?? '').toString().isNotEmpty ? ' · ${app['description']}' : ''}',
                                      style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                    ),
                                    const SizedBox(height: 10),
                                    Wrap(
                                      spacing: 8,
                                      runSpacing: 6,
                                      children: [
                                        if (status == 'pending' || status == 'rejected')
                                          FilledButton.tonal(
                                            onPressed: () => _openApproveDevDialog(app),
                                            child: Text(context.tr('content_approve')),
                                          ),
                                        if (status == 'pending')
                                          OutlinedButton(
                                            onPressed: () async {
                                              final rejectedMsg = context.tr('content_rejected');
                                              final failMsg = context.tr('common_op_failed');
                                              final res = await widget.bridge.reviewDeveloperApplication(id, 'reject');
                                              if (!mounted) return;
                                              _snack(res?['ok'] == true ? rejectedMsg : failMsg);
                                              await _refresh();
                                            },
                                            child: Text(context.tr('content_reject')),
                                          ),
                                        if (status == 'approved')
                                          OutlinedButton(
                                            style: OutlinedButton.styleFrom(
                                              foregroundColor: cs.error,
                                              side: BorderSide(color: cs.error.withValues(alpha: 0.4)),
                                            ),
                                            onPressed: () async {
                                              final revokedMsg = context.tr('dev_revoked');
                                              final failMsg = context.tr('common_op_failed');
                                              final res = await widget.bridge.reviewDeveloperApplication(id, 'revoke');
                                              if (!mounted) return;
                                              _snack(res?['ok'] == true ? revokedMsg : failMsg);
                                              await _refresh();
                                            },
                                            child: Text(context.tr('dev_revoke')),
                                          ),
                                      ],
                                    ),
                                  ],
                                ),
                              );
                            },
                          ),
                        for (final k in _userKeys.where((k) => k['enabled'] == true || k['enabled'] == 1))
                          Builder(
                            builder: (ctx) {
                              final kid = (k['key_id'] as num?)?.toInt() ?? 0;
                              return Padding(
                                padding: const EdgeInsets.all(14),
                                child: Row(
                                  children: [
                                    Expanded(
                                      child: Column(
                                        crossAxisAlignment: CrossAxisAlignment.start,
                                        children: [
                                          Text(
                                            '${k['name'] ?? 'Key #$kid'} (${k['key_prefix'] ?? ''}...)',
                                            style: Theme.of(context).textTheme.bodyMedium?.copyWith(fontWeight: FontWeight.w600),
                                          ),
                                          Text(
                                            'App #${k['app_id']} · ${k['scopes'] ?? ''} · req=${k['request_count'] ?? 0}',
                                            style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                          ),
                                        ],
                                      ),
                                    ),
                                    const SizedBox(width: 8),
                                    OutlinedButton(
                                      style: OutlinedButton.styleFrom(
                                        foregroundColor: cs.error,
                                        side: BorderSide(color: cs.error.withValues(alpha: 0.4)),
                                      ),
                                      onPressed: () async {
                                        final revokedMsg = context.tr('dev_revoked');
                                        final failMsg = context.tr('common_op_failed');
                                        final ok = await widget.bridge.revokeDeveloperKeyAdmin(kid);
                                        if (!mounted) return;
                                        _snack(ok ? revokedMsg : failMsg);
                                        await _refresh();
                                      },
                                      child: Text(context.tr('dev_revoke')),
                                    ),
                                  ],
                                ),
                              );
                            },
                          ),
                      ],
                    ),
                  ],
                  if (_userCharts.isNotEmpty) ...[
                    const SizedBox(height: 18),
                    Builder(builder: (context) {
                      final grouped = <int, List<Map<String, dynamic>>>{};
                      final order = <int>[];
                      for (final c in _userCharts) {
                        final mid = (c['music_id'] as num?)?.toInt() ?? 0;
                        if (!grouped.containsKey(mid)) {
                          grouped[mid] = [];
                          order.add(mid);
                        }
                        grouped[mid]!.add(c);
                      }
                      final songGroups = [
                        for (final mid in order)
                          grouped[mid]!
                            ..sort((a, b) =>
                                ((a['difficulty'] as num?)?.toInt() ?? 0)
                                    .compareTo((b['difficulty'] as num?)?.toInt() ?? 0)),
                      ];
                      return Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          SectionHeader(
                            title: context.trFmt('chart_submitted_songs', {'n': songGroups.length}),
                          ),
                          const SizedBox(height: 10),
                          ExpressiveListGroup(
                            children: songGroups.map((chartsInSong) {
                              final first = chartsInSong.first;
                              final mid = (first['music_id'] as num?)?.toInt() ?? 0;
                              final title = (first['title'] ?? 'Song #$mid').toString();
                              final composer = (first['composer'] ?? '').toString();
                              return Padding(
                                padding: const EdgeInsets.all(14),
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    Row(
                                      children: [
                                        GameAssetImage.asset(
                                          kind: 'jacket',
                                          id: mid,
                                          baseUrl: widget.bridge.baseUrl,
                                          thumbWidth: 160,
                                          width: 48,
                                          height: 48,
                                          borderRadius: 10,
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
                                                style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                                              ),
                                              if (composer.isNotEmpty)
                                                Text(
                                                  composer,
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
                                      children: chartsInSong.map((c) {
                                        final cid = (c['id'] as num?)?.toInt() ?? 0;
                                        final diff = (c['difficulty'] as num?)?.toInt() ?? 4;
                                        final status = (c['approval_status'] ?? 'approved').toString();
                                        return InputChip(
                                          label: Text('D$diff Lv.${c['level'] ?? '?'} ($status)'),
                                          onDeleted: () async {
                                            await widget.bridge.deleteCustomChart(cid);
                                            await _refresh();
                                          },
                                        );
                                      }).toList(),
                                    ),
                                  ],
                                ),
                              );
                            }).toList(),
                          ),
                        ],
                      );
                    }),
                  ],
                ],
              ),
            ),
    );
  }
}

class _CreateUserPage extends StatefulWidget {
  const _CreateUserPage();

  @override
  State<_CreateUserPage> createState() => _CreateUserPageState();
}

class _CreateUserPageState extends State<_CreateUserPage> {
  final _ctrl = TextEditingController(text: 'Sirius');

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: Text(context.tr('users_create_title'))),
      body: ResponsiveBody(
        maxWidth: 520,
        children: [
          TextField(
            controller: _ctrl,
            decoration: InputDecoration(labelText: context.tr('ud_name')),
          ),
          const SizedBox(height: 20),
          SizedBox(
            width: double.infinity,
            child: FilledButton(
              onPressed: () => Navigator.of(context).pop(_ctrl.text.trim()),
              child: Text(context.tr('common_create')),
            ),
          ),
        ],
      ),
    );
  }
}

class _ImportJsonPage extends StatefulWidget {
  final SodBridge bridge;
  const _ImportJsonPage({required this.bridge});

  @override
  State<_ImportJsonPage> createState() => _ImportJsonPageState();
}

class _ImportJsonPageState extends State<_ImportJsonPage> {
  final _ctrl = TextEditingController();

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  bool _isSqliteBytes(Uint8List bytes) {
    const hdr = 'SQLite format 3\x00';
    if (bytes.length < hdr.length) return false;
    for (int i = 0; i < hdr.length; i++) {
      if (bytes[i] != hdr.codeUnitAt(i)) return false;
    }
    return true;
  }

  Future<void> _pickFile() async {
    final picked = await widget.bridge.pickSystemFile();
    if (picked == null || !mounted) return;
    if (_isSqliteBytes(picked.bytes) || picked.name.toLowerCase().endsWith('.db')) {
      Navigator.of(context).pop((jsonRaw: null, sqliteFile: picked));
      return;
    }
    try {
      _ctrl.text = const Utf8Decoder(allowMalformed: true).convert(picked.bytes);
    } catch (_) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(context.tr('users_cannot_read_text'))));
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: Text(context.tr('users_import_backup'))),
      body: ResponsiveBody(
        children: [
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              OutlinedButton.icon(
                onPressed: _pickFile,
                icon: const Icon(Icons.folder_open, size: 18),
                label: Text(context.tr('common_file')),
              ),
              OutlinedButton.icon(
                onPressed: () async {
                  final data = await Clipboard.getData('text/plain');
                  if (data?.text != null) {
                    _ctrl.text = data!.text!;
                  }
                },
                icon: const Icon(Icons.paste, size: 18),
                label: Text(context.tr('common_paste')),
              ),
            ],
          ),
          const SizedBox(height: 12),
          TextField(
            controller: _ctrl,
            maxLines: 16,
            style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            decoration: InputDecoration(hintText: context.tr('users_import_hint')),
          ),
        ],
      ),
      bottomNavigationBar: SafeArea(
        child: Align(
          alignment: Alignment.bottomCenter,
          heightFactor: 1,
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 880),
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 8, 16, 12),
              child: SizedBox(
                width: double.infinity,
                child: FilledButton(
                  onPressed: () => Navigator.of(context).pop((
                    jsonRaw: _ctrl.text.trim(),
                    sqliteFile: null,
                  )),
                  child: Text(context.tr('common_import')),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _ExportsPage extends StatefulWidget {
  final SodBridge bridge;
  const _ExportsPage({required this.bridge});

  @override
  State<_ExportsPage> createState() => _ExportsPageState();
}

class _ExportsPageState extends State<_ExportsPage> {
  List<Map<String, dynamic>> _files = [];
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() => _loading = true);
    final files = await widget.bridge.listExports();
    if (!mounted) return;
    setState(() {
      _files = files;
      _loading = false;
    });
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(
        title: Text(context.tr('users_exports_title')),
        actions: [
          IconButton(onPressed: _load, icon: const Icon(Icons.refresh)),
        ],
      ),
      body: _loading
          ? const Center(child: CircularProgressIndicator())
          : ResponsiveBody(
              children: [
                if (_files.isEmpty)
                  EmptyStateBox(
                    message: context.tr('common_no_files'),
                    icon: Icons.folder_open_outlined,
                  )
                else
                  ExpressiveListGroup(
                    children: _files.map((f) {
                      final name = (f['filename'] ?? '').toString();
                      final path = (f['path'] ?? '').toString();
                      final size = (f['size_bytes'] as num?)?.toInt() ?? 0;
                      final mime = name.endsWith('.json')
                          ? 'application/json'
                          : name.endsWith('.zip')
                              ? 'application/zip'
                              : 'application/octet-stream';
                      return Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              name,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600),
                            ),
                            const SizedBox(height: 2),
                            Text(
                              '${(size / 1024).toStringAsFixed(1)} KB',
                              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                                    color: cs.onSurfaceVariant,
                                    fontFeatures: const [FontFeature.tabularFigures()],
                                  ),
                            ),
                            const SizedBox(height: 8),
                            Wrap(
                              spacing: 8,
                              runSpacing: 6,
                              children: [
                                OutlinedButton.icon(
                                  onPressed: () async {
                                    final ok = await copyTextToClipboard(
                                      widget.bridge.exportDownloadUrl(name),
                                    );
                                    if (!context.mounted) return;
                                    ScaffoldMessenger.of(context).showSnackBar(
                                      SnackBar(content: Text(context.tr(ok ? 'common_copied' : 'common_op_failed'))),
                                    );
                                  },
                                  icon: const Icon(Icons.link, size: 16),
                                  label: Text(context.tr('users_copy_link')),
                                ),
                                if (!kIsWeb)
                                  FilledButton.tonalIcon(
                                    onPressed: () => widget.bridge.shareFile(path, mimeType: mime),
                                    icon: const Icon(Icons.ios_share, size: 16),
                                    label: Text(context.tr('common_share')),
                                  ),
                                if (kIsWeb)
                                  FilledButton.tonalIcon(
                                    onPressed: () => widget.bridge.openDownloadUrl(
                                      widget.bridge.exportDownloadUrl(name),
                                    ),
                                    icon: const Icon(Icons.download, size: 16),
                                    label: Text(context.tr('common_download')),
                                  ),
                                IconButton.outlined(
                                  tooltip: context.tr('common_delete'),
                                  icon: const Icon(Icons.delete_outline, size: 18),
                                  onPressed: () async {
                                    await widget.bridge.deleteExport(name);
                                    await _load();
                                  },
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
