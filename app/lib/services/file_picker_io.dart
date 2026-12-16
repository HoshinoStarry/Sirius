import 'dart:io';
import 'dart:typed_data';
import 'file_picker_stub.dart';

Future<Uint8List?> readLocalFileBytes(String path) async {
  final f = File(path);
  if (!await f.exists()) return null;
  return f.readAsBytes();
}

Future<PickedFileData?> pickWebFile() async => null;

Future<Map<String, dynamic>?> pickAndUploadWebFile({
  required String url,
  Map<String, String> headers = const {},
  String accept = '',
  void Function(int sent, int total)? onProgress,
}) async =>
    null;
