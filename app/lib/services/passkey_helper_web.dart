import 'dart:convert';
import 'dart:js_interop';
import 'dart:js_interop_unsafe';

@JS('window')
external JSObject get _window;

class PasskeyHelper {
  static JSObject? get _api => _window.getProperty<JSObject?>('sodPasskey'.toJS);

  static bool get isSupported {
    final api = _api;
    if (api == null) return false;
    final res = api.callMethod<JSBoolean>('isSupported'.toJS);
    return res.toDart;
  }

  static Future<Map<String, dynamic>> create(Map<String, dynamic> options) async {
    final api = _api;
    if (api == null) throw UnsupportedError('Passkey API unavailable');
    final promise = api.callMethod<JSPromise<JSString>>(
      'create'.toJS,
      jsonEncode(options).toJS,
    );
    final raw = (await promise.toDart).toDart;
    return jsonDecode(raw) as Map<String, dynamic>;
  }

  static Future<Map<String, dynamic>> get(Map<String, dynamic> options) async {
    final api = _api;
    if (api == null) throw UnsupportedError('Passkey API unavailable');
    final promise = api.callMethod<JSPromise<JSString>>(
      'get'.toJS,
      jsonEncode(options).toJS,
    );
    final raw = (await promise.toDart).toDart;
    return jsonDecode(raw) as Map<String, dynamic>;
  }
}
