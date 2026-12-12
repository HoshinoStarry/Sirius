import 'dart:js_interop';
import 'package:flutter/services.dart';

@JS('document')
external _JsDocument? get _document;

@JS()
extension type _JsDocument(JSObject _) implements JSObject {
  external _JsElement? get body;
  external _JsTextAreaElement createElement(String tagName);
  external bool execCommand(String commandId);
}

@JS()
extension type _JsElement(JSObject _) implements JSObject {
  external void appendChild(_JsElement child);
  external void remove();
}

@JS()
extension type _JsTextAreaElement(JSObject _) implements _JsElement {
  external set value(String val);
  external set readOnly(bool val);
  external _JsCssStyleDeclaration get style;
  external void focus();
  external void select();
  external void setSelectionRange(int start, int end);
}

@JS()
extension type _JsCssStyleDeclaration(JSObject _) implements JSObject {
  external set position(String val);
  external set top(String val);
  external set left(String val);
  external set opacity(String val);
  external set fontSize(String val);
}

Future<bool> copyTextToClipboardImpl(String text) async {
  final doc = _document;
  final body = doc?.body;
  if (doc != null && body != null) {
    _JsTextAreaElement? textarea;
    try {
      textarea = doc.createElement('textarea');
      textarea.value = text;
      textarea.readOnly = true;
      textarea.style
        ..position = 'fixed'
        ..top = '0'
        ..left = '0'
        ..opacity = '0'
        ..fontSize = '16px';
      body.appendChild(textarea);
      textarea.focus();
      textarea.select();
      textarea.setSelectionRange(0, text.length);
      if (doc.execCommand('copy')) {
        return true;
      }
    } catch (_) {
      // Fall through to Clipboard.setData fallback.
    } finally {
      try {
        textarea?.remove();
      } catch (_) {}
    }
  }

  try {
    await Clipboard.setData(ClipboardData(text: text));
    return true;
  } catch (_) {
    return false;
  }
}
