import 'dart:convert';
import 'dart:js_interop';
import 'dart:js_interop_unsafe';
import 'dart:typed_data';
import 'file_picker_stub.dart';

@JS('eval')
external JSPromise<JSString?> _evalPromise(String code);

@JS('window')
external JSObject get _window;

Future<Uint8List?> readLocalFileBytes(String path) async => null;

Future<PickedFileData?> pickWebFile() async {
  const js = '''
new Promise((resolve) => {
  const input = document.createElement('input');
  input.type = 'file';
  input.onchange = () => {
    const file = input.files && input.files[0];
    if (!file) { resolve(null); return; }
    const reader = new FileReader();
    reader.onload = () => {
      const bytes = new Uint8Array(reader.result);
      let bin = '';
      for (let i = 0; i < bytes.length; i += 0x8000) {
        bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
      }
      resolve(JSON.stringify({ name: file.name, b64: btoa(bin) }));
    };
    reader.onerror = () => resolve(null);
    reader.readAsArrayBuffer(file);
  };
  input.click();
})
''';
  final raw = (await _evalPromise(js).toDart)?.toDart;
  if (raw == null || raw.isEmpty) return null;
  final map = jsonDecode(raw) as Map<String, dynamic>;
  return PickedFileData(
    name: (map['name'] ?? 'file').toString(),
    bytes: base64Decode((map['b64'] ?? '').toString()),
  );
}

Future<Map<String, dynamic>?> pickAndUploadWebFile({
  required String url,
  Map<String, String> headers = const {},
  String accept = '',
  void Function(int sent, int total)? onProgress,
}) async {
  _window.setProperty(
    '__sodUploadCfg'.toJS,
    jsonEncode({
      'url': url,
      'headers': headers,
      'accept': accept,
    }).toJS,
  );
  _window.setProperty(
    '__sodUploadProgress'.toJS,
    ((JSNumber sent, JSNumber total) {
      onProgress?.call(sent.toDartInt, total.toDartInt);
    }).toJS,
  );
  const js = '''
new Promise((resolve) => {
  const cfg = JSON.parse(window.__sodUploadCfg || '{}');
  const input = document.createElement('input');
  input.type = 'file';
  if (cfg.accept) input.accept = cfg.accept;
  let settled = false;
  const finish = (val) => {
    if (settled) return;
    settled = true;
    resolve(val);
  };
  input.oncancel = () => finish(null);
  input.onchange = () => {
    const file = input.files && input.files[0];
    if (!file) { finish(null); return; }
    const sep = (cfg.url || '').includes('?') ? '&' : '?';
    const targetUrl = cfg.url + sep + 'filename=' + encodeURIComponent(file.name);
    const xhr = new XMLHttpRequest();
    xhr.open('POST', targetUrl, true);
    const hdrs = cfg.headers || {};
    for (const k of Object.keys(hdrs)) {
      if (k.toLowerCase() !== 'content-type') {
        xhr.setRequestHeader(k, hdrs[k]);
      }
    }
    xhr.setRequestHeader('Content-Type', 'application/octet-stream');
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && window.__sodUploadProgress) {
        window.__sodUploadProgress(e.loaded, e.total);
      }
    };
    xhr.onload = () => {
      finish(JSON.stringify({ status: xhr.status, body: xhr.responseText || '' }));
    };
    xhr.onerror = () => {
      finish(JSON.stringify({ status: 0, error: 'Network error during upload' }));
    };
    xhr.send(file);
  };
  input.click();
})
''';
  try {
    final raw = (await _evalPromise(js).toDart)?.toDart;
    if (raw == null || raw.isEmpty) return null;
    final res = jsonDecode(raw) as Map<String, dynamic>;
    final status = (res['status'] as num?)?.toInt() ?? 0;
    final bodyStr = (res['body'] ?? '').toString();
    if (bodyStr.isNotEmpty) {
      try {
        final decoded = jsonDecode(bodyStr);
        if (decoded is Map<String, dynamic>) {
          return decoded;
        }
      } catch (_) {}
    }
    return {
      'ok': status >= 200 && status < 300,
      if (status < 200 || status >= 300)
        'error': res['error'] ?? 'HTTP $status',
    };
  } finally {
    _window.setProperty('__sodUploadCfg'.toJS, null);
    _window.setProperty('__sodUploadProgress'.toJS, null);
  }
}
