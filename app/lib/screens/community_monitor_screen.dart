import 'dart:convert';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/sod_bridge.dart';
import '../ui/app_widgets.dart';

class CommunityMonitorScreen extends StatefulWidget {
  final SodBridge bridge;
  const CommunityMonitorScreen({super.key, required this.bridge});

  @override
  State<CommunityMonitorScreen> createState() => _CommunityMonitorScreenState();
}

class _CommunityMonitorScreenState extends State<CommunityMonitorScreen> {
  List<Map<String, dynamic>> _rooms = [];
  List<Map<String, dynamic>> _circles = [];
  List<String> _tables = [];
  List<Map<String, dynamic>> _patches = [];
  String? _selectedTable;
  List<Map<String, dynamic>> _tableRows = [];
  final _tableSearchCtrl = TextEditingController();
  final _leagueSeasonCtrl = TextEditingController(text: '1');
  bool _loading = true;
  bool _loadingTable = false;

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  @override
  void dispose() {
    _tableSearchCtrl.dispose();
    _leagueSeasonCtrl.dispose();
    super.dispose();
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _refresh() async {
    setState(() => _loading = true);
    final rooms = await widget.bridge.fetchRealtimeRooms();
    final circles = await widget.bridge.fetchCircles();
    final tables = await widget.bridge.fetchMasterDataTables();
    final patches = await widget.bridge.fetchMasterDataPatches();
    if (!mounted) return;
    setState(() {
      _rooms = rooms;
      _circles = circles;
      _tables = tables;
      _patches = patches;
      if (_selectedTable == null && tables.isNotEmpty) {
        _selectedTable = tables.contains('MusicMaster') ? 'MusicMaster' : tables.first;
      }
      _loading = false;
    });
    if (_selectedTable != null && _tableRows.isEmpty) {
      await _loadTable();
    }
  }

  Future<void> _loadTable() async {
    final table = _selectedTable;
    if (table == null) return;
    setState(() => _loadingTable = true);
    final rows = await widget.bridge.fetchMasterDataTable(
      table,
      query: _tableSearchCtrl.text.trim(),
      limit: 50,
    );
    if (!mounted) return;
    setState(() {
      _tableRows = rows;
      _loadingTable = false;
    });
  }

  Future<void> _openCircleChats(Map<String, dynamic> circle) async {
    final cid = (circle['circle_id'] ?? circle['id'] as num?)?.toInt() ?? 0;
    final name = (circle['name'] ?? 'Circle #$cid').toString();
    await Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => _CircleChatsPage(
          bridge: widget.bridge,
          circleId: cid,
          circleName: name,
        ),
      ),
    );
  }

  Future<void> _openPatchEditor(String tableName, Map<String, dynamic> row) async {
    final rowId = (row['Id'] ?? row['id'] as num?)?.toInt() ?? 0;
    final initialText = const JsonEncoder.withIndent('  ').convert(row);
    final isMobile = MediaQuery.sizeOf(context).width < kMobileBreakpoint;
    String? raw;
    if (isMobile) {
      raw = await Navigator.of(context).push<String>(
        MaterialPageRoute(
          builder: (_) => _PatchEditorPage(
            title: context.trFmt('comm_patch_title', {'table': tableName, 'id': rowId}),
            initialText: initialText,
          ),
        ),
      );
    } else {
      final ctrl = TextEditingController(text: initialText);
      final saved = await showDialog<bool>(
        context: context,
        builder: (ctx) => AlertDialog(
          title: Text(ctx.trFmt('comm_patch_title', {'table': tableName, 'id': rowId})),
          content: SizedBox(
            width: 520,
            height: 360,
            child: TextField(
              controller: ctrl,
              maxLines: null,
              expands: true,
              textAlignVertical: TextAlignVertical.top,
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
          ),
          actions: [
            TextButton(onPressed: () => Navigator.of(ctx).pop(false), child: Text(ctx.tr('common_cancel'))),
            FilledButton(onPressed: () => Navigator.of(ctx).pop(true), child: Text(ctx.tr('comm_patch_save'))),
          ],
        ),
      );
      if (saved == true) {
        raw = ctrl.text;
      }
      ctrl.dispose();
    }
    if (raw == null) return;
    try {
      final parsed = jsonDecode(raw) as Map<String, dynamic>;
      final res = await widget.bridge.saveMasterDataPatch(
        tableName: tableName,
        rowId: rowId,
        patch: parsed,
      );
      if (!mounted) return;
      _snack(res?['ok'] == true ? context.tr('comm_patch_applied') : context.tr('common_save_failed'));
      await _refresh();
      await _loadTable();
    } catch (e) {
      if (!mounted) return;
      _snack(context.trFmt('ud_json_err', {'err': e}));
    }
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
                Tab(text: context.tr('comm_tab_rooms')),
                Tab(text: context.tr('comm_tab_circles')),
                Tab(text: context.tr('comm_tab_league')),
                Tab(text: context.tr('comm_tab_master')),
              ],
            ),
          ),
          Expanded(
            child: _loading
                ? const Center(child: CircularProgressIndicator())
                : TabBarView(
                    children: [
                      _buildRoomsTab(),
                      _buildCirclesTab(),
                      _buildLeagueTab(),
                      _buildMasterDataTab(),
                    ],
                  ),
          ),
        ],
      ),
    );
  }

  Widget _buildRoomsTab() {
    final cs = Theme.of(context).colorScheme;
    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        children: [
          SectionHeader(
            title: context.trFmt('comm_active_rooms', {'n': _rooms.length}),
            trailing: IconButton(onPressed: _refresh, icon: const Icon(Icons.refresh)),
          ),
          const SizedBox(height: 10),
          if (_rooms.isEmpty)
            EmptyStateBox(message: context.tr('comm_no_rooms'), icon: Icons.meeting_room_outlined)
          else
            ExpressiveListGroup(
              children: _rooms.map((r) {
                final hallId = (r['hall_id'] as num?)?.toInt() ?? 0;
                final keyCode = (r['key_code'] ?? '').toString();
                final host = (r['host_name'] ?? '').toString();
                final cnt = r['member_count'] ?? 0;
                final max = r['max_members'] ?? 4;
                final status = (r['status'] ?? '').toString();
                return Padding(
                  padding: const EdgeInsets.all(14),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: Text(
                              context.trFmt('comm_room_tile', {'id': hallId, 'code': keyCode, 'host': host}),
                              style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                            ),
                          ),
                          if (status.isNotEmpty) ...[
                            const SizedBox(width: 8),
                            InlineBadge(label: status),
                          ],
                        ],
                      ),
                      const SizedBox(height: 4),
                      Text(
                        context.trFmt('comm_room_sub', {
                          'cnt': cnt,
                          'max': max,
                          'mid': r['selected_music_id'] ?? 0,
                          'st': status,
                        }),
                        style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                      ),
                      const SizedBox(height: 10),
                      Wrap(
                        spacing: 8,
                        runSpacing: 6,
                        children: [
                          FilledButton.tonal(
                            onPressed: () async {
                              final ok = await widget.bridge.closeRealtimeRoom(hallId);
                              if (!mounted) return;
                              _snack(ok ? context.trFmt('comm_disbanded', {'id': hallId}) : context.tr('common_op_failed'));
                              await _refresh();
                            },
                            child: Text(context.tr('comm_disband')),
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
            EmptyStateBox(message: context.tr('comm_no_circles'), icon: Icons.groups_outlined)
          else
            ExpressiveListGroup(
              children: _circles.map((c) {
                final cid = (c['circle_id'] ?? c['id'] as num?)?.toInt() ?? 0;
                final name = (c['name'] ?? '').toString();
                final members = c['member_count'] ?? 0;
                return Padding(
                  padding: const EdgeInsets.all(14),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: Text(
                              '$name (#$cid)',
                              style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                            ),
                          ),
                          const SizedBox(width: 8),
                          InlineBadge(icon: Icons.people_outline, label: '$members'),
                        ],
                      ),
                      const SizedBox(height: 4),
                      Text(
                        context.trFmt('comm_circle_sub', {'desc': c['description'] ?? '', 'n': members}),
                        style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                      ),
                      const SizedBox(height: 10),
                      Wrap(
                        spacing: 8,
                        runSpacing: 6,
                        children: [
                          FilledButton.tonalIcon(
                            onPressed: () => _openCircleChats(c),
                            icon: const Icon(Icons.chat_bubble_outline, size: 16),
                            label: Text(context.tr('comm_chat_log')),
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

  Widget _buildLeagueTab() {
    return ResponsiveBody(
      children: [
        ExpressiveHeroCard(
          radius: 28,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                context.tr('comm_league_title'),
                style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 14),
              ResponsiveFormRow(
                mobileColumns: 1,
                children: [
                  TextField(
                    controller: _leagueSeasonCtrl,
                    keyboardType: TextInputType.number,
                    decoration: const InputDecoration(labelText: 'Season ID'),
                  ),
                  SizedBox(
                    height: 48,
                    child: FilledButton.icon(
                      onPressed: () async {
                        final sid = int.tryParse(_leagueSeasonCtrl.text.trim()) ?? 0;
                        if (sid <= 0) return;
                        final res = await widget.bridge.settleLeague(sid);
                        if (!mounted) return;
                        _snack(res?['ok'] == true
                            ? context.trFmt('comm_league_settled', {'sid': sid, 'n': res?['reward_count'] ?? 0})
                            : context.trFmt('comm_league_fail', {'err': res?['error'] ?? ''}));
                      },
                      icon: const Icon(Icons.emoji_events_outlined),
                      label: Text(context.tr('comm_league_settle')),
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildMasterDataTab() {
    return ResponsiveBody(
      children: [
        if (_patches.isNotEmpty) ...[
          SectionHeader(
            title: context.trFmt('comm_active_patches', {'n': _patches.length}),
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 6,
            children: _patches.map((p) {
              final t = (p['table_name'] ?? '').toString();
              final rid = (p['row_id'] as num?)?.toInt() ?? 0;
              return InputChip(
                label: Text('$t #$rid', style: const TextStyle(fontSize: 12)),
                onDeleted: () async {
                  await widget.bridge.deleteMasterDataPatch(t, rid);
                  await _refresh();
                  await _loadTable();
                },
              );
            }).toList(),
          ),
          const SizedBox(height: 14),
        ],
        ResponsiveFormRow(
          breakpoint: kMobileBreakpoint,
          mobileColumns: 1,
          children: [
            DropdownButtonFormField<String>(
              initialValue: _selectedTable,
              isExpanded: true,
              decoration: InputDecoration(labelText: context.tr('comm_master_table')),
              items: _tables.map((t) => DropdownMenuItem(value: t, child: Text(t, overflow: TextOverflow.ellipsis))).toList(),
              onChanged: (v) {
                setState(() => _selectedTable = v);
                _loadTable();
              },
            ),
            Row(
              children: [
                Expanded(
                  child: TextField(
                    controller: _tableSearchCtrl,
                    decoration: InputDecoration(
                      labelText: context.tr('comm_master_search'),
                      prefixIcon: const Icon(Icons.search),
                    ),
                    onSubmitted: (_) => _loadTable(),
                  ),
                ),
                const SizedBox(width: 8),
                FilledButton(onPressed: _loadTable, child: Text(context.tr('common_search'))),
              ],
            ),
          ],
        ),
        const SizedBox(height: 12),
        if (_loadingTable)
          const Center(child: Padding(padding: EdgeInsets.all(24), child: CircularProgressIndicator()))
        else if (_tableRows.isEmpty)
          EmptyStateBox(message: context.tr('comm_no_match'), icon: Icons.table_rows_outlined)
        else
          ExpressiveListGroup(
            children: _tableRows.map((row) {
              final rid = (row['Id'] ?? row['id'] as num?)?.toInt() ?? 0;
              final title = (row['Name'] ?? row['Title'] ?? row['name'] ?? row['title'] ?? '').toString();
              return ListTile(
                dense: true,
                title: Text(title.isNotEmpty ? '#$rid · $title' : '#$rid'),
                subtitle: Text(
                  jsonEncode(row),
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontFamily: 'monospace', fontSize: 11),
                ),
                trailing: IconButton(
                  tooltip: context.tr('comm_edit_patch'),
                  icon: const Icon(Icons.edit_note),
                  onPressed: _selectedTable == null ? null : () => _openPatchEditor(_selectedTable!, row),
                ),
              );
            }).toList(),
          ),
      ],
    );
  }

}

class _PatchEditorPage extends StatefulWidget {
  final String title;
  final String initialText;
  const _PatchEditorPage({
    required this.title,
    required this.initialText,
  });

  @override
  State<_PatchEditorPage> createState() => _PatchEditorPageState();
}

class _PatchEditorPageState extends State<_PatchEditorPage> {
  late final TextEditingController _ctrl;

  @override
  void initState() {
    super.initState();
    _ctrl = TextEditingController(text: widget.initialText);
  }

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(title: Text(widget.title)),
      body: Padding(
        padding: const EdgeInsets.all(16),
        child: TextField(
          controller: _ctrl,
          maxLines: null,
          expands: true,
          textAlignVertical: TextAlignVertical.top,
          style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
          decoration: const InputDecoration(border: OutlineInputBorder()),
        ),
      ),
      bottomNavigationBar: Material(
        color: cs.surfaceContainerLow,
        child: SafeArea(
          top: false,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(16, 10, 16, 12),
            child: Row(
              children: [
                Expanded(
                  child: OutlinedButton(
                    onPressed: () => Navigator.of(context).pop(),
                    child: Text(context.tr('common_cancel')),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: FilledButton(
                    onPressed: () => Navigator.of(context).pop(_ctrl.text),
                    child: Text(context.tr('comm_patch_save')),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _CircleChatsPage extends StatefulWidget {
  final SodBridge bridge;
  final int circleId;
  final String circleName;
  const _CircleChatsPage({
    required this.bridge,
    required this.circleId,
    required this.circleName,
  });

  @override
  State<_CircleChatsPage> createState() => _CircleChatsPageState();
}

class _CircleChatsPageState extends State<_CircleChatsPage> {
  List<Map<String, dynamic>> _chats = [];
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() => _loading = true);
    final rows = await widget.bridge.fetchCircleChats(widget.circleId);
    if (!mounted) return;
    setState(() {
      _chats = rows;
      _loading = false;
    });
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: Text(context.trFmt('comm_chat_mod_title', {'name': widget.circleName}))),
      body: _loading
          ? const Center(child: CircularProgressIndicator())
          : _chats.isEmpty
              ? ResponsiveBody(
                  children: [
                    EmptyStateBox(message: context.tr('comm_no_chats'), icon: Icons.chat_bubble_outline),
                  ],
                )
              : ResponsiveBody(
                  children: [
                    ExpressiveListGroup(
                      children: _chats.map((c) {
                        final chatId = (c['chat_id'] ?? c['id'] as num?)?.toInt() ?? 0;
                        return ListTile(
                          title: Text('${c['sender_name'] ?? 'UID ${c['user_id'] ?? ''}'}'),
                          subtitle: Text('${c['message'] ?? c['content'] ?? ''}'),
                          trailing: IconButton(
                            icon: const Icon(Icons.delete_outline),
                            onPressed: () async {
                              await widget.bridge.deleteCircleChat(widget.circleId, chatId);
                              await _load();
                            },
                          ),
                        );
                      }).toList(),
                    ),
                  ],
                ),
    );
  }
}
