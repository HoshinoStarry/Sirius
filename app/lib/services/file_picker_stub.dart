import 'dart:typed_data';

class PickedFileData {
  final String name;
  final Uint8List bytes;
  const PickedFileData({required this.name, required this.bytes});
}

Future<Uint8List?> readLocalFileBytes(String path) async => null;

Future<PickedFileData?> pickWebFile() async => null;
