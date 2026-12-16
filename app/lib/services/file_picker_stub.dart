import 'dart:typed_data';

class PickedFileData {
  final String name;
  final Uint8List bytes;
  const PickedFileData({required this.name, required this.bytes});
}

Future<Uint8List?> readLocalFileBytes(String path) async => null;

Future<PickedFileData?> pickWebFile() async => null;

Future<Map<String, dynamic>?> pickAndUploadWebFile({
  required String url,
  Map<String, String> headers = const {},
  String accept = '',
  void Function(int sent, int total)? onProgress,
}) async =>
    null;
