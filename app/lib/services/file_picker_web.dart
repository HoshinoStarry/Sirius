import 'dart:convert';
import 'dart:js_interop';
import 'dart:typed_data';
import 'file_picker_stub.dart';

@JS('eval')
external JSPromise<JSString?> _evalPromise(String code);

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
