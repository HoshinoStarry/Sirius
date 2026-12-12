import 'package:flutter/services.dart';

Future<bool> copyTextToClipboardImpl(String text) async {
  try {
    await Clipboard.setData(ClipboardData(text: text));
    return true;
  } catch (_) {
    return false;
  }
}
