import 'clipboard_helper_stub.dart'
    if (dart.library.js_interop) 'clipboard_helper_web.dart' as impl;

Future<bool> copyTextToClipboard(String text) => impl.copyTextToClipboardImpl(text);
