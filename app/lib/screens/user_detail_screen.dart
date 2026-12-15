import 'dart:async';
import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/sod_bridge.dart';
import '../ui/app_widgets.dart';
import '../widgets/game_asset_image.dart';
import 'users_screen.dart';

class UserDetailScreen extends StatefulWidget {
  final SodBridge bridge;
  final int userId;
  final String initialName;
  final int? webUserId;
  final int? currentAdminWebUserId;

  const UserDetailScreen({
    super.key,
    required this.bridge,
    required this.userId,
    required this.initialName,
    this.webUserId,
    this.currentAdminWebUserId,
  });

  @override
  State<UserDetailScreen> createState() => _UserDetailScreenState();
}

const Map<int, String> _kUdDiffNames = {
  1: 'Normal',
  2: 'Hard',
  3: 'Extra',
  4: 'Stella',
  5: 'Olivier',
};

class _UserDetailScreenState extends State<UserDetailScreen> with SingleTickerProviderStateMixin {
  late final TabController _tabCtrl;
  bool _loading = true;
  bool _busy = false;
  Map<String, dynamic>? _summary;
  Map<String, dynamic>? _scoreStats;
  Map<String, dynamic>? _masterTotals;
  Map<String, dynamic>? _circle;
  Map<String, dynamic>? _boundWebUser;
  Map<String, dynamic>? _privacy;
  Map<String, dynamic>? _webUser;
  List<Map<String, dynamic>> _allWebUsers = [];
  List<Map<String, dynamic>> _devApps = [];
  List<Map<String, dynamic>> _devKeys = [];
  List<Map<String, dynamic>> _submittedCharts = [];
  int? _currentAdminWebUserId;
  List<Map<String, dynamic>> _scores = [];
  List<Map<String, dynamic>> _parties = [];
  List<Map<String, dynamic>> _topChars = [];
  List<Map<String, dynamic>> _friends = [];
  List<Map<String, dynamic>> _typeCounts = [];
  List<Map<String, dynamic>> _inbox = [];
  String? _selectedType;
  List<Map<String, dynamic>> _rows = [];
  int? _scoreDiffFilter;
  String _tableQuery = '';
  final _tableSearchCtrl = TextEditingController();
  final Map<String, Map<int, String>> _masterNamesCache = {};
  Map<String, dynamic>? _takeoverData;
  bool _loadingTakeover = false;
  int _takeoverRemaining = 0;
  int _takeoverPeriod = 600;
  Timer? _takeoverTimer;
  List<Map<String, dynamic>> _devices = [];
  bool _loadingDevices = false;

  final _nameCtrl = TextEditingController();
  final _introCtrl = TextEditingController();
  final _rankCtrl = TextEditingController();
  final _rankLimitCtrl = TextEditingController();
  final _staminaCtrl = TextEditingController();
  final _coinCtrl = TextEditingController();
  final _freeJewelCtrl = TextEditingController();
  final _paidJewelCtrl = TextEditingController();
  int _tutorialStatus = 0;
  int _banLevel = 0;
  int? _warnedUntil;
  final _importJsonCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    _currentAdminWebUserId = widget.currentAdminWebUserId;
    _tabCtrl = TabController(length: 7, vsync: this);
    _tabCtrl.addListener(() {
      if (mounted) setState(() {});
    });
    _loadAll();
  }

  @override
  void dispose() {
    _tabCtrl.dispose();
    _takeoverTimer?.cancel();
    _tableSearchCtrl.dispose();
    _nameCtrl.dispose();
    _introCtrl.dispose();
    _rankCtrl.dispose();
    _rankLimitCtrl.dispose();
    _staminaCtrl.dispose();
    _coinCtrl.dispose();
    _freeJewelCtrl.dispose();
    _paidJewelCtrl.dispose();
    _importJsonCtrl.dispose();
    super.dispose();
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _loadTakeoverCode() async {
    if (!kIsWeb) return;
    setState(() => _loadingTakeover = true);
    final res = await widget.bridge.fetchUserTakeoverCode(widget.userId);
    if (!mounted) return;
    if (res != null && res['ok'] == true) {
      final rem = (res['remaining_seconds'] as num?)?.toInt() ?? 0;
      final period = (res['period_seconds'] as num?)?.toInt() ?? 600;
      _takeoverTimer?.cancel();
      _takeoverTimer = Timer.periodic(const Duration(seconds: 1), (_) {
        if (!mounted) return;
        if (_takeoverRemaining <= 1) {
          _takeoverTimer?.cancel();
          _loadTakeoverCode();
        } else {
          setState(() => _takeoverRemaining -= 1);
        }
      });
      setState(() {
        _takeoverData = res;
        _takeoverRemaining = rem;
        _takeoverPeriod = period > 0 ? period : 600;
        _loadingTakeover = false;
      });
    } else {
      setState(() => _loadingTakeover = false);
    }
  }

  Future<void> _setAdminTakeoverPasswordDialog() async {
    final pwCtrl = TextEditingController();
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(ctx.tr('takeover_set_static_btn')),
        content: TextField(
          controller: pwCtrl,
          decoration: InputDecoration(labelText: ctx.tr('takeover_static_pw_hint')),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.of(ctx).pop(false), child: Text(ctx.tr('common_cancel'))),
          FilledButton(onPressed: () => Navigator.of(ctx).pop(true), child: Text(ctx.tr('common_confirm'))),
        ],
      ),
    );
    final customPw = pwCtrl.text.trim();
    pwCtrl.dispose();
    if (ok != true) return;
    final res = await widget.bridge.setUserTakeoverPassword(
      widget.userId,
      password: customPw.isEmpty ? null : customPw,
    );
    if (!mounted) return;
    if (res != null && res['ok'] == true) {
      final staticPw = (res['static_password'] ?? '').toString();
      await _loadTakeoverCode();
      if (!mounted) return;
      await showDialog<void>(
        context: context,
        builder: (ctx) => AlertDialog(
          title: Text(ctx.tr('takeover_static_result')),
          content: SelectableText(
            staticPw,
            style: const TextStyle(fontFamily: 'monospace', fontSize: 20, fontWeight: FontWeight.w700),
          ),
          actions: [
            TextButton.icon(
              onPressed: () async {
                final ok = await copyTextToClipboard(staticPw);
                if (!ctx.mounted) return;
                _snack(ctx.tr(ok ? 'common_copied' : 'common_op_failed'));
              },
              icon: const Icon(Icons.copy, size: 16),
              label: Text(ctx.tr('common_copied')),
            ),
            FilledButton(onPressed: () => Navigator.of(ctx).pop(), child: Text(ctx.tr('common_close'))),
          ],
        ),
      );
    } else {
      _snack(context.tr('common_op_failed'));
    }
  }

  String _fmtMmSs(int sec) {
    final s = sec < 0 ? 0 : sec;
    final m = (s ~/ 60).toString().padLeft(2, '0');
    final r = (s % 60).toString().padLeft(2, '0');
    return '$m:$r';
  }

  String? _objectThumbKind(String? typeName) {
    if (typeName == null) return null;
    if (typeName.contains('Character')) return 'character';
    if (typeName.contains('Poster')) return 'poster';
    if (typeName.contains('Music')) return 'jacket';
    return null;
  }

  String _fmtDeviceTs(dynamic raw) {
    final ts = (raw as num?)?.toInt() ?? 0;
    if (ts <= 0) return '-';
    final dt = DateTime.fromMillisecondsSinceEpoch(ts * 1000).toLocal();
    String p2(int n) => n.toString().padLeft(2, '0');
    return '${dt.year}-${p2(dt.month)}-${p2(dt.day)} ${p2(dt.hour)}:${p2(dt.minute)}';
  }

  Future<void> _loadDevices() async {
    if (!kIsWeb) return;
    setState(() => _loadingDevices = true);
    final res = await widget.bridge.fetchUserDevices(widget.userId);
    if (!mounted) return;
    setState(() {
      _loadingDevices = false;
      if (res != null && res['ok'] == true) {
        _devices = (res['devices'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
      }
    });
  }

  Future<void> _loadAll() async {
    setState(() => _loading = true);
    _loadTakeoverCode();
    _loadDevices();
    final detail = await widget.bridge.fetchUserDetail(widget.userId);
    final inbox = await widget.bridge.fetchUserInbox(widget.userId);
    if (!mounted) return;
    if (detail != null && detail['ok'] == true) {
      final sum = (detail['summary'] as Map<String, dynamic>?) ?? {};
      final counts = (detail['type_counts'] as List<dynamic>? ?? [])
          .cast<Map<String, dynamic>>();
      _nameCtrl.text = (sum['name'] ?? '').toString();
      _introCtrl.text = (sum['introduction'] ?? '').toString();
      _rankCtrl.text = (sum['player_rank'] ?? 1).toString();
      _rankLimitCtrl.text = (sum['player_rank_limit'] ?? 50).toString();
      _staminaCtrl.text = (sum['current_stamina'] ?? 0).toString();
      _coinCtrl.text = (sum['coin'] ?? 0).toString();
      _freeJewelCtrl.text = (sum['free_jewel'] ?? 0).toString();
      _paidJewelCtrl.text = (sum['paid_jewel'] ?? 0).toString();
      _tutorialStatus = (sum['tutorial_status'] as num?)?.toInt() ?? 0;
      _banLevel = (sum['ban_level'] as num?)?.toInt() ?? 0;
      final rawUntil = (sum['warned_until'] as num?)?.toInt();
      _warnedUntil = (rawUntil != null && rawUntil > 0 && (_banLevel == 1 || _banLevel == 2))
          ? rawUntil
          : null;

      final boundMap = detail['bound_web_user'] as Map<String, dynamic>?;
      final wid = widget.webUserId ?? (boundMap?['web_user_id'] as num?)?.toInt();
      Map<String, dynamic>? matchedWeb;
      List<Map<String, dynamic>> allWeb = [];
      List<Map<String, dynamic>> userApps = [];
      List<Map<String, dynamic>> userKeys = [];
      List<Map<String, dynamic>> submittedCharts = [];
      int? adminWid = _currentAdminWebUserId;

      if (kIsWeb && wid != null) {
        final results = await Future.wait([
          widget.bridge.fetchWebUsers(),
          widget.bridge.listDeveloperApplications(),
          widget.bridge.listDeveloperKeys(),
          widget.bridge.fetchCustomCharts(authorWebUserId: wid),
          if (adminWid == null) widget.bridge.checkAdminAuth(),
        ]);
        if (!mounted) return;
        allWeb = (results[0] as List<dynamic>).cast<Map<String, dynamic>>();
        for (final w in allWeb) {
          if ((w['web_user_id'] as num?)?.toInt() == wid) {
            matchedWeb = w;
            break;
          }
        }
        userApps = (results[1] as List<dynamic>)
            .cast<Map<String, dynamic>>()
            .where((a) => (a['web_user_id'] as num?)?.toInt() == wid)
            .toList();
        userKeys = (results[2] as List<dynamic>)
            .cast<Map<String, dynamic>>()
            .where((k) => (k['web_user_id'] as num?)?.toInt() == wid)
            .toList();
        submittedCharts = (results[3] as List<dynamic>).cast<Map<String, dynamic>>();
        if (adminWid == null && results.length > 4) {
          final auth = results[4] as Map<String, dynamic>?;
          adminWid = ((auth?['web_user'] as Map<String, dynamic>?)?['web_user_id'] as num?)?.toInt();
        }
      }

      String? sel = _selectedType;
      if (sel == null || !counts.any((e) => e['type_name'] == sel)) {
        sel = counts.isNotEmpty ? counts.first['type_name']?.toString() : null;
      }

      setState(() {
        _summary = sum;
        _scoreStats = detail['score_stats'] as Map<String, dynamic>?;
        _masterTotals = detail['master_totals'] as Map<String, dynamic>?;
        _circle = detail['circle'] as Map<String, dynamic>?;
        _boundWebUser = boundMap;
        _privacy = detail['privacy'] as Map<String, dynamic>?;
        _webUser = matchedWeb;
        _allWebUsers = allWeb;
        _devApps = userApps;
        _devKeys = userKeys;
        _submittedCharts = submittedCharts;
        _currentAdminWebUserId = adminWid;
        _scores = (detail['scores'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _parties = (detail['parties'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _topChars = (detail['top_characters'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _friends = (detail['friends'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
        _typeCounts = counts;
        _inbox = inbox;
        _selectedType = sel;
        _loading = false;
      });
      if (sel != null) {
        await _loadTableRows(sel);
      }
    } else {
      setState(() => _loading = false);
    }
  }

  static const Map<String, ({String table, String idField})> _masterLookupMap = {
    'Character': (table: 'CharacterMaster', idField: 'characterMasterId'),
    'CharacterBase': (table: 'CharacterBaseMaster', idField: 'characterBaseMasterId'),
    'Music': (table: 'MusicMaster', idField: 'musicMasterId'),
    'MusicVideo': (table: 'MusicMaster', idField: 'musicMasterId'),
    'Poster': (table: 'PosterMaster', idField: 'posterMasterId'),
    'Accessory': (table: 'AccessoryMaster', idField: 'accessoryMasterId'),
    'Item': (table: 'ItemMaster', idField: 'itemMasterId'),
    'Costume': (table: 'CostumeMaster', idField: 'costumeMasterId'),
    'Trophy': (table: 'TrophyMaster', idField: 'trophyMasterId'),
    'Live': (table: 'LiveMaster', idField: 'liveMasterId'),
    'UserCharacter': (table: 'CharacterMaster', idField: 'characterMasterId'),
    'UserMusic': (table: 'MusicMaster', idField: 'musicMasterId'),
    'UserMusicResult': (table: 'MusicMaster', idField: 'musicMasterId'),
    'UserPoster': (table: 'PosterMaster', idField: 'posterMasterId'),
    'UserAccessory': (table: 'AccessoryMaster', idField: 'accessoryMasterId'),
    'UserItem': (table: 'ItemMaster', idField: 'itemMasterId'),
    'UserCostume': (table: 'CostumeMaster', idField: 'costumeMasterId'),
    'UserTrophy': (table: 'TrophyMaster', idField: 'trophyMasterId'),
  };

  Future<void> _ensureMasterNames(String typeName) async {
    if (!kIsWeb) return;
    final mapping = _masterLookupMap[typeName];
    if (mapping == null || _masterNamesCache.containsKey(typeName)) return;
    final rows = await widget.bridge.fetchMasterDataTable(mapping.table, limit: 3000);
    if (!mounted) return;
    final map = <int, String>{};
    for (final r in rows) {
      final id = (r['id'] ?? r['Id'] as num?)?.toInt();
      final name = (r['name'] ?? r['title'] ?? r['Name'] ?? r['Title'] ?? '').toString();
      if (id != null && name.isNotEmpty) {
        map[id] = name;
      }
    }
    setState(() {
      _masterNamesCache[typeName] = map;
    });
  }

  Future<void> _loadTableRows(String typeName) async {
    final rows = await widget.bridge.fetchUserObjects(widget.userId, typeName);
    if (!mounted) return;
    setState(() {
      _selectedType = typeName;
      _rows = rows;
    });
    await _ensureMasterNames(typeName);
  }

  Future<void> _saveProfile() async {
    final savedMsg = context.tr('common_saved');
    final failMsg = context.tr('common_save_failed');
    setState(() => _busy = true);
    final ok = await widget.bridge.updateUser(widget.userId, {
      'name': _nameCtrl.text.trim(),
      'introduction': _introCtrl.text,
      'player_rank': int.tryParse(_rankCtrl.text.trim()) ?? 1,
      'player_rank_limit': int.tryParse(_rankLimitCtrl.text.trim()) ?? 50,
      'current_stamina': int.tryParse(_staminaCtrl.text.trim()) ?? 0,
      'coin': int.tryParse(_coinCtrl.text.trim()) ?? 0,
      'free_jewel': int.tryParse(_freeJewelCtrl.text.trim()) ?? 0,
      'paid_jewel': int.tryParse(_paidJewelCtrl.text.trim()) ?? 0,
      'tutorial_status': _tutorialStatus,
      'ban_level': _banLevel,
      'warned_until': (_banLevel == 1 || _banLevel == 2) ? _warnedUntil : null,
    });
    if (!mounted) return;
    setState(() => _busy = false);
    _snack(ok ? savedMsg : failMsg);
    if (ok) await _loadAll();
  }

  Future<void> _pickBanUntil() async {
    final now = DateTime.now();
    final initial = _warnedUntil != null
        ? DateTime.fromMillisecondsSinceEpoch(_warnedUntil! * 1000).toLocal()
        : now.add(const Duration(days: 1));
    final date = await showDatePicker(
      context: context,
      initialDate: initial,
      firstDate: now.subtract(const Duration(days: 1)),
      lastDate: now.add(const Duration(days: 3650)),
    );
    if (date == null || !mounted) return;
    final time = await showTimePicker(
      context: context,
      initialTime: TimeOfDay.fromDateTime(initial),
    );
    if (time == null || !mounted) return;
    final combined = DateTime(date.year, date.month, date.day, time.hour, time.minute);
    setState(() {
      _warnedUntil = combined.millisecondsSinceEpoch ~/ 1000;
    });
  }

  Future<void> _resetWebPasswordDialog(int wid, String username) async {
    final doneMsg = context.tr('users_pw_reset_done');
    final failMsg = context.tr('common_op_failed');
    final ctrl = TextEditingController();
    final newPass = await showResponsiveSheet<String>(
      context: context,
      title: context.trFmt('users_reset_pw_title', {'name': username}),
      builder: (ctx) => TextField(
        controller: ctrl,
        obscureText: true,
        decoration: InputDecoration(labelText: ctx.tr('users_new_pw')),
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
    if (newPass == null || newPass.isEmpty) return;
    setState(() => _busy = true);
    final res = await widget.bridge.resetWebUserPassword(wid, newPass);
    if (!mounted) return;
    setState(() => _busy = false);
    _snack(res?['ok'] == true ? doneMsg : failMsg);
  }

  Future<void> _setWebEmailDialog(int wid, String username, String currentEmail) async {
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
    final res = await widget.bridge.setWebUserEmail(wid, nextEmail);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res?['ok'] == true) {
      _snack(nextEmail.isEmpty ? clearedMsg : updatedMsg);
      await _loadAll();
    } else {
      _snack((res?['error'] ?? failMsg).toString());
    }
  }

  Future<void> _confirmUnbindWebUser(int wid, String username) async {
    final unboundMsg = context.tr('users_unbound');
    final failMsg = context.tr('users_unbind_failed');
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(ctx.tr('portal_unbind')),
        content: Text('${ctx.tr('portal_unbind_tip')}\n\n@$username · UID ${widget.userId}'),
        actions: [
          TextButton(onPressed: () => Navigator.of(ctx).pop(false), child: Text(ctx.tr('common_cancel'))),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: Text(ctx.tr('common_confirm')),
          ),
        ],
      ),
    );
    if (confirmed != true) return;
    setState(() => _busy = true);
    final ok = await widget.bridge.unbindWebUserGameAccount(wid, widget.userId);
    if (!mounted) return;
    setState(() => _busy = false);
    _snack(ok ? unboundMsg : failMsg);
    if (ok) await _loadAll();
  }

  Future<void> _openApproveDevDialog(Map<String, dynamic> app) async {
    final id = (app['id'] as num?)?.toInt() ?? 0;
    final name = (app['app_name'] ?? 'App #$id').toString();
    final approvedMsg = context.tr('content_approved');
    final failMsg = context.tr('common_op_failed');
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
    _snack(res?['ok'] == true ? approvedMsg : failMsg);
    await _loadAll();
  }

  Future<void> _runQuick(String action) async {
    setState(() => _busy = true);
    final res = await widget.bridge.runUserQuickAction(widget.userId, action);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res != null && res['ok'] == true) {
      final resultObj = res['result'] as Map<String, dynamic>?;
      _snack((resultObj?['message'] ?? context.tr('common_done')).toString());
      await _loadAll();
    } else {
      _snack(context.tr('common_failed'));
    }
  }

  Future<void> _confirmResetOrDelete({required bool deleteAccount}) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: Text(deleteAccount ? ctx.tr('ud_confirm_delete') : ctx.tr('ud_confirm_reset')),
        content: Text('UID ${widget.userId}'),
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
    if (confirmed != true) return;
    if (deleteAccount) {
      final ok = await widget.bridge.deleteUser(widget.userId);
      if (!mounted) return;
      if (ok) {
        _snack(context.tr('common_deleted'));
        Navigator.of(context).pop();
      } else {
        _snack(context.tr('common_failed'));
      }
    } else {
      await _runQuick('reset_account');
    }
  }

  Future<void> _openJsonRowEditor(String typeName, Map<String, dynamic>? row) async {
    final saved = await Navigator.of(context).push<bool>(
      MaterialPageRoute(
        builder: (_) => _JsonRowEditorPage(
          bridge: widget.bridge,
          userId: widget.userId,
          typeName: typeName,
          row: row,
        ),
      ),
    );
    if (saved == true && mounted) {
      _snack(context.tr('ud_updated'));
      await _loadTableRows(typeName);
    }
  }

  Future<void> _exportUser(String format) async {
    if (kIsWeb) {
      widget.bridge.openDownloadUrl(
        widget.bridge.userExportUrl(widget.userId, format: format),
      );
      return;
    }
    setState(() => _busy = true);
    final res = await widget.bridge.exportUserToDisk(widget.userId, format: format);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res == null || res['ok'] != true) {
      _snack(context.tr('common_export_failed'));
      return;
    }
    final path = (res['path'] ?? '').toString();
    final mime = (res['mime_type'] ?? 'application/octet-stream').toString();
    final shared = await widget.bridge.shareFile(path, mimeType: mime);
    if (!mounted) return;
    _snack(shared ? context.trFmt('common_shared_file', {'name': res['filename']}) : context.trFmt('common_saved_path', {'path': path}));
  }

  Widget? _buildDetailFab(BuildContext context) {
    if (_loading) return null;
    switch (_tabCtrl.index) {
      case 0:
        return FloatingActionButton.extended(
          onPressed: _busy ? null : _saveProfile,
          icon: const Icon(Icons.save),
          label: Text(context.tr('common_save')),
        );
      case 3:
        return FloatingActionButton.extended(
          onPressed: () async {
            final doneMsg = context.tr('common_done');
            final ok = await showMailGiftDialog(
              context: context,
              bridge: widget.bridge,
              targetUserId: widget.userId,
              targetName: (_summary?['name'] ?? widget.initialName).toString(),
            );
            if (!mounted) return;
            if (ok) {
              _snack(doneMsg);
              await _loadAll();
            }
          },
          icon: const Icon(Icons.send),
          label: Text(context.tr('users_send_gift')),
        );
      case 4:
        if (_selectedType == null) return null;
        return FloatingActionButton.extended(
          onPressed: () => _openJsonRowEditor(_selectedType!, null),
          icon: const Icon(Icons.add),
          label: Text(context.tr('common_add')),
        );
      default:
        return null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final titleName = (_summary?['name'] ?? widget.initialName).toString();
    final webUsername = (_webUser?['username'] ?? '').toString();
    return Scaffold(
      floatingActionButton: _buildDetailFab(context),
      appBar: AppBar(
        title: Text(
          webUsername.isNotEmpty
              ? '$titleName · @$webUsername'
              : '$titleName · ${widget.userId}',
        ),
        actions: [
          IconButton(onPressed: _loadAll, icon: const Icon(Icons.refresh)),
        ],
        bottom: TabBar(
          controller: _tabCtrl,
          isScrollable: true,
          tabs: [
            Tab(text: context.tr('ud_tab_profile')),
            Tab(text: '${context.tr('ud_tab_scores')} (${_scores.length})'),
            Tab(text: '${context.tr('ud_tab_parties')} (${_parties.length})'),
            Tab(text: '${context.tr('ud_tab_inbox')} (${_inbox.length})'),
            Tab(text: context.tr('ud_tab_tables')),
            Tab(text: context.tr('ud_tab_backup')),
            Tab(text: '${context.tr('portal_tab_charts')} (${_submittedCharts.map((c) => c['music_id']).toSet().length})'),
          ],
        ),
      ),
      body: _loading
          ? const Center(child: CircularProgressIndicator())
          : TabBarView(
              controller: _tabCtrl,
              children: [
                _buildProfileTab(),
                _buildScoresTab(),
                _buildPartiesTab(),
                _buildInboxTab(),
                _buildObjectsTab(),
                _buildExportTab(),
                _buildChartsTab(),
              ],
            ),
    );
  }

  String _fmtTs(dynamic rawTs) {
    final ts = (rawTs as num?)?.toInt() ?? 0;
    if (ts <= 0) return '-';
    final dt = DateTime.fromMillisecondsSinceEpoch(ts * 1000).toLocal();
    String p2(int n) => n.toString().padLeft(2, '0');
    return '${dt.year}-${p2(dt.month)}-${p2(dt.day)} ${p2(dt.hour)}:${p2(dt.minute)}';
  }

  Widget _buildProfileTab() {
    final cs = Theme.of(context).colorScheme;
    final sum = _summary ?? {};
    final counts = (sum['counts'] as Map<String, dynamic>?) ?? {};
    final mt = _masterTotals ?? {};
    final sc = _scoreStats ?? {};
    final byDiff = (sc['by_difficulty'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
    final hashId = (sum['hash_user_id'] ?? '').toString();
    final platform = (sum['platform'] ?? '-').toString();
    final rate = (sum['player_rate'] as num?)?.toDouble() ?? 0.0;
    final leagueClass = (sum['league_class'] as num?)?.toInt() ?? 0;
    final freeJewel = (sum['free_jewel'] as num?)?.toInt() ?? 0;
    final paidJewel = (sum['paid_jewel'] as num?)?.toInt() ?? 0;
    final coin = (sum['coin'] as num?)?.toInt() ?? 0;
    final allow3rd = _privacy?['allow_third_party_read'] == true;
    final mainCharId = (sum['main_character_master_id'] as num?)?.toInt() ?? 0;
    final playerName = (sum['name'] ?? widget.initialName).toString();
    final activeKeys = _devKeys.where((k) => k['enabled'] == true || k['enabled'] == 1).toList();

    final webObj = _webUser;
    final wid = (webObj?['web_user_id'] as num?)?.toInt() ?? 0;
    final webUsername = (webObj?['username'] ?? '').toString();
    final webDisplayName = (webObj?['display_name'] ?? '').toString();
    final webEmail = (webObj?['email'] ?? '').toString().trim();
    final webRole = (webObj?['role'] ?? 'player').toString();
    final isWebAdmin = webRole == 'admin';
    final webDisabled = webObj?['disabled'] == true || webObj?['disabled'] == 1;
    final isSelf = webObj != null && _currentAdminWebUserId == wid;
    final activeAdmins = _allWebUsers.where((w) {
      final r = (w['role'] ?? 'player').toString();
      final dis = w['disabled'] == true || w['disabled'] == 1;
      return r == 'admin' && !dis;
    }).length;
    final roleLocked = isSelf || (isWebAdmin && !webDisabled && activeAdmins <= 1);
    final disableLocked = isSelf || (isWebAdmin && !webDisabled && activeAdmins <= 1);
    final banUntilLabel = (_banLevel == 1 || _banLevel == 2) && _warnedUntil != null
        ? ' · ${context.trFmt('ud_ban_until_short', {'time': _fmtTs(_warnedUntil)})}'
        : '';

    String ratioVal(dynamic owned, dynamic total) {
      final t = (total as num?)?.toInt() ?? 0;
      return t > 0 ? '${owned ?? 0}/$t' : '${owned ?? 0}';
    }

    final diffText = [
      for (final d in byDiff)
        if (((d['played'] as num?)?.toInt() ?? 0) > 0)
          '${_kUdDiffNames[(d['difficulty'] as num?)?.toInt() ?? 0] ?? d['difficulty']}: C ${d['clear']}/FC ${d['fc']}/AP ${d['ap']}',
    ].join(' · ');

    return ResponsiveBody(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
      children: [
        ExpressiveHeroCard(
          color: cs.primaryContainer.withValues(alpha: 0.32),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  mainCharId > 0
                      ? GameAssetImage.asset(
                          kind: 'character',
                          id: mainCharId,
                          baseUrl: widget.bridge.baseUrl,
                          thumbWidth: 128,
                          width: 48,
                          height: 48,
                          borderRadius: 24,
                          fallbackIcon: Icons.person,
                          caption: playerName,
                        )
                      : CircleAvatar(
                          radius: 24,
                          child: Text(playerName.isNotEmpty ? playerName[0] : 'A'),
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
                              webObj != null
                                  ? (webDisplayName.isNotEmpty ? '$playerName (@$webUsername)' : '$playerName · @$webUsername')
                                  : playerName,
                              style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w800),
                            ),
                            if (webObj != null)
                              InlineBadge(
                                label: isWebAdmin ? context.tr('users_role_admin') : context.tr('users_role_player'),
                                backgroundColor: isWebAdmin ? cs.primaryContainer : cs.surfaceContainerHighest,
                                foregroundColor: isWebAdmin ? cs.onPrimaryContainer : cs.onSurfaceVariant,
                              ),
                            if (webObj != null && webEmail.isNotEmpty)
                              InlineBadge(
                                icon: Icons.mail_outline,
                                label: webEmail,
                                backgroundColor: cs.surfaceContainerHighest,
                                foregroundColor: cs.onSurfaceVariant,
                              ),
                            if (isSelf)
                              InlineBadge(
                                label: 'You',
                                backgroundColor: cs.secondaryContainer,
                                foregroundColor: cs.onSecondaryContainer,
                              ),
                            if (webDisabled)
                              InlineBadge(
                                label: context.tr('users_web_disabled'),
                                backgroundColor: cs.errorContainer,
                                foregroundColor: cs.onErrorContainer,
                              ),
                            if (_banLevel > 0)
                              InlineBadge(
                                label: '${context.tr('ud_ban_$_banLevel')}$banUntilLabel',
                                backgroundColor: cs.errorContainer,
                                foregroundColor: cs.onErrorContainer,
                              ),
                          ],
                        ),
                        const SizedBox(height: 4),
                        Wrap(
                          spacing: 8,
                          runSpacing: 4,
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            Text(
                              webObj != null
                                  ? 'Web UID #$wid · Game UID ${widget.userId}'
                                  : 'UID ${widget.userId}',
                              style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                            ),
                            if (hashId.isNotEmpty)
                              InkWell(
                                borderRadius: BorderRadius.circular(8),
                                onTap: () async {
                                  final copiedMsg = context.tr('common_copied');
                                  final failMsg = context.tr('common_op_failed');
                                  final ok = await copyTextToClipboard(hashId);
                                  if (!mounted) return;
                                  _snack(ok ? copiedMsg : failMsg);
                                },
                                child: InlineBadge(
                                  icon: Icons.copy,
                                  label: '${context.tr('portal_hash_id')}: $hashId',
                                  backgroundColor: cs.surfaceContainerHigh,
                                  foregroundColor: cs.onSurface,
                                ),
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ],
              ),
              if (webObj != null) ...[
                const SizedBox(height: 12),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    OutlinedButton.icon(
                      onPressed: (!_busy && !roleLocked)
                          ? () async {
                              final targetRole = isWebAdmin ? 'player' : 'admin';
                              final roleLabel = isWebAdmin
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
                                await _loadAll();
                              } else {
                                _snack((res?['error'] ?? failMsg).toString());
                              }
                            }
                          : null,
                      icon: Icon(
                        isWebAdmin ? Icons.person_outline : Icons.admin_panel_settings_outlined,
                        size: 16,
                      ),
                      label: Text(isWebAdmin ? context.tr('users_set_player') : context.tr('users_set_admin')),
                    ),
                    OutlinedButton(
                      onPressed: _busy ? null : () => _resetWebPasswordDialog(wid, webUsername),
                      child: Text(context.tr('users_reset_pw')),
                    ),
                    OutlinedButton.icon(
                      onPressed: _busy ? null : () => _setWebEmailDialog(wid, webUsername, webEmail),
                      icon: const Icon(Icons.mail_outline, size: 16),
                      label: Text(context.tr('users_set_email')),
                    ),
                    FilledButton.tonal(
                      onPressed: (!_busy && !disableLocked)
                          ? () async {
                              final msg = webDisabled ? context.tr('users_enable') : context.tr('users_disable');
                              final failMsg = context.tr('common_op_failed');
                              setState(() => _busy = true);
                              final res = await widget.bridge.toggleDisableWebUser(wid, disabled: !webDisabled);
                              if (!mounted) return;
                              setState(() => _busy = false);
                              if (res?['ok'] == true) {
                                _snack(msg);
                                await _loadAll();
                              } else {
                                _snack((res?['error'] ?? failMsg).toString());
                              }
                            }
                          : null,
                      child: Text(webDisabled ? context.tr('users_enable') : context.tr('users_disable')),
                    ),
                    OutlinedButton(
                      style: OutlinedButton.styleFrom(
                        foregroundColor: cs.error,
                        side: BorderSide(color: cs.error.withValues(alpha: 0.45)),
                      ),
                      onPressed: _busy ? null : () => _confirmUnbindWebUser(wid, webUsername),
                      child: Text(context.tr('portal_unbind')),
                    ),
                  ],
                ),
                if (roleLocked || disableLocked) ...[
                  const SizedBox(height: 8),
                  Text(
                    context.tr('users_admin_protected'),
                    style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                  ),
                ],
              ],
              const SizedBox(height: 14),
              MetricGrid(
                mobileColumns: 2,
                wideColumns: 4,
                items: [
                  MetricItem(
                    label: '$platform · ${context.tr('ud_rank')}',
                    value: 'Lv.${sum['player_rank'] ?? 1}/${sum['player_rank_limit'] ?? 50}',
                  ),
                  MetricItem(
                    label: 'Rate',
                    value: rate.toStringAsFixed(2),
                  ),
                  MetricItem(
                    label: context.tr('portal_lb_league'),
                    value: context.trFmt('portal_league_class', {'n': leagueClass}),
                  ),
                  MetricItem(
                    label: context.tr('thing_type_13'),
                    value: '${freeJewel + paidJewel}',
                  ),
                  MetricItem(
                    label: context.tr('ud_coin'),
                    value: '$coin',
                  ),
                  MetricItem(
                    label: context.tr('ud_stamina'),
                    value: '${sum['current_stamina'] ?? 0}',
                  ),
                  MetricItem(
                    label: context.tr('thing_type_14'),
                    value: ratioVal(counts['musics'], mt['musics']),
                  ),
                  MetricItem(
                    label: context.tr('thing_type_2'),
                    value: ratioVal(counts['characters'], mt['characters']),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              Text(
                [
                  context.trFmt('ud_plays_count', {'n': sc['total_plays'] ?? 0}),
                  'AP ${sc['ap_count'] ?? 0} · FC ${sc['fc_count'] ?? 0} · C ${sc['clear_count'] ?? 0}',
                  '${context.tr('thing_type_3')} ${ratioVal(counts['posters'], mt['posters'])}',
                  '${context.tr('thing_type_4')} ${ratioVal(counts['accessories'], mt['accessories'])}',
                  '${context.tr('thing_type_5')} ${ratioVal(counts['costumes'], mt['costumes'])}',
                  'MV ${counts['music_videos'] ?? 0}',
                  '${context.tr('thing_type_1')} ${ratioVal(counts['items'], mt['items'])}',
                  '${context.tr('ud_tab_inbox')} ${counts['inbox_unclaimed'] ?? 0}/${counts['inbox_total'] ?? 0}',
                ].join(' · '),
                style: Theme.of(context).textTheme.bodySmall?.copyWith(
                      color: cs.onSurfaceVariant,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
              ),
              const SizedBox(height: 4),
              Text(
                [
                  if (_boundWebUser != null) '${context.tr('ud_bound_web')}: @${_boundWebUser!['username'] ?? ''}',
                  if (_circle != null) context.trFmt('portal_circle_name', {'name': _circle!['name'] ?? ''}),
                  '${context.tr('ud_privacy_state')}: ${allow3rd ? context.tr('common_enabled') : context.tr('common_disabled')}',
                  '${context.tr('portal_registered_at')}: ${_fmtTs(sum['registered_at'])}',
                  '${context.tr('portal_last_login')}: ${_fmtTs(sum['last_login_at'])}',
                ].join(' · '),
                style: Theme.of(context).textTheme.bodySmall?.copyWith(
                      color: cs.onSurfaceVariant,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
              ),
              if (diffText.isNotEmpty) ...[
                const SizedBox(height: 4),
                Text(
                  diffText,
                  style: Theme.of(context).textTheme.bodySmall?.copyWith(
                        color: cs.onSurfaceVariant,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                ),
              ],
            ],
          ),
        ),
        if (webObj != null && (_devApps.isNotEmpty || activeKeys.isNotEmpty)) ...[
          const SizedBox(height: 16),
          SectionHeader(title: context.tr('dev_tab_title')),
          const SizedBox(height: 10),
          ExpressiveListGroup(
            children: [
              ..._devApps.map((app) {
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
                                await _loadAll();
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
                                await _loadAll();
                              },
                              child: Text(context.tr('dev_revoke')),
                            ),
                        ],
                      ),
                    ],
                  ),
                );
              }),
              ...activeKeys.map((k) {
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
                          await _loadAll();
                        },
                        child: Text(context.tr('dev_revoke')),
                      ),
                    ],
                  ),
                );
              }),
            ],
          ),
        ],
        if (_topChars.isNotEmpty || _friends.isNotEmpty) ...[
          const SizedBox(height: 12),
          ExpressiveListGroup(
            children: [
              if (_topChars.isNotEmpty)
                ExpansionTile(
                  initiallyExpanded: false,
                  title: Text(
                    context.trFmt('portal_top_chars', {'n': _topChars.length}),
                    style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                  ),
                  children: [
                    Align(
                      alignment: Alignment.centerLeft,
                      child: Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: _topChars.take(8).map((c) {
                          final mid = (c['master_id'] as num?)?.toInt() ?? 0;
                          final awk = ((c['awakening_phase'] as num?)?.toInt() ?? 0) > 0 ? 1 : 0;
                          final rar = c['rarity'] != null ? ' ★${c['rarity']}' : '';
                          final tal = ((c['talent_stage'] as num?)?.toInt() ?? 0) > 0
                              ? ' · ${context.trFmt('ud_talent', {'n': c['talent_stage']})}'
                              : '';
                          return Chip(
                            visualDensity: VisualDensity.compact,
                            avatar: mid > 0
                                ? GameAssetImage.asset(
                                    kind: 'character',
                                    id: mid,
                                    variant: awk,
                                    baseUrl: widget.bridge.baseUrl,
                                    thumbWidth: 64,
                                    width: 24,
                                    height: 24,
                                    borderRadius: 12,
                                    enableLightbox: false,
                                    fallbackIcon: Icons.person,
                                  )
                                : null,
                            label: Text('${c['name']} · Lv.${c['level'] ?? 1}$rar$tal', style: const TextStyle(fontSize: 11)),
                          );
                        }).toList(),
                      ),
                    ),
                  ],
                ),
              if (_friends.isNotEmpty)
                ExpansionTile(
                  initiallyExpanded: false,
                  title: Text(
                    context.trFmt('portal_friends_count', {'n': _friends.length}),
                    style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                  ),
                  children: [
                    Align(
                      alignment: Alignment.centerLeft,
                      child: Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: _friends.map((f) {
                          return Chip(
                            visualDensity: VisualDensity.compact,
                            label: Text('${f['name'] ?? 'Actor'} (UID ${f['user_id']}) · Lv.${f['rank'] ?? 1}', style: const TextStyle(fontSize: 11)),
                          );
                        }).toList(),
                      ),
                    ),
                  ],
                ),
            ],
          ),
        ],
        if (kIsWeb) ...[
          const SizedBox(height: 12),
          ExpressiveListGroup(
            children: [
              ExpansionTile(
                initiallyExpanded: false,
                shape: const Border(),
                collapsedShape: const Border(),
                leading: const Icon(Icons.phonelink_lock, size: 20),
                title: Text(
                  context.tr('portal_totp_card_title'),
                  style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                ),
                children: [
                  Align(
                    alignment: Alignment.centerRight,
                    child: TextButton.icon(
                      onPressed: _loadingTakeover ? null : _loadTakeoverCode,
                      icon: const Icon(Icons.refresh, size: 16),
                      label: Text(context.tr('portal_totp_refresh')),
                    ),
                  ),
                  if (_loadingTakeover && _takeoverData == null)
                    const LinearProgressIndicator()
                  else if (_takeoverData != null) ...[
                    ResponsiveFormRow(
                      mobileColumns: 1,
                      breakpoint: 520,
                      spacing: 8,
                      children: [
                        _copyableCodeBlock(
                          context,
                          label: context.tr('portal_totp_linkage_code'),
                          value: (_takeoverData!['linkage_code'] ?? '').toString(),
                          icon: Icons.qr_code_2,
                        ),
                        _copyableCodeBlock(
                          context,
                          label: context.tr('portal_totp_dynamic_pw'),
                          value: (_takeoverData!['totp_code'] ?? '').toString(),
                          icon: Icons.password,
                        ),
                      ],
                    ),
                    const SizedBox(height: 10),
                    Row(
                      children: [
                        Expanded(
                          child: LinearProgressIndicator(
                            value: _takeoverPeriod > 0 ? (_takeoverRemaining / _takeoverPeriod).clamp(0.0, 1.0) : 0.0,
                            minHeight: 5,
                          ),
                        ),
                        const SizedBox(width: 10),
                        Text(
                          context.trFmt('portal_totp_countdown', {'sec': _fmtMmSs(_takeoverRemaining)}),
                          style: Theme.of(context).textTheme.labelMedium?.copyWith(
                                fontFeatures: const [FontFeature.tabularFigures()],
                              ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 10),
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        InlineBadge(
                          icon: _takeoverData!['has_static_password'] == true
                              ? Icons.verified_user_outlined
                              : Icons.password_outlined,
                          label: _takeoverData!['has_static_password'] == true
                              ? context.tr('takeover_static_set')
                              : context.tr('takeover_static_unset'),
                          backgroundColor: _takeoverData!['has_static_password'] == true
                              ? cs.primaryContainer
                              : cs.surfaceContainerHigh,
                          foregroundColor: _takeoverData!['has_static_password'] == true
                              ? cs.onPrimaryContainer
                              : cs.onSurfaceVariant,
                        ),
                        FilledButton.tonalIcon(
                          onPressed: _setAdminTakeoverPasswordDialog,
                          icon: const Icon(Icons.key, size: 16),
                          label: Text(context.tr('takeover_set_static_btn')),
                        ),
                      ],
                    ),
                  ],
                ],
              ),
              ExpansionTile(
                initiallyExpanded: false,
                shape: const Border(),
                collapsedShape: const Border(),
                leading: const Icon(Icons.devices_outlined, size: 20),
                title: Text(
                  '${context.tr('devices_title')} (${_devices.where((d) => d['revoked'] != true).length})',
                  style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                ),
                children: [
                  Row(
                    mainAxisAlignment: MainAxisAlignment.end,
                    children: [
                      if (_devices.any((d) => d['revoked'] != true))
                        OutlinedButton.icon(
                          onPressed: () async {
                            final res = await widget.bridge.revokeAllUserDevices(widget.userId);
                            if (!mounted) return;
                            if (res != null && res['ok'] == true) {
                              setState(() {
                                _devices = (res['devices'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
                              });
                              _snack(context.tr('devices_revoked_ok'));
                            }
                          },
                          icon: const Icon(Icons.logout, size: 16),
                          label: Text(context.tr('devices_revoke_all')),
                        ),
                      IconButton(
                        tooltip: context.tr('common_refresh'),
                        onPressed: _loadingDevices ? null : _loadDevices,
                        icon: const Icon(Icons.refresh, size: 18),
                      ),
                    ],
                  ),
                  const SizedBox(height: 8),
                  if (_loadingDevices && _devices.isEmpty)
                    const LinearProgressIndicator()
                  else if (_devices.isEmpty)
                    EmptyStateBox(
                      message: context.tr('devices_empty'),
                      icon: Icons.devices_outlined,
                    )
                  else
                    ExpressiveListGroup(
                      itemColor: cs.surfaceContainer,
                      children: _devices.map((d) {
                        final did = (d['device_id'] ?? '').toString();
                        final label = (d['label'] ?? did).toString();
                        final platform = (d['platform'] ?? 'Unknown').toString();
                        final ip = (d['last_ip'] ?? '').toString();
                        final method = (d['login_method'] ?? '').toString();
                        final revoked = d['revoked'] == true;
                        return Padding(
                          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Row(
                                children: [
                                  Expanded(
                                    child: Text(
                                      label,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600),
                                    ),
                                  ),
                                  const SizedBox(width: 8),
                                  InlineBadge(
                                    label: revoked ? context.tr('devices_status_revoked') : context.tr('devices_status_active'),
                                    backgroundColor: revoked ? cs.errorContainer : cs.primaryContainer,
                                    foregroundColor: revoked ? cs.onErrorContainer : cs.onPrimaryContainer,
                                  ),
                                ],
                              ),
                              const SizedBox(height: 6),
                              Row(
                                children: [
                                  Expanded(
                                    child: Text(
                                      [
                                        if (platform.isNotEmpty) platform,
                                        if (method.isNotEmpty) method,
                                        if (ip.isNotEmpty) ip,
                                        _fmtDeviceTs(d['last_seen_at']),
                                      ].join(' · '),
                                      maxLines: 2,
                                      overflow: TextOverflow.ellipsis,
                                      style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                    ),
                                  ),
                                  if (!revoked) ...[
                                    const SizedBox(width: 8),
                                    OutlinedButton(
                                      onPressed: () async {
                                        final res = await widget.bridge.revokeUserDevice(widget.userId, did);
                                        if (!mounted) return;
                                        if (res != null && res['ok'] == true) {
                                          setState(() {
                                            _devices = (res['devices'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
                                          });
                                          _snack(context.tr('devices_revoked_ok'));
                                        }
                                      },
                                      child: Text(context.tr('devices_revoke_btn')),
                                    ),
                                  ],
                                ],
                              ),
                            ],
                          ),
                        );
                      }).toList(),
                    ),
                ],
              ),
            ],
          ),
        ],
        const SizedBox(height: 12),
        ExpressiveHeroCard(
          radius: 24,
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(context.tr('ud_basic_attrs'), style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700)),
              const SizedBox(height: 12),
              TextField(controller: _nameCtrl, decoration: InputDecoration(labelText: context.tr('ud_name'))),
              const SizedBox(height: 10),
              TextField(controller: _introCtrl, decoration: InputDecoration(labelText: context.tr('ud_intro'))),
                const SizedBox(height: 10),
                ResponsiveFormRow(
                  mobileColumns: 2,
                  children: [
                    TextField(
                      controller: _rankCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(labelText: context.tr('ud_rank')),
                    ),
                    TextField(
                      controller: _rankLimitCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(labelText: context.tr('ud_limit')),
                    ),
                    TextField(
                      controller: _staminaCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(labelText: context.tr('ud_stamina')),
                    ),
                    TextField(
                      controller: _coinCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(labelText: context.tr('ud_coin')),
                    ),
                    TextField(
                      controller: _freeJewelCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(labelText: context.tr('ud_free_jewel')),
                    ),
                    TextField(
                      controller: _paidJewelCtrl,
                      keyboardType: TextInputType.number,
                      decoration: InputDecoration(labelText: context.tr('ud_paid_jewel')),
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                ResponsiveFormRow(
                  mobileColumns: 2,
                  children: [
                    DropdownButtonFormField<int>(
                      key: ValueKey('tut_$_tutorialStatus'),
                      initialValue: _tutorialStatus,
                      isExpanded: true,
                      decoration: InputDecoration(labelText: context.tr('ud_tutorial')),
                      items: [
                        for (final v in const [0, 1, 2, 3, 4, 5, 6, 99])
                          DropdownMenuItem(value: v, child: Text(context.tr('ud_tut_$v'))),
                        if (!const [0, 1, 2, 3, 4, 5, 6, 99].contains(_tutorialStatus))
                          DropdownMenuItem(value: _tutorialStatus, child: Text('$_tutorialStatus')),
                      ],
                      onChanged: (v) {
                        if (v != null) setState(() => _tutorialStatus = v);
                      },
                    ),
                    DropdownButtonFormField<int>(
                      key: ValueKey('ban_$_banLevel'),
                      initialValue: _banLevel,
                      isExpanded: true,
                      decoration: InputDecoration(labelText: context.tr('ud_ban')),
                      items: [
                        for (final v in const [0, 1, 2, 3])
                          DropdownMenuItem(value: v, child: Text(context.tr('ud_ban_$v'))),
                        if (!const [0, 1, 2, 3].contains(_banLevel))
                          DropdownMenuItem(value: _banLevel, child: Text('$_banLevel')),
                      ],
                      onChanged: (v) {
                        if (v != null) {
                          setState(() {
                            _banLevel = v;
                            if (v != 1 && v != 2) _warnedUntil = null;
                          });
                        }
                      },
                    ),
                  ],
                ),
                if (_banLevel == 1 || _banLevel == 2) ...[
                  const SizedBox(height: 12),
                  Container(
                    width: double.infinity,
                    padding: const EdgeInsets.all(12),
                    decoration: BoxDecoration(
                      color: cs.surfaceContainerHighest.withValues(alpha: 0.55),
                      borderRadius: BorderRadius.circular(14),
                    ),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            Icon(Icons.schedule, size: 18, color: cs.onSurfaceVariant),
                            const SizedBox(width: 8),
                            Text(
                              context.tr('ud_ban_until'),
                              style: Theme.of(context).textTheme.labelLarge,
                            ),
                            const SizedBox(width: 8),
                            Expanded(
                              child: Text(
                                _warnedUntil != null
                                    ? _fmtTs(_warnedUntil)
                                    : context.tr('ud_ban_permanent'),
                                textAlign: TextAlign.end,
                                style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                                      fontWeight: FontWeight.w700,
                                      fontFeatures: const [FontFeature.tabularFigures()],
                                    ),
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        Wrap(
                          spacing: 8,
                          runSpacing: 6,
                          children: [
                            FilledButton.tonalIcon(
                              onPressed: _pickBanUntil,
                              icon: const Icon(Icons.edit_calendar, size: 16),
                              label: Text(context.tr('ud_ban_pick_time')),
                            ),
                            for (final entry in <({String key, Duration dur})>[
                              (key: 'ud_ban_preset_1h', dur: const Duration(hours: 1)),
                              (key: 'ud_ban_preset_1d', dur: const Duration(days: 1)),
                              (key: 'ud_ban_preset_7d', dur: const Duration(days: 7)),
                              (key: 'ud_ban_preset_30d', dur: const Duration(days: 30)),
                            ])
                              ActionChip(
                                label: Text(context.tr(entry.key)),
                                onPressed: () => setState(() {
                                  _warnedUntil = DateTime.now().add(entry.dur).millisecondsSinceEpoch ~/ 1000;
                                }),
                              ),
                            if (_warnedUntil != null)
                              ActionChip(
                                avatar: const Icon(Icons.clear, size: 16),
                                label: Text(context.tr('ud_ban_clear_time')),
                                onPressed: () => setState(() => _warnedUntil = null),
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
        const SizedBox(height: 12),
        ExpressiveListGroup(
          children: [
            ExpansionTile(
              initiallyExpanded: false,
              title: Text(
                context.tr('ud_quick_actions'),
                style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700),
              ),
              children: [
                Align(
                  alignment: Alignment.centerLeft,
                  child: Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      FilledButton.tonal(
                        onPressed: _busy ? null : () => _runQuick('unlock_all_music'),
                        child: Text(context.tr('ud_qa_unlock_music')),
                      ),
                      FilledButton.tonal(
                        onPressed: _busy ? null : () => _runQuick('unlock_all_characters'),
                        child: Text(context.tr('ud_qa_all_chars')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('max_currency'),
                        child: Text(context.tr('ud_qa_max_currency')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('refill_stamina'),
                        child: Text(context.tr('ud_qa_refill_stamina')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('grant_music_tickets'),
                        child: Text(context.tr('ud_qa_tickets')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('complete_tutorial'),
                        child: Text(context.tr('ud_qa_tutorial')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('refresh_daily'),
                        child: Text(context.tr('ud_qa_refresh_daily')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('max_all_characters'),
                        child: Text(context.tr('ud_qa_max_chars')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('max_all_posters'),
                        child: Text(context.tr('ud_qa_max_posters')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('max_all_accessories'),
                        child: Text(context.tr('ud_qa_max_acc')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('grant_all_cosmetics'),
                        child: Text(context.tr('ud_qa_cosmetics')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('recalc_player_rate'),
                        child: Text(context.tr('ud_qa_recalc_rate')),
                      ),
                      OutlinedButton(
                        onPressed: _busy ? null : () => _runQuick('reset_daily_and_cooldowns'),
                        child: Text(context.tr('ud_qa_cooldowns')),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ],
        ),
        const SizedBox(height: 12),
        ExpressiveHeroCard(
          radius: 24,
          padding: const EdgeInsets.all(16),
          color: cs.errorContainer.withValues(alpha: 0.25),
          child: Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              OutlinedButton.icon(
                onPressed: _busy ? null : () => _confirmResetOrDelete(deleteAccount: false),
                icon: const Icon(Icons.restart_alt),
                label: Text(context.tr('ud_reset_btn')),
              ),
              OutlinedButton.icon(
                style: OutlinedButton.styleFrom(foregroundColor: cs.error),
                onPressed: _busy ? null : () => _confirmResetOrDelete(deleteAccount: true),
                icon: const Icon(Icons.delete_forever),
                label: Text(context.tr('ud_delete_btn')),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _copyableCodeBlock(
    BuildContext context, {
    required String label,
    required String value,
    required IconData icon,
  }) {
    final cs = Theme.of(context).colorScheme;
    return InkWell(
      borderRadius: BorderRadius.circular(16),
      onTap: () async {
        final ok = await copyTextToClipboard(value);
        if (!context.mounted) return;
        _snack(context.tr(ok ? 'common_copied' : 'common_op_failed'));
      },
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
        decoration: BoxDecoration(
          color: cs.surfaceContainerLow,
          borderRadius: BorderRadius.circular(16),
        ),
        child: Row(
          children: [
            Icon(icon, size: 18, color: cs.primary),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.labelSmall?.copyWith(color: cs.onSurfaceVariant),
                  ),
                  const SizedBox(height: 2),
                  Text(
                    value,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      fontFamily: 'monospace',
                      fontSize: 16,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(width: 6),
            Icon(Icons.copy, size: 16, color: cs.onSurfaceVariant),
          ],
        ),
      ),
    );
  }

  Widget _buildScoresTab() {
    final cs = Theme.of(context).colorScheme;
    final filtered = _scoreDiffFilter == null
        ? _scores
        : _scores.where((s) => (s['difficulty'] as num?)?.toInt() == _scoreDiffFilter).toList();
    return ResponsiveBody(
      children: [
        HorizontalFilterBar(
          children: [
            ExpressiveFilterChip(
              label: context.tr('common_all'),
              selected: _scoreDiffFilter == null,
              onSelected: () => setState(() => _scoreDiffFilter = null),
            ),
            for (final e in _kUdDiffNames.entries)
              ExpressiveFilterChip(
                label: e.value,
                selected: _scoreDiffFilter == e.key,
                onSelected: () => setState(() => _scoreDiffFilter = e.key),
              ),
          ],
        ),
        const SizedBox(height: 12),
        if (filtered.isEmpty)
          EmptyStateBox(
            message: context.tr('common_no_records'),
            icon: Icons.music_note_outlined,
          )
        else
          ExpressiveListGroup(
            children: filtered.map((s) {
              final mid = (s['music_id'] as num?)?.toInt() ?? 0;
              final diff = (s['difficulty'] as num?)?.toInt() ?? 0;
              final diffName = _kUdDiffNames[diff] ?? 'Diff $diff';
              final title = (s['music_title'] ?? 'Music #$mid').toString();
              final lv = s['level'] ?? '?';
              final rate = s['notation_rate'] ?? 0;
              final plays = (s['times_completed'] as num?)?.toInt() ?? 0;
              final lamp = (s['clear_lamp'] ?? '').toString();
              return Padding(
                padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                child: Row(
                  children: [
                    if (mid > 0) ...[
                      GameAssetImage.asset(
                        kind: 'jacket',
                        id: mid,
                        baseUrl: widget.bridge.baseUrl,
                        thumbWidth: 96,
                        width: 40,
                        height: 40,
                        borderRadius: 8,
                        fallbackIcon: Icons.music_note,
                        caption: title,
                      ),
                      const SizedBox(width: 12),
                    ],
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            '$title · $diffName Lv.$lv',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: Theme.of(context).textTheme.bodyMedium?.copyWith(fontWeight: FontWeight.w600),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            '${s['score'] ?? ''} · Rate $rate · ${context.trFmt('ud_plays_count', {'n': plays})}',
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
                    if (lamp.isNotEmpty) ...[
                      const SizedBox(width: 8),
                      InlineBadge(
                        label: lamp,
                        backgroundColor: cs.secondaryContainer,
                        foregroundColor: cs.onSecondaryContainer,
                      ),
                    ],
                  ],
                ),
              );
            }).toList(),
          ),
      ],
    );
  }

  Widget _buildPartiesTab() {
    final cs = Theme.of(context).colorScheme;
    if (_parties.isEmpty) {
      return ResponsiveBody(
        children: [
          EmptyStateBox(
            message: context.tr('common_no_records'),
            icon: Icons.groups_outlined,
          ),
        ],
      );
    }
    return ResponsiveBody(
      children: [
        for (int idx = 0; idx < _parties.length; idx++) ...[
          if (idx > 0) const SizedBox(height: 14),
          Builder(
            builder: (context) {
              final p = _parties[idx];
              final slots = (p['slots'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
              final leaderPos = (p['leader_position'] as num?)?.toInt() ?? 1;
              return Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SectionHeader(
                    title: '${p['name'] ?? 'Party #${p['party_id']}'}',
                  ),
                  const SizedBox(height: 8),
                  ExpressiveListGroup(
                    children: slots.map((s) {
                      final pos = (s['position'] as num?)?.toInt() ?? 0;
                      final cMid = (s['character_master_id'] as num?)?.toInt() ?? 0;
                      final pMid = (s['poster_master_id'] as num?)?.toInt() ?? 0;
                      final charName = (s['character_name'] ?? '-').toString();
                      final posterName = (s['poster_name'] ?? '').toString();
                      final accName = (s['accessory_name'] ?? '').toString();
                      final extras = <String>[];
                      if (posterName.isNotEmpty) {
                        extras.add('${context.tr('thing_type_3')}: $posterName (Lv.${s['poster_level'] ?? 1})');
                      }
                      if (accName.isNotEmpty) {
                        extras.add('${context.tr('thing_type_4')}: $accName (Lv.${s['accessory_level'] ?? 1})');
                      }
                      return Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                        child: Row(
                          children: [
                            cMid > 0
                                ? GameAssetImage.asset(
                                    kind: 'character',
                                    id: cMid,
                                    baseUrl: widget.bridge.baseUrl,
                                    thumbWidth: 128,
                                    width: 40,
                                    height: 40,
                                    borderRadius: 10,
                                    fallbackIcon: Icons.person,
                                    caption: charName,
                                  )
                                : CircleAvatar(
                                    radius: 20,
                                    child: Text('$pos', style: const TextStyle(fontSize: 12)),
                                  ),
                            const SizedBox(width: 12),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Row(
                                    children: [
                                      Expanded(
                                        child: Text(
                                          '$charName${s['character_name'] != null ? ' · Lv.${s['character_level'] ?? 1}' : ''}',
                                          maxLines: 1,
                                          overflow: TextOverflow.ellipsis,
                                          style: Theme.of(context).textTheme.bodyMedium?.copyWith(fontWeight: FontWeight.w600),
                                        ),
                                      ),
                                      if (pos == leaderPos) ...[
                                        const SizedBox(width: 8),
                                        InlineBadge(
                                          label: context.tr('ud_leader'),
                                          backgroundColor: cs.primaryContainer,
                                          foregroundColor: cs.onPrimaryContainer,
                                        ),
                                      ],
                                    ],
                                  ),
                                  if (extras.isNotEmpty) ...[
                                    const SizedBox(height: 2),
                                    Text(
                                      extras.join(' · '),
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                                    ),
                                  ],
                                ],
                              ),
                            ),
                            if (pMid > 0) ...[
                              const SizedBox(width: 8),
                              GameAssetImage.asset(
                                kind: 'poster',
                                id: pMid,
                                baseUrl: widget.bridge.baseUrl,
                                thumbWidth: 128,
                                width: 44,
                                height: 32,
                                borderRadius: 6,
                                fallbackIcon: Icons.photo_outlined,
                                caption: posterName,
                              ),
                            ],
                          ],
                        ),
                      );
                    }).toList(),
                  ),
                ],
              );
            },
          ),
        ],
      ],
    );
  }

  Widget _buildInboxTab() {
    final cs = Theme.of(context).colorScheme;
    return ResponsiveBody(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
      children: [
        if (_inbox.isEmpty)
          EmptyStateBox(
            message: context.tr('ud_no_mail'),
            icon: Icons.mark_email_read_outlined,
          )
        else
          ExpressiveListGroup(
            children: _inbox.map((ib) {
              final id = (ib['id'] as num?)?.toInt() ?? 0;
              final tt = (ib['thingType'] as num?)?.toInt() ?? 0;
              final ti = (ib['thingId'] as num?)?.toInt() ?? 0;
              final tq = (ib['thingQuantity'] as num?)?.toInt() ?? 0;
              final claimed = ib['hasReceived'] == true || ib['isReceived'] == true;
              final title = (ib['title'] ?? '').toString();
              final desc = (ib['description'] ?? '').toString();

              return ListTile(
                leading: Icon(
                  claimed ? Icons.drafts_outlined : Icons.mark_email_unread,
                  color: claimed ? cs.onSurfaceVariant : Colors.amber.shade700,
                ),
                title: Text(
                  ti > 0
                      ? '${localizedThingTypeLabel(context, tt)} #$ti × $tq'
                      : '${localizedThingTypeLabel(context, tt)} × $tq',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
                subtitle: Text(
                  '${claimed ? context.tr('ud_mail_claimed') : context.tr('ud_mail_unclaimed')} ${title.isNotEmpty ? '· $title ' : ''}$desc',
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                ),
                trailing: IconButton(
                  tooltip: context.tr('common_delete'),
                  icon: const Icon(Icons.delete_outline),
                  onPressed: () async {
                    await widget.bridge.deleteUserInbox(widget.userId, id);
                    await _loadAll();
                  },
                ),
              );
            }).toList(),
          ),
      ],
    );
  }

  Widget _buildObjectsTab() {
    final cs = Theme.of(context).colorScheme;
    final q = _tableQuery.trim().toLowerCase();
    final filteredRows = q.isEmpty
        ? _rows
        : _rows.where((row) {
            final rowId = (row['id'] as num?)?.toInt() ?? 0;
            final mapping = _masterLookupMap[_selectedType];
            final masterId = mapping != null
                ? ((row[mapping.idField] ?? row['masterId']) as num?)?.toInt()
                : null;
            final masterName = masterId == null ? '' : (_masterNamesCache[_selectedType]?[masterId] ?? '');
            return rowId.toString().contains(q) ||
                masterName.toLowerCase().contains(q) ||
                jsonEncode(row).toLowerCase().contains(q);
          }).toList();

    return ResponsiveBody(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 92),
      children: [
        DropdownButtonFormField<String>(
          initialValue: _selectedType,
          isExpanded: true,
          decoration: InputDecoration(labelText: context.tr('ud_data_table')),
          items: _typeCounts.map((tc) {
            final name = (tc['type_name'] ?? '').toString();
            final cnt = tc['count'] ?? 0;
            return DropdownMenuItem(value: name, child: Text('$name ($cnt)'));
          }).toList(),
          onChanged: (v) {
            if (v != null) _loadTableRows(v);
          },
        ),
        const SizedBox(height: 10),
        ExpressiveSearchField(
          controller: _tableSearchCtrl,
          hintText: context.tr('ud_table_search'),
          onChanged: (v) => setState(() => _tableQuery = v),
        ),
        const SizedBox(height: 12),
        if (_selectedType == null || filteredRows.isEmpty)
          EmptyStateBox(
            message: context.tr('common_no_records'),
            icon: Icons.table_rows_outlined,
          )
        else
          ExpressiveListGroup(
            children: filteredRows.take(200).map((row) {
              final rowId = (row['id'] as num?)?.toInt() ?? 0;
              final mapping = _masterLookupMap[_selectedType];
              final masterId = mapping != null
                  ? ((row[mapping.idField] ?? row['masterId']) as num?)?.toInt()
                  : null;
              final masterName = masterId == null
                  ? null
                  : (_masterNamesCache[_selectedType]?[masterId]);
              final titleText = masterName != null
                  ? '#$rowId · $masterName (#$masterId)'
                  : '#$rowId';
              final thumbKind = _objectThumbKind(_selectedType);
              final preview = jsonEncode(row);
              return Padding(
                padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
                child: Row(
                  children: [
                    if (thumbKind != null && masterId != null && masterId > 0) ...[
                      GameAssetImage.asset(
                        kind: thumbKind,
                        id: masterId,
                        baseUrl: widget.bridge.baseUrl,
                        thumbWidth: 96,
                        width: 40,
                        height: 40,
                        borderRadius: 8,
                        caption: titleText,
                      ),
                      const SizedBox(width: 12),
                    ],
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            titleText,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: Theme.of(context).textTheme.bodyMedium?.copyWith(fontWeight: FontWeight.w600),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            preview,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontFamily: 'monospace',
                              fontSize: 11,
                              color: cs.onSurfaceVariant,
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(width: 4),
                    IconButton(
                      visualDensity: VisualDensity.compact,
                      icon: const Icon(Icons.edit, size: 18),
                      onPressed: () => _openJsonRowEditor(_selectedType!, row),
                    ),
                    IconButton(
                      visualDensity: VisualDensity.compact,
                      icon: const Icon(Icons.delete_outline, size: 18),
                      onPressed: () async {
                        await widget.bridge.deleteUserObject(widget.userId, _selectedType!, rowId);
                        await _loadTableRows(_selectedType!);
                      },
                    ),
                  ],
                ),
              );
            }).toList(),
          ),
      ],
    );
  }

  Widget _buildExportTab() {
    final jsonUrl = widget.bridge.userExportUrl(widget.userId, format: 'json');
    final zipUrl = widget.bridge.userExportUrl(widget.userId, format: 'zip');
    return ResponsiveBody(
      children: [
        ExpressiveHeroCard(
          radius: 24,
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(context.tr('ud_export_save'), style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700)),
              const SizedBox(height: 12),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  FilledButton.icon(
                    onPressed: _busy ? null : () => _exportUser('json'),
                    icon: const Icon(Icons.ios_share),
                    label: const Text('JSON'),
                  ),
                  FilledButton.tonalIcon(
                    onPressed: _busy ? null : () => _exportUser('zip'),
                    icon: const Icon(Icons.folder_zip),
                    label: const Text('ZIP'),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              ListTile(
                contentPadding: EdgeInsets.zero,
                title: const Text('JSON URL'),
                subtitle: Text(jsonUrl, maxLines: 2, overflow: TextOverflow.ellipsis),
                trailing: IconButton(
                  icon: const Icon(Icons.copy),
                  onPressed: () async {
                    final ok = await copyTextToClipboard(jsonUrl);
                    if (!mounted) return;
                    _snack(context.tr(ok ? 'common_copied' : 'common_op_failed'));
                  },
                ),
              ),
              ListTile(
                contentPadding: EdgeInsets.zero,
                title: const Text('ZIP URL'),
                subtitle: Text(zipUrl, maxLines: 2, overflow: TextOverflow.ellipsis),
                trailing: IconButton(
                  icon: const Icon(Icons.copy),
                  onPressed: () async {
                    final ok = await copyTextToClipboard(zipUrl);
                    if (!mounted) return;
                    _snack(context.tr(ok ? 'common_copied' : 'common_op_failed'));
                  },
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        ExpressiveHeroCard(
          radius: 24,
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
                Text(context.tr('ud_overwrite_restore'), style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700)),
                const SizedBox(height: 10),
                TextField(
                  controller: _importJsonCtrl,
                  maxLines: 8,
                  style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
                  decoration: const InputDecoration(hintText: 'sod_user_*.json'),
                ),
                const SizedBox(height: 12),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    OutlinedButton.icon(
                      onPressed: () async {
                        final picked = await widget.bridge.pickSystemFile();
                        if (picked != null && mounted) {
                          _importJsonCtrl.text = const Utf8Decoder(allowMalformed: true).convert(picked.bytes);
                        }
                      },
                      icon: const Icon(Icons.folder_open),
                      label: Text(context.tr('common_file')),
                    ),
                    OutlinedButton.icon(
                      onPressed: () async {
                        final data = await Clipboard.getData('text/plain');
                        if (data?.text != null) _importJsonCtrl.text = data!.text!;
                      },
                      icon: const Icon(Icons.paste),
                      label: Text(context.tr('common_paste')),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                SizedBox(
                  width: double.infinity,
                  child: FilledButton(
                    onPressed: _busy
                        ? null
                        : () async {
                            final raw = _importJsonCtrl.text.trim();
                            if (raw.isEmpty) return;
                            final res = await widget.bridge.importUserJson(
                              raw,
                              mode: 'overwrite',
                              targetUserId: widget.userId,
                            );
                            if (!mounted) return;
                            if (res?['ok'] == true) {
                              _snack(context.tr('ud_restored'));
                              await _loadAll();
                            } else {
                              _snack('${context.tr('common_failed')}: ${res?['error'] ?? ''}');
                            }
                          },
                    child: Text(context.tr('ud_restore_btn')),
                  ),
                ),
              ],
            ),
          ),
      ],
    );
  }

  Widget _buildChartsTab() {
    final cs = Theme.of(context).colorScheme;
    final grouped = <int, List<Map<String, dynamic>>>{};
    final order = <int>[];
    for (final c in _submittedCharts) {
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

    return ResponsiveBody(
      children: [
        SectionHeader(
          title: context.trFmt('chart_submitted_songs', {'n': songGroups.length}),
        ),
        const SizedBox(height: 10),
        if (songGroups.isEmpty)
          EmptyStateBox(
            message: context.tr('chart_no_submitted'),
            icon: Icons.music_note_outlined,
          )
        else
          ExpressiveListGroup(
            children: songGroups.map((chartsInSong) {
              final first = chartsInSong.first;
              final mid = (first['music_id'] as num?)?.toInt() ?? 0;
              final title = (first['title'] ?? 'Song #$mid').toString();
              final composer = (first['composer'] ?? '').toString();
              final hasAudio = chartsInSong.any(
                (c) =>
                    c['has_audio'] == true ||
                    (c['audio_status'] ?? 'none').toString() == 'converted',
              );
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
                          width: 52,
                          height: 52,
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
                                ].join(' · '),
                                style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                              ),
                            ],
                          ),
                        ),
                        if (hasAudio)
                          InlineBadge(
                            icon: Icons.audiotrack_outlined,
                            label: context.tr('chart_has_audio'),
                          ),
                      ],
                    ),
                    const SizedBox(height: 10),
                    ExpressiveListGroup(
                      itemColor: cs.surfaceContainer,
                      children: chartsInSong.map((c) {
                        final cid = (c['id'] as num?)?.toInt() ?? 0;
                        final diff = (c['difficulty'] as num?)?.toInt() ?? 4;
                        final dName = _kUdDiffNames[diff] ?? 'D$diff';
                        final status = (c['approval_status'] ?? 'approved').toString();
                        final enabled = c['enabled'] == true;
                        final isPending = status == 'pending';
                        return Padding(
                          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Row(
                                children: [
                                  Expanded(
                                    child: Wrap(
                                      spacing: 8,
                                      runSpacing: 4,
                                      crossAxisAlignment: WrapCrossAlignment.center,
                                      children: [
                                        Text(
                                          '$dName Lv.${c['level'] ?? '?'} · ${c['note_count'] ?? 0} notes',
                                          style: const TextStyle(fontWeight: FontWeight.w600),
                                        ),
                                        InlineBadge(
                                          label: status,
                                          backgroundColor: status == 'approved'
                                              ? cs.primaryContainer
                                              : (status == 'rejected' ? cs.errorContainer : cs.surfaceContainerHigh),
                                          foregroundColor: status == 'approved'
                                              ? cs.onPrimaryContainer
                                              : (status == 'rejected' ? cs.onErrorContainer : cs.onSurfaceVariant),
                                        ),
                                      ],
                                    ),
                                  ),
                                  Switch(
                                    value: enabled,
                                    onChanged: (v) async {
                                      await widget.bridge.toggleCustomChart(cid, v);
                                      await _loadAll();
                                    },
                                  ),
                                ],
                              ),
                              if (isPending || status == 'rejected') ...[
                                const SizedBox(height: 6),
                                Wrap(
                                  spacing: 8,
                                  runSpacing: 6,
                                  children: [
                                    FilledButton.tonalIcon(
                                      onPressed: () async {
                                        final okMsg = context.tr('content_approved');
                                        final failMsg = context.tr('common_op_failed');
                                        final ok = await widget.bridge.approveCustomChart(cid);
                                        if (!mounted) return;
                                        _snack(ok ? okMsg : failMsg);
                                        await _loadAll();
                                      },
                                      icon: const Icon(Icons.check, size: 16),
                                      label: Text(context.tr('content_approve')),
                                    ),
                                    if (isPending)
                                      OutlinedButton.icon(
                                        onPressed: () async {
                                          final rejMsg = context.tr('content_rejected');
                                          final failMsg = context.tr('common_op_failed');
                                          final ok = await widget.bridge.rejectCustomChart(cid);
                                          if (!mounted) return;
                                          _snack(ok ? rejMsg : failMsg);
                                          await _loadAll();
                                        },
                                        icon: const Icon(Icons.close, size: 16),
                                        label: Text(context.tr('content_reject')),
                                      ),
                                    OutlinedButton.icon(
                                      onPressed: () async {
                                        await widget.bridge.deleteCustomChart(cid);
                                        await _loadAll();
                                      },
                                      icon: const Icon(Icons.delete_outline, size: 16),
                                      label: Text(context.tr('common_delete')),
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
            }).toList(),
          ),
      ],
    );
  }
}

class _JsonRowEditorPage extends StatefulWidget {
  final SodBridge bridge;
  final int userId;
  final String typeName;
  final Map<String, dynamic>? row;
  const _JsonRowEditorPage({
    required this.bridge,
    required this.userId,
    required this.typeName,
    this.row,
  });

  @override
  State<_JsonRowEditorPage> createState() => _JsonRowEditorPageState();
}

class _JsonRowEditorPageState extends State<_JsonRowEditorPage> {
  late final TextEditingController _ctrl;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    final pretty = const JsonEncoder.withIndent('  ').convert(
      widget.row ?? <String, dynamic>{'userId': widget.userId},
    );
    _ctrl = TextEditingController(text: pretty);
  }

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    try {
      final parsed = jsonDecode(_ctrl.text) as Map<String, dynamic>;
      setState(() => _saving = true);
      final ok = await widget.bridge.upsertUserObject(widget.userId, widget.typeName, parsed);
      if (!mounted) return;
      setState(() => _saving = false);
      if (ok) {
        Navigator.of(context).pop(true);
      } else {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(context.tr('common_save_failed'))));
      }
    } catch (e) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(context.trFmt('ud_json_err', {'err': e}))));
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: Text(widget.typeName)),
      body: ResponsiveBody(
        child: TextField(
          controller: _ctrl,
          maxLines: null,
          expands: true,
          textAlignVertical: TextAlignVertical.top,
          style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
        ),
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
                  onPressed: _saving ? null : _save,
                  child: Text(_saving ? context.tr('common_saving') : context.tr('common_save')),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
