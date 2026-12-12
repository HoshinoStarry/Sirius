import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:http/http.dart' as http;
import 'file_picker_stub.dart';
import 'file_picker_stub.dart' if (dart.library.js_interop) 'file_picker_web.dart' as web_file;
import 'player_storage_stub.dart'
    if (dart.library.js_interop) 'player_storage_web.dart' as storage;
import 'web_download_stub.dart'
    if (dart.library.js_interop) 'web_download_web.dart';

export 'file_picker_stub.dart' show PickedFileData;

class PlayerApi extends ChangeNotifier {
  static const String _tokenStorageKey = 'sirius_web_jwt';

  String? customBaseUrl;
  String _token = '';
  Map<String, dynamic>? _webUser;
  List<Map<String, dynamic>> _bindings = [];
  Map<String, dynamic>? _publicInfo;

  PlayerApi({this.customBaseUrl}) {
    final saved = storage.readWebStorage(_tokenStorageKey);
    if (saved != null && saved.trim().isNotEmpty) {
      _token = saved.trim();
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
    return 'http://127.0.0.1:18080';
  }

  String get token => _token;
  bool get isLoggedIn => _token.isNotEmpty && _webUser != null;
  bool get hasToken => _token.isNotEmpty;
  Map<String, dynamic>? get webUser => _webUser;
  List<Map<String, dynamic>> get bindings => _bindings;
  Map<String, dynamic>? get publicInfo => _publicInfo;

  Map<String, dynamic> get portalConfig =>
      (_publicInfo?['portal'] as Map<String, dynamic>?) ?? const {};

  int? get activeGameUserId {
    final direct = (_webUser?['active_game_user_id'] as num?)?.toInt();
    if (direct != null && direct > 0) return direct;
    for (final b in _bindings) {
      if (b['is_active'] == true) {
        return (b['game_user_id'] as num?)?.toInt();
      }
    }
    return _bindings.isNotEmpty
        ? (_bindings.first['game_user_id'] as num?)?.toInt()
        : null;
  }

  Map<String, dynamic>? get activeBinding {
    final aid = activeGameUserId;
    if (aid == null) return null;
    for (final b in _bindings) {
      if ((b['game_user_id'] as num?)?.toInt() == aid) {
        return b;
      }
    }
    return _bindings.isNotEmpty ? _bindings.first : null;
  }

  void setToken(String token) {
    _token = token.trim();
    if (_token.isEmpty) {
      storage.removeWebStorage(_tokenStorageKey);
      _webUser = null;
      _bindings = [];
    } else {
      storage.writeWebStorage(_tokenStorageKey, _token);
    }
    notifyListeners();
  }

  void logout() {
    storage.removeWebStorage('sirius_admin_token');
    setToken('');
  }

  Map<String, String> _headers({bool jsonBody = false, bool auth = true}) {
    final map = <String, String>{};
    if (jsonBody) {
      map['Content-Type'] = 'application/json';
    }
    if (auth && _token.isNotEmpty) {
      map['Authorization'] = 'Bearer $_token';
    }
    return map;
  }

  Map<String, dynamic>? _decodeJson(http.Response resp) {
    try {
      final decoded = jsonDecode(resp.body);
      if (decoded is Map<String, dynamic>) return decoded;
    } catch (_) {}
    return null;
  }

  Future<Map<String, dynamic>> _get(
    String path, {
    bool auth = true,
    Duration timeout = const Duration(seconds: 6),
  }) async {
    try {
      final resp = await http
          .get(Uri.parse('$baseUrl$path'), headers: _headers(auth: auth))
          .timeout(timeout);
      final json = _decodeJson(resp);
      if (resp.statusCode == 401 && auth) {
        return {'ok': false, 'unauthorized': true, 'error': json?['error'] ?? '登录已失效'};
      }
      if (json != null) return json;
      return {'ok': false, 'error': 'HTTP ${resp.statusCode}'};
    } catch (e) {
      return {'ok': false, 'error': e.toString()};
    }
  }

  Future<Map<String, dynamic>> _post(
    String path,
    Map<String, dynamic> body, {
    bool auth = true,
    Duration timeout = const Duration(seconds: 8),
  }) async {
    try {
      final resp = await http
          .post(
            Uri.parse('$baseUrl$path'),
            headers: _headers(jsonBody: true, auth: auth),
            body: jsonEncode(body),
          )
          .timeout(timeout);
      final json = _decodeJson(resp);
      if (resp.statusCode == 401 && auth) {
        return {'ok': false, 'unauthorized': true, 'error': json?['error'] ?? '登录已失效'};
      }
      if (json != null) return json;
      return {'ok': false, 'error': 'HTTP ${resp.statusCode}'};
    } catch (e) {
      return {'ok': false, 'error': e.toString()};
    }
  }

  Future<Map<String, dynamic>> _delete(String path) async {
    try {
      final resp = await http
          .delete(Uri.parse('$baseUrl$path'), headers: _headers(auth: true))
          .timeout(const Duration(seconds: 6));
      final json = _decodeJson(resp);
      if (json != null) return json;
      return {'ok': resp.statusCode == 200, 'error': 'HTTP ${resp.statusCode}'};
    } catch (e) {
      return {'ok': false, 'error': e.toString()};
    }
  }

  // ---- Public Endpoints ----

  String caCertUrl() => '$baseUrl/_player/public/certs/ca.crt';
  String mobileConfigUrl() => '$baseUrl/_player/public/certs/sod.mobileconfig';
  String chartDownloadUrl(int id) => '$baseUrl/_player/public/charts/$id/download';

  void openUrl(String url) {
    if (kIsWeb) {
      openBrowserUrl(url);
    }
  }

  Future<Map<String, dynamic>> fetchPublicInfo() async {
    final res = await _get('/_player/public/info', auth: false);
    if (res['ok'] == true) {
      _publicInfo = res;
      notifyListeners();
    }
    return res;
  }

  Future<List<Map<String, dynamic>>> fetchPublicAnnouncements() async {
    final res = await _get('/_player/public/announcements', auth: false);
    final list = res['announcements'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<List<Map<String, dynamic>>> fetchLeaderboards({
    required String kind,
    int? id,
  }) async {
    final q = id != null ? '?kind=$kind&id=$id' : '?kind=$kind';
    final res = await _get('/_player/public/leaderboards$q', auth: false);
    final list = res['items'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<List<Map<String, dynamic>>> fetchMultiLiveRooms() async {
    final res = await _get('/_player/public/multilive/rooms', auth: false);
    final list = res['rooms'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<List<Map<String, dynamic>>> fetchPublicCharts({String? query}) async {
    final trimmed = query?.trim() ?? '';
    final path = trimmed.isEmpty
        ? '/_player/public/charts'
        : '/_player/public/charts?q=${Uri.encodeQueryComponent(trimmed)}';
    final res = await _get(path, auth: false);
    final list = res['charts'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>> previewPublicChart(int id) =>
      _get('/_player/public/charts/$id/preview', auth: false);

  Future<List<Map<String, dynamic>>> fetchPublicCircles() async {
    final res = await _get('/_player/public/circles', auth: false);
    final list = res['circles'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<List<Map<String, dynamic>>> fetchPublicAlbums() async {
    final res = await _get('/_player/public/albums', auth: false);
    final list = res['albums'] as List<dynamic>? ?? [];
    return list.cast<Map<String, dynamic>>();
  }

  Future<Map<String, dynamic>> fetchPublicProfile(int userId) =>
      _get('/_player/public/profile/$userId', auth: false);

  Future<Map<String, dynamic>?> checkSensitiveText(String text) async {
    final res = await _post(
      '/_player/public/sensitive-words/check',
      {'text': text},
      auth: false,
      timeout: const Duration(seconds: 4),
    );
    return res['ok'] == true ? res : null;
  }

  /// Returns non-null marker when strict block mode triggers,
  /// or null when text is clean / mask mode / check unavailable.
  Future<String?> validateSensitiveInputs(List<String> values) async {
    final combined = values
        .map((v) => v.trim())
        .where((v) => v.isNotEmpty)
        .join('\n');
    if (combined.isEmpty) return null;
    final res = await checkSensitiveText(combined);
    if (res == null || res['enabled'] != true) return null;
    if (res['mode']?.toString() == 'mask') return null;
    if (res['clean'] == false) {
      return 'blocked';
    }
    return null;
  }

  // ---- Web Auth ----

  Future<Map<String, dynamic>> register({
    required String username,
    required String password,
    required String displayName,
    String? linkageCode,
    String? takeoverPassword,
    Map<String, dynamic>? importSaveJson,
  }) async {
    final body = <String, dynamic>{
      'username': username,
      'password': password,
      'display_name': displayName,
    };
    if (linkageCode != null && linkageCode.trim().isNotEmpty) {
      body['linkage_code'] = linkageCode.trim();
      if (takeoverPassword != null && takeoverPassword.isNotEmpty) {
        body['takeover_password'] = takeoverPassword;
      }
    }
    if (importSaveJson != null) {
      body['import_save_json'] = importSaveJson;
    }
    final res = await _post(
      '/_player/auth/register',
      body,
      auth: false,
      timeout: const Duration(seconds: 15),
    );
    if (res['ok'] == true && res['token'] != null) {
      _token = res['token'].toString();
      storage.writeWebStorage(_tokenStorageKey, _token);
      _webUser = res['web_user'] as Map<String, dynamic>?;
      final b = (res['bindings'] ?? _webUser?['bindings']) as List<dynamic>? ?? [];
      _bindings = b.cast<Map<String, dynamic>>();
      notifyListeners();
    }
    return res;
  }

  Future<Map<String, dynamic>> loginWithTakeover({
    required String linkageCode,
    required String takeoverPassword,
  }) async {
    final res = await _post(
      '/_player/auth/login-with-takeover',
      {
        'linkage_code': linkageCode.trim(),
        'takeover_password': takeoverPassword,
      },
      auth: false,
    );
    if (res['ok'] == true && res['token'] != null) {
      _token = res['token'].toString();
      storage.writeWebStorage(_tokenStorageKey, _token);
      _webUser = res['web_user'] as Map<String, dynamic>?;
      final b = (res['bindings'] ?? _webUser?['bindings']) as List<dynamic>? ?? [];
      _bindings = b.cast<Map<String, dynamic>>();
      notifyListeners();
    }
    return res;
  }

  Future<Map<String, dynamic>> login({
    required String username,
    required String password,
  }) async {
    final res = await _post(
      '/_player/auth/login',
      {'username': username, 'password': password},
      auth: false,
    );
    if (res['ok'] == true && res['token'] != null) {
      _token = res['token'].toString();
      storage.writeWebStorage(_tokenStorageKey, _token);
      _webUser = res['web_user'] as Map<String, dynamic>?;
      final b = _webUser?['bindings'] as List<dynamic>? ?? [];
      _bindings = b.cast<Map<String, dynamic>>();
      notifyListeners();
    }
    return res;
  }

  Future<Map<String, dynamic>> fetchMe() async {
    if (_token.isEmpty) return {'ok': false};
    final res = await _get('/_player/auth/me');
    if (res['ok'] == true) {
      _webUser = res['web_user'] as Map<String, dynamic>?;
      final b = (res['bindings'] ?? _webUser?['bindings']) as List<dynamic>? ?? [];
      _bindings = b.cast<Map<String, dynamic>>();
      notifyListeners();
    } else if (res['unauthorized'] == true) {
      logout();
    }
    return res;
  }

  Future<Map<String, dynamic>> changePassword({
    required String oldPassword,
    required String newPassword,
  }) =>
      _post('/_player/auth/password', {
        'old_password': oldPassword,
        'new_password': newPassword,
      });

  // ---- Game Account Bindings (via Takeover Code) ----

  Future<Map<String, dynamic>> fetchBindings() async {
    final res = await _get('/_player/bindings');
    if (res['ok'] == true) {
      final b = res['bindings'] as List<dynamic>? ?? [];
      _bindings = b.cast<Map<String, dynamic>>();
      if (_webUser != null && res.containsKey('active_game_user_id')) {
        _webUser = {
          ..._webUser!,
          'active_game_user_id': res['active_game_user_id'],
        };
      }
      notifyListeners();
    }
    return res;
  }

  Future<Map<String, dynamic>> linkGameAccount({
    required String linkageCode,
    required String password,
  }) async {
    final res = await _post('/_player/bindings/link', {
      'linkage_code': linkageCode,
      'password': password,
    });
    if (res['ok'] == true) {
      await fetchMe();
    }
    return res;
  }

  Future<Map<String, dynamic>> createBoundGameAccount({String? name}) async {
    final body = <String, dynamic>{};
    if (name != null && name.trim().isNotEmpty) {
      body['name'] = name.trim();
    }
    final res = await _post('/_player/bindings/create-game-account', body);
    if (res['ok'] == true) {
      await fetchMe();
    }
    return res;
  }

  Future<Map<String, dynamic>> fetchTakeoverCode(int gameUserId) =>
      _get('/_player/bindings/$gameUserId/takeover-code');

  Future<Map<String, dynamic>> setTakeoverPassword(
    int gameUserId, {
    String? password,
  }) =>
      _post('/_player/bindings/$gameUserId/takeover-password', {
        if (password != null && password.trim().isNotEmpty) 'password': password.trim(),
      });

  Future<Map<String, dynamic>> importSaveToBoundAccount(
    Map<String, dynamic> saveJson,
  ) async {
    final res = await _post(
      '/_player/bindings/import-save',
      {'save_json': saveJson},
      timeout: const Duration(seconds: 15),
    );
    if (res['ok'] == true) {
      await fetchMe();
    }
    return res;
  }

  Future<Map<String, dynamic>> setActiveBinding(int gameUserId) async {
    final res = await _post('/_player/bindings/active', {
      'game_user_id': gameUserId,
    });
    if (res['ok'] == true) {
      await fetchMe();
    }
    return res;
  }

  Future<Map<String, dynamic>> unbindGameAccount(int gameUserId) async {
    final res = await _delete('/_player/bindings/$gameUserId');
    if (res['ok'] == true) {
      await fetchMe();
    }
    return res;
  }

  // ---- Bound Game Account Self-Service ----

  Future<Map<String, dynamic>> fetchMySummary() => _get('/_player/me/summary');

  Future<Map<String, dynamic>> updateMyProfile(Map<String, dynamic> fields) =>
      _post('/_player/me/profile', fields);

  Future<Map<String, dynamic>> fetchMyScores({int? difficulty}) {
    final q = difficulty != null ? '?difficulty=$difficulty' : '';
    return _get('/_player/me/scores$q');
  }

  Future<Map<String, dynamic>> fetchMyBox(String category) =>
      _get('/_player/me/box?category=$category');

  Future<Map<String, dynamic>> fetchMyGachaHistory() =>
      _get('/_player/me/gacha-history');

  Future<bool> downloadMyExport({String format = 'json'}) async {
    if (_token.isEmpty) return false;
    try {
      final resp = await http
          .get(
            Uri.parse('$baseUrl/_player/me/export?format=$format'),
            headers: _headers(auth: true),
          )
          .timeout(const Duration(seconds: 20));
      if (resp.statusCode != 200) return false;
      final uid = activeGameUserId ?? 0;
      final ext = format == 'zip' ? 'zip' : 'json';
      final mime = format == 'zip' ? 'application/zip' : 'application/json';
      storage.downloadWebBytes(
        'sirius_save_$uid.$ext',
        Uint8List.fromList(resp.bodyBytes),
        mimeType: mime,
      );
      return true;
    } catch (_) {
      return false;
    }
  }

  Future<Map<String, dynamic>> redeemCdkey(String code) =>
      _post('/_player/me/cdkey/redeem', {'code': code});

  Future<Map<String, dynamic>> fetchWebShopOffers() =>
      _get('/_player/me/web-shop');

  Future<Map<String, dynamic>> claimWebShopOffer(int offerId) =>
      _post('/_player/me/web-shop/$offerId/claim', {});

  String publicChartRawUrl(int chartId) =>
      '$baseUrl/_player/public/charts/$chartId/raw';

  String publicChartAudioUrl(int chartId, {String kind = 'source'}) =>
      '$baseUrl/_player/public/charts/$chartId/audio?kind=$kind';

  Future<PickedFileData?> pickSystemFile() async {
    if (!kIsWeb) return null;
    return web_file.pickWebFile();
  }

  Future<PickedFileData?> pickAudioFile() => pickSystemFile();

  Future<Map<String, dynamic>> submitCustomChart(
    Map<String, dynamic> payload, {
    String? audioBase64,
    String? audioFilename,
    String? coverBase64,
    String? coverFilename,
  }) =>
      _post(
        '/_player/me/charts/submit',
        {
          ...payload,
          if (audioBase64 != null && audioBase64.isNotEmpty) 'audio_base64': audioBase64,
          if (audioFilename != null && audioFilename.isNotEmpty) 'audio_filename': audioFilename,
          if (coverBase64 != null && coverBase64.isNotEmpty) 'cover_base64': coverBase64,
          if (coverFilename != null && coverFilename.isNotEmpty) 'cover_filename': coverFilename,
        },
        timeout: const Duration(seconds: 30),
      );

  // ---- Friends ----

  Future<Map<String, dynamic>> fetchFriendsOverview() =>
      _get('/_player/me/friends');

  Future<Map<String, dynamic>> searchFriends(String query) =>
      _get('/_player/me/friends/search?q=${Uri.encodeQueryComponent(query.trim())}');

  Future<Map<String, dynamic>> sendFriendRequest({String? target, int? targetUserId}) =>
      _post('/_player/me/friends/request', {
        if (target != null && target.trim().isNotEmpty) 'target': target.trim(),
        'target_user_id': ?targetUserId,
      });

  Future<Map<String, dynamic>> acceptFriendRequest(int targetUserId) =>
      _post('/_player/me/friends/accept', {'target_user_id': targetUserId});

  Future<Map<String, dynamic>> denyFriendRequest(int targetUserId) =>
      _post('/_player/me/friends/deny', {'target_user_id': targetUserId});

  Future<Map<String, dynamic>> cancelFriendRequest(int targetUserId) =>
      _post('/_player/me/friends/cancel', {'target_user_id': targetUserId});

  Future<Map<String, dynamic>> removeFriend(int targetUserId) =>
      _post('/_player/me/friends/remove', {'target_user_id': targetUserId});

  Future<Map<String, dynamic>> setFriendFavorite(int targetUserId, bool isFavorite) =>
      _post('/_player/me/friends/favorite', {
        'target_user_id': targetUserId,
        'is_favorite': isFavorite,
      });

  Future<Map<String, dynamic>> blockFriend(int targetUserId) =>
      _post('/_player/me/friends/block', {'target_user_id': targetUserId});

  Future<Map<String, dynamic>> unblockFriend(int targetUserId) =>
      _post('/_player/me/friends/unblock', {'target_user_id': targetUserId});

  Future<Map<String, dynamic>> fetchPushedCharts({int? gameUserId}) =>
      _get(
        '/_player/me/charts/pushed${gameUserId != null ? '?game_user_id=$gameUserId' : ''}',
      );

  Future<Map<String, dynamic>> pushChartToAccount(int chartId, {int? gameUserId}) =>
      _post('/_player/me/charts/$chartId/push', {
        'game_user_id': ?gameUserId,
      });

  Future<Map<String, dynamic>> unpushChartFromAccount(int chartId, {int? gameUserId}) =>
      _delete(
        '/_player/me/charts/$chartId/push${gameUserId != null ? '?game_user_id=$gameUserId' : ''}',
      );

  Future<Map<String, dynamic>> runSandboxAction(String action) =>
      _post('/_player/me/sandbox-action', {'action': action},
          timeout: const Duration(seconds: 12));

  // ---- User Privacy & Developer Open API ----

  Future<Map<String, dynamic>> fetchPrivacy() => _get('/_player/me/privacy');

  Future<Map<String, dynamic>> updatePrivacy({
    required bool allowThirdPartyRead,
    required List<String> scopes,
  }) =>
      _post('/_player/me/privacy', {
        'allow_third_party_read': allowThirdPartyRead,
        'scopes': scopes,
      });

  Future<Map<String, dynamic>> fetchDeveloperStatus() =>
      _get('/_player/developer/status');

  Future<Map<String, dynamic>> applyDeveloper({
    required String appName,
    required String description,
    required String contact,
    required List<String> requestedScopes,
  }) =>
      _post('/_player/developer/apply', {
        'app_name': appName,
        'description': description,
        'contact': contact,
        'requested_scopes': requestedScopes,
      });

  Future<Map<String, dynamic>> createDeveloperKey({
    required int appId,
    required String name,
  }) =>
      _post('/_player/developer/keys', {
        'app_id': appId,
        'name': name,
      });

  Future<Map<String, dynamic>> revokeDeveloperKey(int keyId) =>
      _delete('/_player/developer/keys/$keyId');

  // ---- Logged-In Game Devices ----

  Future<Map<String, dynamic>> fetchMyDevices() => _get('/_player/me/devices');

  Future<Map<String, dynamic>> renameMyDevice(String deviceId, String label) =>
      _post('/_player/me/devices/$deviceId/rename', {'label': label});

  Future<Map<String, dynamic>> revokeMyDevice(String deviceId) =>
      _post('/_player/me/devices/$deviceId/revoke', {});

  Future<Map<String, dynamic>> revokeAllMyDevices() =>
      _post('/_player/me/devices/revoke-all', {});
}
