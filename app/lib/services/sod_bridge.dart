import 'dart:async';
import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:http/http.dart' as http;
import 'file_picker_stub.dart';
import 'file_picker_stub.dart' if (dart.library.io) 'file_picker_io.dart' as io_file;
import 'file_picker_stub.dart' if (dart.library.js_interop) 'file_picker_web.dart' as web_file;
import 'player_storage_stub.dart'
    if (dart.library.js_interop) 'player_storage_web.dart' as storage;
import 'web_download_stub.dart' if (dart.library.js_interop) 'web_download_web.dart';

export 'file_picker_stub.dart' show PickedFileData;

class SodBridge {
  static const MethodChannel _vpnChannel =
      MethodChannel('host.hoshino.sirius.mobileserver/vpn');
  static const MethodChannel _liveChannel =
      MethodChannel('host.hoshino.sirius.mobileserver/live_activity');

  static const String _webJwtStorageKey = 'sirius_web_jwt';
  static const String _adminTokenStorageKey = 'sirius_admin_token';

  int adminPort = 18080;
  String? customBaseUrl;
  String _adminToken = '';

  SodBridge() {
    if (kIsWeb) {
      _adminToken = storage.readWebStorage(_adminTokenStorageKey)?.trim() ?? '';
    }
  }

  String get adminToken => _adminToken;

  set adminToken(String value) {
    final trimmed = value.trim();
    _adminToken = trimmed;
    if (kIsWeb) {
      if (trimmed.isEmpty) {
        storage.removeWebStorage(_adminTokenStorageKey);
      } else {
        storage.writeWebStorage(_adminTokenStorageKey, trimmed);
      }
    }
  }

  String? get _effectiveWebJwt {
    if (!kIsWeb) return null;
    final saved = storage.readWebStorage(_webJwtStorageKey)?.trim() ?? '';
    return saved.isEmpty ? null : saved;
  }

  bool get hasStoredWebJwt => _effectiveWebJwt != null;

  void clearAdminAuth() {
    adminToken = '';
    if (kIsWeb) {
      storage.removeWebStorage(_webJwtStorageKey);
    }
  }

  String get baseUrl {
    final custom = customBaseUrl?.trim() ?? '';
    if (custom.isNotEmpty) {
      return custom.endsWith('/') ? custom.substring(0, custom.length - 1) : custom;
    }
    if (kIsWeb) {
      final origin = Uri.base.origin;
      if (origin.startsWith('http://') || origin.startsWith('https://')) {
        return origin;
      }
    }
    return 'http://127.0.0.1:$adminPort';
  }

  bool get isNativeMobile => !kIsWeb;

  Map<String, String> _headers({bool jsonBody = false}) {
    final map = <String, String>{};
    if (jsonBody) {
      map['Content-Type'] = 'application/json';
    }
    final tok = adminToken.trim();
    if (tok.isNotEmpty) {
      map['X-Admin-Token'] = tok;
    } else {
      final jwt = _effectiveWebJwt;
      if (jwt != null) {
        map['Authorization'] = 'Bearer $jwt';
      }
    }
    return map;
  }

  String _withToken(String url) {
    final tok = adminToken.trim();
    final effective = tok.isNotEmpty ? tok : (_effectiveWebJwt ?? '');
    if (effective.isEmpty) return url;
    final sep = url.contains('?') ? '&' : '?';
    return '$url${sep}token=${Uri.encodeQueryComponent(effective)}';
  }

  void openDownloadUrl(String url) {
    if (kIsWeb) {
      openBrowserUrl(_withToken(url));
    }
  }

  Future<bool> startVpn() async {
    if (kIsWeb) return false;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('startVpn');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> stopVpn() async {
    if (kIsWeb) return false;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('stopVpn');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> isVpnRunning() async {
    if (kIsWeb) return false;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('isVpnRunning');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<String> getLastVpnError() async {
    if (kIsWeb) return '';
    try {
      final res = await _vpnChannel.invokeMethod<String>('getLastVpnError');
      return (res ?? '').trim();
    } catch (_) {
      return '';
    }
  }

  Future<Map<String, dynamic>?> fetchPermissionStatus() async {
    if (kIsWeb || defaultTargetPlatform != TargetPlatform.android) return null;
    try {
      final res = await _vpnChannel.invokeMethod<dynamic>('getPermissionStatus');
      if (res is Map) {
        return Map<String, dynamic>.from(res);
      }
    } catch (_) {}
    return null;
  }

  Future<bool> requestNotificationsPermission() async {
    if (kIsWeb || defaultTargetPlatform != TargetPlatform.android) return true;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('requestNotificationsPermission');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> requestVpnPermission() async {
    if (kIsWeb || defaultTargetPlatform != TargetPlatform.android) return true;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('requestVpnPermission');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> openLiveUpdatesSettings() async {
    if (kIsWeb || defaultTargetPlatform != TargetPlatform.android) return false;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('openLiveUpdatesSettings');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> startLocalServer() async {
    if (kIsWeb) return false;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('startServer');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<bool> stopLocalServer() async {
    if (kIsWeb) return false;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('stopServer');
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<void> updateLiveActivity(Map<String, dynamic> status) async {
    if (kIsWeb) return;
    final telemetry = (status['telemetry'] as Map<String, dynamic>?) ?? {};
    final args = {
      'vpnRunning': status['vpn_running'] ?? false,
      'serverRunning': status['server_running'] ?? false,
      'lanEnabled': telemetry['lan_dns_running'] ?? false,
      'lanAddress':
          '${telemetry['lan_ip'] ?? ''}:${telemetry['lan_dns_port'] ?? 0}',
      'currentAsset': telemetry['current_asset'] ?? '',
      'progress': (telemetry['current_asset_progress'] ?? 0.0) * 1.0,
      'sourceKind': telemetry['current_source_kind'] ?? '',
      'bytesPerSec': telemetry['bytes_per_sec'] ?? 0,
      'apiRequests': telemetry['api_requests'] ?? 0,
      'dnsIntercepted': telemetry['dns_intercepted'] ?? 0,
      'cacheHits': telemetry['cache_hits'] ?? 0,
    };
    try {
      if (defaultTargetPlatform == TargetPlatform.iOS) {
        await _liveChannel.invokeMethod('updateLiveActivity', args);
      } else if (defaultTargetPlatform == TargetPlatform.android) {
        await _vpnChannel.invokeMethod('updateLiveNotification', args);
      }
    } catch (_) {}
  }

  Future<void> endLiveActivity() async {
    if (kIsWeb) return;
    try {
      if (defaultTargetPlatform == TargetPlatform.iOS) {
        await _liveChannel.invokeMethod('endLiveActivity');
      }
    } catch (_) {}
  }

  Future<Map<String, dynamic>?> fetchStatus() async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/status'), headers: _headers())
          .timeout(const Duration(seconds: 2));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
      if (resp.statusCode == 401) {
        return {'unauthorized': true};
      }
    } catch (_) {
      if (!kIsWeb) {
        try {
          final raw = await _vpnChannel.invokeMethod<String>('getStatusJson');
          if (raw != null && raw.isNotEmpty) {
            return jsonDecode(raw) as Map<String, dynamic>;
          }
        } catch (_) {}
      }
    }
    return null;
  }

  Future<Map<String, dynamic>?> fetchConfig() async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/config'), headers: _headers())
          .timeout(const Duration(seconds: 2));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<bool> saveConfig(Map<String, dynamic> config) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/config'),
            headers: _headers(jsonBody: true),
            body: jsonEncode(config),
          )
          .timeout(const Duration(seconds: 15));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<Map<String, dynamic>> testEmailConfig(String toEmail) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/email/test'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({'to_email': toEmail.trim()}),
          )
          .timeout(const Duration(seconds: 25));
      final decoded = jsonDecode(resp.body);
      if (decoded is Map<String, dynamic>) return decoded;
      return {'ok': resp.statusCode == 200, 'error': 'HTTP ${resp.statusCode}'};
    } catch (e) {
      return {'ok': false, 'error': e.toString()};
    }
  }

  Future<bool> triggerAssetSync() async {
    try {
      final resp = await http
          .post(Uri.parse('$baseUrl/_sod/assets/sync'), headers: _headers())
          .timeout(const Duration(seconds: 3));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<bool> triggerCatalogPrebuild() async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/assets/prebuild-catalog'),
            headers: _headers(),
          )
          .timeout(const Duration(seconds: 3));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<bool> clearCache() async {
    try {
      final resp = await http
          .post(Uri.parse('$baseUrl/_sod/assets/cache/clear'), headers: _headers())
          .timeout(const Duration(seconds: 5));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<List<Map<String, dynamic>>> fetchLogs({
    String category = 'all',
    int sinceId = 0,
  }) async {
    try {
      final resp = await http
          .get(
            Uri.parse('$baseUrl/_sod/logs?category=$category&since_id=$sinceId'),
            headers: _headers(),
          )
          .timeout(const Duration(seconds: 2));
      if (resp.statusCode == 200) {
        final map = jsonDecode(resp.body) as Map<String, dynamic>;
        final list = map['logs'] as List<dynamic>? ?? [];
        return list.cast<Map<String, dynamic>>();
      }
    } catch (_) {}
    return [];
  }

  Future<void> clearLogs() async {
    try {
      await http.post(Uri.parse('$baseUrl/_sod/logs/clear'), headers: _headers());
    } catch (_) {}
  }

  // ---- 用户维护 / 邮件礼品 / 乐曲全解 / 数据导出 ----

  String userExportUrl(int userId, {String format = 'json'}) =>
      _withToken('$baseUrl/_sod/users/$userId/export?format=$format');

  String fullExportUrl({String format = 'zip'}) =>
      _withToken('$baseUrl/_sod/export/all?format=$format');

  String exportDownloadUrl(String filename) =>
      _withToken('$baseUrl/_sod/exports/${Uri.encodeComponent(filename)}');

  String dbExportUrl() => _withToken('$baseUrl/_sod/db/export');

  Future<PickedFileData?> pickSystemFile() async {
    if (kIsWeb) {
      return web_file.pickWebFile();
    }
    try {
      final res = await _vpnChannel.invokeMethod<Map<Object?, Object?>>('pickFile');
      if (res == null) return null;
      final name = (res['name'] ?? 'file').toString();
      final path = (res['path'] ?? '').toString();
      if (path.isEmpty) return null;
      final bytes = await io_file.readLocalFileBytes(path);
      if (bytes == null) return null;
      return PickedFileData(name: name, bytes: bytes);
    } catch (_) {
      return null;
    }
  }

  Future<Map<String, dynamic>?> importSqliteDb(Uint8List bytes) async {
    try {
      final headers = _headers();
      headers['Content-Type'] = 'application/octet-stream';
      final resp = await http
          .post(Uri.parse('$baseUrl/_sod/db/import'), headers: headers, body: bytes)
          .timeout(const Duration(seconds: 30));
      return jsonDecode(resp.body) as Map<String, dynamic>;
    } catch (_) {
      return null;
    }
  }

  Future<bool> shareFile(String path, {String mimeType = 'application/octet-stream'}) async {
    if (kIsWeb) return false;
    try {
      final res = await _vpnChannel.invokeMethod<bool>('shareFile', {
        'path': path,
        'mimeType': mimeType,
      });
      return res ?? false;
    } catch (_) {
      return false;
    }
  }

  Future<List<Map<String, dynamic>>> fetchUsers() async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/users'), headers: _headers())
          .timeout(const Duration(seconds: 3));
      if (resp.statusCode == 200) {
        final map = jsonDecode(resp.body) as Map<String, dynamic>;
        final list = map['users'] as List<dynamic>? ?? [];
        return list.cast<Map<String, dynamic>>();
      }
    } catch (_) {}
    return [];
  }

  Future<Map<String, dynamic>?> createUser(String name) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({'name': name}),
          )
          .timeout(const Duration(seconds: 4));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>?> fetchUserDetail(int userId) async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/users/$userId'), headers: _headers())
          .timeout(const Duration(seconds: 3));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<bool> updateUser(int userId, Map<String, dynamic> fields) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users/$userId/update'),
            headers: _headers(jsonBody: true),
            body: jsonEncode(fields),
          )
          .timeout(const Duration(seconds: 4));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<bool> deleteUser(int userId) async {
    try {
      final resp = await http
          .delete(Uri.parse('$baseUrl/_sod/users/$userId'), headers: _headers())
          .timeout(const Duration(seconds: 4));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<Map<String, dynamic>?> runUserQuickAction(int userId, String action) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users/$userId/quick-action'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({'action': action}),
          )
          .timeout(const Duration(seconds: 8));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>?> unlockAllMusicForUser(
    int userId, {
    bool unlockDifficulties = true,
    bool unlockVideos = true,
  }) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users/$userId/unlock-all-music'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({
              'unlock_difficulties': unlockDifficulties,
              'unlock_videos': unlockVideos,
            }),
          )
          .timeout(const Duration(seconds: 8));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>?> unlockAllMusicForAll({
    bool unlockDifficulties = true,
    bool unlockVideos = true,
  }) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users/unlock-all-music-all'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({
              'unlock_difficulties': unlockDifficulties,
              'unlock_videos': unlockVideos,
            }),
          )
          .timeout(const Duration(seconds: 10));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<List<Map<String, dynamic>>> fetchUserInbox(int userId) async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/users/$userId/inbox'), headers: _headers())
          .timeout(const Duration(seconds: 3));
      if (resp.statusCode == 200) {
        final map = jsonDecode(resp.body) as Map<String, dynamic>;
        final list = map['items'] as List<dynamic>? ?? [];
        return list.cast<Map<String, dynamic>>();
      }
    } catch (_) {}
    return [];
  }

  Future<Map<String, dynamic>?> sendUserMail(
    int userId, {
    required List<Map<String, dynamic>> items,
    String? title,
    String? description,
    int expireDays = 30,
    bool direct = false,
  }) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users/$userId/mail'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({
              'items': items,
              'title': title,
              'description': description,
              'expire_days': expireDays,
              'direct': direct,
            }),
          )
          .timeout(const Duration(seconds: 5));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>?> broadcastMail({
    required List<Map<String, dynamic>> items,
    String? title,
    String? description,
    int expireDays = 30,
    bool direct = false,
  }) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users/broadcast-mail'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({
              'items': items,
              'title': title,
              'description': description,
              'expire_days': expireDays,
              'direct': direct,
            }),
          )
          .timeout(const Duration(seconds: 8));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<bool> deleteUserInbox(int userId, int inboxId) async {
    try {
      final resp = await http
          .delete(
            Uri.parse('$baseUrl/_sod/users/$userId/inbox/$inboxId'),
            headers: _headers(),
          )
          .timeout(const Duration(seconds: 3));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<List<Map<String, dynamic>>> fetchUserObjects(
    int userId,
    String typeName,
  ) async {
    try {
      final resp = await http
          .get(
            Uri.parse('$baseUrl/_sod/users/$userId/objects/${Uri.encodeComponent(typeName)}'),
            headers: _headers(),
          )
          .timeout(const Duration(seconds: 4));
      if (resp.statusCode == 200) {
        final map = jsonDecode(resp.body) as Map<String, dynamic>;
        final list = map['rows'] as List<dynamic>? ?? [];
        return list.cast<Map<String, dynamic>>();
      }
    } catch (_) {}
    return [];
  }

  Future<bool> upsertUserObject(
    int userId,
    String typeName,
    Map<String, dynamic> row,
  ) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users/$userId/objects/${Uri.encodeComponent(typeName)}'),
            headers: _headers(jsonBody: true),
            body: jsonEncode(row),
          )
          .timeout(const Duration(seconds: 4));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<bool> deleteUserObject(int userId, String typeName, int rowId) async {
    try {
      final resp = await http
          .delete(
            Uri.parse('$baseUrl/_sod/users/$userId/objects/${Uri.encodeComponent(typeName)}/$rowId'),
            headers: _headers(),
          )
          .timeout(const Duration(seconds: 3));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<Map<String, dynamic>?> exportUserToDisk(
    int userId, {
    String format = 'json',
  }) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/users/$userId/export-to-disk'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({'format': format}),
          )
          .timeout(const Duration(seconds: 8));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>?> exportAllToDisk({String format = 'zip'}) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/export/all-to-disk'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({'format': format}),
          )
          .timeout(const Duration(seconds: 12));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<List<Map<String, dynamic>>> listExports() async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/exports'), headers: _headers())
          .timeout(const Duration(seconds: 3));
      if (resp.statusCode == 200) {
        final map = jsonDecode(resp.body) as Map<String, dynamic>;
        final list = map['files'] as List<dynamic>? ?? [];
        return list.cast<Map<String, dynamic>>();
      }
    } catch (_) {}
    return [];
  }

  Future<bool> deleteExport(String filename) async {
    try {
      final resp = await http
          .delete(
            Uri.parse('$baseUrl/_sod/exports/${Uri.encodeComponent(filename)}'),
            headers: _headers(),
          )
          .timeout(const Duration(seconds: 3));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<Map<String, dynamic>?> importUserJson(
    String rawJson, {
    String mode = 'new',
    int? targetUserId,
  }) async {
    try {
      final uri = mode == 'overwrite' && targetUserId != null
          ? Uri.parse('$baseUrl/_sod/users/import?mode=overwrite&target_user_id=$targetUserId')
          : Uri.parse('$baseUrl/_sod/users/import?mode=new');
      final resp = await http
          .post(uri, headers: _headers(jsonBody: true), body: rawJson)
          .timeout(const Duration(seconds: 10));
      return jsonDecode(resp.body) as Map<String, dynamic>;
    } catch (_) {
      return null;
    }
  }

  // ---- 自制谱下发 / 自定义活动 ----

  Future<List<Map<String, dynamic>>> fetchCustomCharts({int? authorWebUserId}) async {
    try {
      final qs = authorWebUserId != null ? '?author_web_user_id=$authorWebUserId' : '';
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/custom-charts$qs'), headers: _headers())
          .timeout(const Duration(seconds: 3));
      if (resp.statusCode == 200) {
        final map = jsonDecode(resp.body) as Map<String, dynamic>;
        final list = map['charts'] as List<dynamic>? ?? [];
        return list.cast<Map<String, dynamic>>();
      }
    } catch (_) {}
    return [];
  }

  Future<Map<String, dynamic>?> saveCustomChart(Map<String, dynamic> payload) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/custom-charts'),
            headers: _headers(jsonBody: true),
            body: jsonEncode(payload),
          )
          .timeout(const Duration(seconds: 30));
      return jsonDecode(resp.body) as Map<String, dynamic>;
    } catch (_) {
      return null;
    }
  }

  Future<bool> toggleCustomChart(int id, bool enabled) async {
    try {
      final resp = await http
          .patch(
            Uri.parse('$baseUrl/_sod/custom-charts/$id/toggle'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({'enabled': enabled}),
          )
          .timeout(const Duration(seconds: 3));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<Map<String, dynamic>?> previewCustomChart(int id) async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/custom-charts/$id/preview'), headers: _headers())
          .timeout(const Duration(seconds: 4));
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
    } catch (_) {}
    return null;
  }

  Future<bool> deleteCustomChart(int id) async {
    try {
      final resp = await http
          .delete(Uri.parse('$baseUrl/_sod/custom-charts/$id'), headers: _headers())
          .timeout(const Duration(seconds: 4));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<List<Map<String, dynamic>>> fetchCustomEvents() async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/custom-events'), headers: _headers())
          .timeout(const Duration(seconds: 3));
      if (resp.statusCode == 200) {
        final map = jsonDecode(resp.body) as Map<String, dynamic>;
        final list = map['events'] as List<dynamic>? ?? [];
        return list.cast<Map<String, dynamic>>();
      }
    } catch (_) {}
    return [];
  }

  Future<Map<String, dynamic>?> saveCustomEvent(Map<String, dynamic> payload) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/custom-events'),
            headers: _headers(jsonBody: true),
            body: jsonEncode(payload),
          )
          .timeout(const Duration(seconds: 5));
      return jsonDecode(resp.body) as Map<String, dynamic>;
    } catch (_) {
      return null;
    }
  }

  Future<bool> toggleCustomEvent(int eventId, bool enabled) async {
    try {
      final resp = await http
          .patch(
            Uri.parse('$baseUrl/_sod/custom-events/$eventId/toggle'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({'enabled': enabled}),
          )
          .timeout(const Duration(seconds: 3));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<bool> deleteCustomEvent(int eventId) async {
    try {
      final resp = await http
          .delete(Uri.parse('$baseUrl/_sod/custom-events/$eventId'), headers: _headers())
          .timeout(const Duration(seconds: 4));
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  Future<List<Map<String, dynamic>>> fetchEventLeaderboard(int eventId) async {
    try {
      final resp = await http
          .get(
            Uri.parse('$baseUrl/_sod/custom-events/$eventId/leaderboard'),
            headers: _headers(),
          )
          .timeout(const Duration(seconds: 3));
      if (resp.statusCode == 200) {
        final map = jsonDecode(resp.body) as Map<String, dynamic>;
        final list = map['leaderboard'] as List<dynamic>? ?? [];
        return list.cast<Map<String, dynamic>>();
      }
    } catch (_) {}
    return [];
  }

  Future<Map<String, dynamic>?> grantEventPoints(
    int eventId,
    int userId,
    int points,
  ) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/custom-events/$eventId/grant-points'),
            headers: _headers(jsonBody: true),
            body: jsonEncode({'user_id': userId, 'points': points}),
          )
          .timeout(const Duration(seconds: 4));
      return jsonDecode(resp.body) as Map<String, dynamic>;
    } catch (_) {
      return null;
    }
  }

  Future<Map<String, dynamic>?> distributeEventRanking(int eventId) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_sod/custom-events/$eventId/distribute-ranking'),
            headers: _headers(),
          )
          .timeout(const Duration(seconds: 6));
      return jsonDecode(resp.body) as Map<String, dynamic>;
    } catch (_) {
      return null;
    }
  }

  // ---- 通用 JSON 请求辅助 ----

  Future<Map<String, dynamic>?> _getJson(String path, {Duration timeout = const Duration(seconds: 4)}) async {
    try {
      final resp = await http.get(Uri.parse('$baseUrl$path'), headers: _headers()).timeout(timeout);
      if (resp.statusCode == 200) {
        return jsonDecode(resp.body) as Map<String, dynamic>;
      }
      final body = jsonDecode(resp.body);
      if (body is Map<String, dynamic>) return body;
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>?> _postJson(
    String path,
    Map<String, dynamic> payload, {
    Duration timeout = const Duration(seconds: 6),
  }) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl$path'),
            headers: _headers(jsonBody: true),
            body: jsonEncode(payload),
          )
          .timeout(timeout);
      final body = jsonDecode(resp.body);
      if (body is Map<String, dynamic>) return body;
      return {'ok': resp.statusCode == 200};
    } catch (_) {
      return null;
    }
  }

  Future<bool> _deletePath(String path, {Duration timeout = const Duration(seconds: 4)}) async {
    try {
      final resp = await http.delete(Uri.parse('$baseUrl$path'), headers: _headers()).timeout(timeout);
      return resp.statusCode == 200;
    } catch (_) {
      return false;
    }
  }

  // ---- 自制谱审核 ----

  Future<bool> approveCustomChart(int id) async {
    final res = await _postJson('/_sod/custom-charts/$id/approve', {});
    return res?['ok'] == true;
  }

  Future<bool> rejectCustomChart(int id) async {
    final res = await _postJson('/_sod/custom-charts/$id/reject', {});
    return res?['ok'] == true;
  }

  String customChartRawUrl(int id) =>
      _withToken('$baseUrl/_sod/custom-charts/$id/raw');

  String customChartAudioUrl(int id, {String kind = 'source'}) =>
      _withToken('$baseUrl/_sod/custom-charts/$id/audio?kind=$kind');

  Future<Map<String, dynamic>?> reconvertCustomChartAudio(int id) =>
      _postJson('/_sod/custom-charts/$id/convert-audio', {}, timeout: const Duration(seconds: 25));

  // ---- 公告 / 签到 / CDKey / WebShop / 静态图床 ----

  Future<List<Map<String, dynamic>>> fetchAnnouncements() async {
    final map = await _getJson('/_sod/announcements');
    final list = map?['announcements'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>?> saveAnnouncement(Map<String, dynamic> payload) =>
      _postJson('/_sod/announcements', payload);

  Future<bool> deleteAnnouncement(int id) => _deletePath('/_sod/announcements/$id');

  Future<List<Map<String, dynamic>>> fetchLoginBonuses() async {
    final map = await _getJson('/_sod/login-bonuses');
    final list = map?['login_bonuses'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>?> saveLoginBonus(Map<String, dynamic> payload) =>
      _postJson('/_sod/login-bonuses', payload);

  Future<bool> deleteLoginBonus(int id) => _deletePath('/_sod/login-bonuses/$id');

  Future<List<Map<String, dynamic>>> fetchCdkeys() async {
    final map = await _getJson('/_sod/cdkeys');
    final list = map?['cdkeys'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>?> saveCdkey(Map<String, dynamic> payload) =>
      _postJson('/_sod/cdkeys', payload);

  Future<bool> deleteCdkey(String code) =>
      _deletePath('/_sod/cdkeys/${Uri.encodeComponent(code)}');

  Future<List<Map<String, dynamic>>> fetchWebShopOffers() async {
    final map = await _getJson('/_sod/web-shop');
    final list = map?['offers'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>?> saveWebShopOffer(Map<String, dynamic> payload) =>
      _postJson('/_sod/web-shop', payload);

  Future<bool> deleteWebShopOffer(int id) => _deletePath('/_sod/web-shop/$id');

  Future<List<Map<String, dynamic>>> fetchStaticMedia() async {
    final map = await _getJson('/_sod/static-media');
    final list = map?['files'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>?> uploadStaticMedia({
    required String name,
    required Uint8List bytes,
  }) =>
      _postJson(
        '/_sod/static-media',
        {'name': name, 'data_base64': base64Encode(bytes)},
        timeout: const Duration(seconds: 60),
      );

  Future<bool> deleteStaticMedia(String name) =>
      _deletePath('/_sod/static-media/${Uri.encodeComponent(name)}');

  Future<Map<String, dynamic>?> toggleAnnouncement(int id) =>
      _postJson('/_sod/announcements/$id/toggle', {});

  Future<Map<String, dynamic>?> pinAnnouncement(int id) =>
      _postJson('/_sod/announcements/$id/pin', {});

  // ---- 引继码维护 ----

  Future<Map<String, dynamic>?> fetchUserTakeoverCode(int uid) =>
      _getJson('/_sod/users/$uid/takeover-code');

  Future<Map<String, dynamic>?> setUserTakeoverPassword(int uid, {String? password}) =>
      _postJson('/_sod/users/$uid/takeover-password', {
        if (password != null && password.trim().isNotEmpty) 'password': password.trim(),
      });

  Future<Map<String, dynamic>?> fetchUserDevices(int uid) =>
      _getJson('/_sod/users/$uid/devices');

  Future<Map<String, dynamic>?> revokeUserDevice(int uid, String deviceId) =>
      _postJson('/_sod/users/$uid/devices/$deviceId/revoke', {});

  Future<Map<String, dynamic>?> revokeAllUserDevices(int uid) =>
      _postJson('/_sod/users/$uid/devices/revoke-all', {});

  // ---- 敏感词库自维护 ----

  Future<Map<String, dynamic>?> fetchSensitiveWords() =>
      _getJson('/_sod/sensitive-words');

  Future<Map<String, dynamic>?> updateSensitiveWords({
    required String list,
    required String mode,
    required List<String> words,
  }) =>
      _postJson('/_sod/sensitive-words/words', {
        'list': list,
        'mode': mode,
        'words': words,
      });

  Future<Map<String, dynamic>?> importSensitiveWordsFile({
    required String content,
    bool append = true,
    String? filePath,
  }) =>
      _postJson(
        '/_sod/sensitive-words/import-file',
        {
          'content': content,
          'append': append,
          if (filePath != null && filePath.trim().isNotEmpty) 'file_path': filePath.trim(),
        },
        timeout: const Duration(seconds: 25),
      );

  Future<Map<String, dynamic>?> testSensitiveWords(String text) =>
      _postJson('/_sod/sensitive-words/test', {'text': text});

  Future<Map<String, dynamic>?> reloadSensitiveWords() =>
      _postJson('/_sod/sensitive-words/reload', {});

  Future<Map<String, dynamic>?> syncSensitiveWordsGithub({
    bool includeTencent = false,
  }) =>
      _postJson(
        '/_sod/sensitive-words/sync-github',
        {'include_tencent': includeTencent},
        timeout: const Duration(seconds: 45),
      );

  void openSensitiveWordsExport() =>
      openDownloadUrl('$baseUrl/_sod/sensitive-words/export-file');

  // ---- Web 账号管理 ----

  Future<List<Map<String, dynamic>>> fetchWebUsers() async {
    final map = await _getJson('/_sod/web-users');
    final list = map?['web_users'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>?> toggleDisableWebUser(int webUserId, {bool? disabled}) =>
      _postJson('/_sod/web-users/$webUserId/toggle-disable', {
        'disabled': ?disabled,
      });

  Future<Map<String, dynamic>?> resetWebUserPassword(int webUserId, String newPassword) =>
      _postJson('/_sod/web-users/$webUserId/reset-password', {
        'password': newPassword,
      });

  Future<bool> unbindWebUserGameAccount(int webUserId, int gameUserId) =>
      _deletePath('/_sod/web-users/$webUserId/bindings/$gameUserId');

  // ---- Realtime / 社团 / 联赛 ----

  Future<List<Map<String, dynamic>>> fetchRealtimeRooms() async {
    final map = await _getJson('/_sod/realtime/rooms');
    final list = map?['rooms'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<bool> closeRealtimeRoom(int hallId) =>
      _deletePath('/_sod/realtime/rooms/$hallId');

  Future<List<Map<String, dynamic>>> fetchCircles() async {
    final map = await _getJson('/_sod/circles');
    final list = map?['circles'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<List<Map<String, dynamic>>> fetchCircleChats(int circleId) async {
    final map = await _getJson('/_sod/circles/$circleId/chats');
    final list = map?['chats'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<bool> deleteCircleChat(int circleId, int chatId) =>
      _deletePath('/_sod/circles/$circleId/chats/$chatId');

  Future<Map<String, dynamic>?> settleLeague(int seasonId) =>
      _postJson('/_sod/leagues/$seasonId/settle', {}, timeout: const Duration(seconds: 10));

  // ---- MasterData 浏览与热补丁 ----

  Future<List<String>> fetchMasterDataTables() async {
    final map = await _getJson('/_sod/masterdata/tables');
    final list = map?['tables'] as List<dynamic>? ?? [];
    return list.map((e) => e.toString()).toList();
  }

  Future<List<Map<String, dynamic>>> fetchMasterDataTable(
    String tableName, {
    String query = '',
    int limit = 50,
  }) async {
    final encoded = Uri.encodeComponent(tableName);
    final q = Uri.encodeQueryComponent(query);
    final map = await _getJson('/_sod/masterdata/table/$encoded?q=$q&limit=$limit');
    final list = map?['rows'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<List<Map<String, dynamic>>> fetchMasterDataPatches() async {
    final map = await _getJson('/_sod/masterdata/patches');
    final list = map?['patches'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>?> saveMasterDataPatch({
    required String tableName,
    required int rowId,
    required Map<String, dynamic> patch,
  }) =>
      _postJson('/_sod/masterdata/patches', {
        'table_name': tableName,
        'row_id': rowId,
        'patch': patch,
      });

  Future<bool> deleteMasterDataPatch(String tableName, int rowId) =>
      _deletePath('/_sod/masterdata/patches/${Uri.encodeComponent(tableName)}/$rowId');

  // ---- 远程游戏服务器转发测试 ----

  Future<Map<String, dynamic>?> testRemoteForward({
    required String apiUrl,
    bool allowInsecureTls = true,
  }) =>
      _postJson(
        '/_sod/remote-forward/test',
        {
          'api_url': apiUrl,
          'allow_insecure_tls': allowInsecureTls,
        },
        timeout: const Duration(seconds: 8),
      );

  // ---- 服务端解压/远端资源存储测试 ----

  Future<Map<String, dynamic>?> testAssetStorage(Map<String, dynamic> payload) =>
      _postJson(
        '/_sod/assets/storage/test',
        payload,
        timeout: const Duration(seconds: 10),
      );

  // ---- 开发者 Open API 审核与密钥管理 ----

  Future<List<Map<String, dynamic>>> listDeveloperApplications() async {
    final map = await _getJson('/_sod/developers/applications');
    final list = map?['applications'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>?> reviewDeveloperApplication(
    int id,
    String action, {
    String? reviewNote,
    String? scopes,
    int? rateLimitPerMin,
  }) =>
      _postJson('/_sod/developers/applications/$id/$action', {
        'action': action,
        'review_note': ?reviewNote,
        'scopes': ?scopes,
        'rate_limit_per_min': ?rateLimitPerMin,
      });

  Future<List<Map<String, dynamic>>> listDeveloperKeys() async {
    final map = await _getJson('/_sod/developers/keys');
    final list = map?['keys'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<bool> revokeDeveloperKeyAdmin(int keyId) =>
      _deletePath('/_sod/developers/keys/$keyId');

  // ---- Web 管理员权限检查与角色分配 ----

  Future<Map<String, dynamic>?> checkAdminAuth() async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl/_sod/auth/check'), headers: _headers())
          .timeout(const Duration(seconds: 4));
      Map<String, dynamic>? body;
      try {
        final decoded = jsonDecode(resp.body);
        if (decoded is Map<String, dynamic>) body = decoded;
      } catch (_) {}
      if (resp.statusCode == 200) {
        return body ?? {'ok': true};
      }
      return {
        'ok': false,
        'status': resp.statusCode,
        if (body != null) ...body,
      };
    } catch (_) {
      return null;
    }
  }

  Future<Map<String, dynamic>> loginWebAdmin(String username, String password) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl/_player/auth/login'),
            headers: const {'Content-Type': 'application/json'},
            body: jsonEncode({
              'username': username.trim(),
              'password': password,
            }),
          )
          .timeout(const Duration(seconds: 6));
      final decoded = jsonDecode(resp.body);
      if (decoded is! Map<String, dynamic>) {
        return {'ok': false, 'error': 'HTTP ${resp.statusCode}'};
      }
      if (resp.statusCode == 200 && decoded['ok'] == true) {
        final webUser = decoded['web_user'] as Map<String, dynamic>?;
        final role = (webUser?['role'] ?? 'player').toString();
        if (role != 'admin') {
          return {'ok': false, 'not_admin': true, 'web_user': webUser};
        }
        final token = (decoded['token'] ?? '').toString().trim();
        if (token.isNotEmpty) {
          storage.writeWebStorage(_webJwtStorageKey, token);
        }
        return decoded;
      }
      return {'ok': false, 'error': decoded['error'] ?? 'HTTP ${resp.statusCode}'};
    } catch (e) {
      return {'ok': false, 'error': '$e'};
    }
  }

  Future<Map<String, dynamic>?> setWebUserRole(int webUserId, String role) =>
      _postJson('/_sod/web-users/$webUserId/role', {'role': role});

  Future<Map<String, dynamic>?> setWebUserEmail(int webUserId, String email) =>
      _postJson('/_sod/web-users/$webUserId/email', {'email': email.trim()});

  // ---- Client Patcher & Distribution ----

  Future<Map<String, dynamic>?> fetchClientPackagesStatus() =>
      _getJson('/_sod/client-packages');

  Future<Map<String, dynamic>?> triggerClientPatch({
    String platform = 'all',
    bool force = true,
    bool sync = false,
  }) =>
      _postJson('/_sod/client-packages/patch', {
        'platform': platform,
        'force': force,
        'sync': sync,
      });

  Future<bool> deleteClientPackage(String platform) =>
      _deletePath('/_sod/client-packages/$platform');

  Future<Map<String, dynamic>?> uploadClientPackage(
    String platform, {
    void Function(int sent, int total)? onProgress,
  }) async {
    if (!kIsWeb) return null;
    final accept = platform == 'android' ? '.xapk,.apk' : '.ipa';
    return web_file.pickAndUploadWebFile(
      url: '$baseUrl/_sod/client-packages/upload?platform=$platform',
      headers: _headers(),
      accept: accept,
      onProgress: onProgress,
    );
  }
}
