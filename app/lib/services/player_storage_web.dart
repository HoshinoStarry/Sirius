import 'dart:convert';
import 'dart:js_interop';
import 'dart:typed_data';

@JS('window.localStorage.getItem')
external String? _lsGetItem(String key);

@JS('window.localStorage.setItem')
external void _lsSetItem(String key, String value);

@JS('window.localStorage.removeItem')
external void _lsRemoveItem(String key);

@JS('window.history.replaceState')
external void _historyReplaceState(JSAny? data, String unused, String url);

@JS('window.open')
external JSAny? _windowOpen(String url, String target, String features);

@JS('eval')
external void _evalVoid(String code);

String? readWebStorage(String key) {
  try {
    return _lsGetItem(key);
  } catch (_) {
    return null;
  }
}

void writeWebStorage(String key, String value) {
  try {
    _lsSetItem(key, value);
  } catch (_) {}
}

void removeWebStorage(String key) {
  try {
    _lsRemoveItem(key);
  } catch (_) {}
}

void replaceBrowserPath(String path) {
  try {
    _historyReplaceState(null, '', path);
  } catch (_) {}
}

void downloadWebBytes(
  String filename,
  Uint8List bytes, {
  String mimeType = 'application/octet-stream',
}) {
  try {
    final b64 = base64Encode(bytes);
    final safeName = jsonEncode(filename);
    final safeMime = jsonEncode(mimeType);
    final js = '''
(() => {
  const bin = atob("$b64");
  const arr = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
  const blob = new Blob([arr], { type: $safeMime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = $safeName;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
})()
''';
    _evalVoid(js);
  } catch (_) {}
}

bool openExternalUrl(String url) {
  try {
    _windowOpen(url, '_blank', 'noopener,noreferrer');
    return true;
  } catch (_) {
    return false;
  }
}

void updateBrowserBrand({String? title, String? faviconUrl}) {
  try {
    final buf = StringBuffer('(() => {');
    if (title != null && title.trim().isNotEmpty) {
      buf.write('document.title = ${jsonEncode(title.trim())};');
    }
    if (faviconUrl != null) {
      final href = faviconUrl.trim().isEmpty ? 'favicon.png' : faviconUrl.trim();
      final jsHref = jsonEncode(href);
      buf.write('''
for (const rel of ['icon', 'apple-touch-icon']) {
  let link = document.querySelector('link[rel="' + rel + '"]');
  if (!link) {
    link = document.createElement('link');
    link.rel = rel;
    document.head.appendChild(link);
  }
  link.href = $jsHref;
}
''');
    }
    buf.write('})();');
    _evalVoid(buf.toString());
  } catch (_) {}
}
