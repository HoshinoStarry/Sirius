import 'dart:js_interop';
import 'dart:js_interop_unsafe';
import 'dart:ui_web' as ui_web;
import 'package:flutter/material.dart';

@JS('document.createElement')
external JSObject _createElement(String tag);

@JS('window')
external JSObject get _window;

class TurnstileController {
  VoidCallback? _onReset;

  void attachReset(VoidCallback fn) => _onReset = fn;
  void detach() => _onReset = null;
  void reset() => _onReset?.call();
}

class TurnstileWidget extends StatefulWidget {
  final String siteKey;
  final String action;
  final ValueChanged<String> onToken;
  final VoidCallback? onExpired;
  final TurnstileController? controller;

  const TurnstileWidget({
    super.key,
    required this.siteKey,
    this.action = 'register',
    required this.onToken,
    this.onExpired,
    this.controller,
  });

  @override
  State<TurnstileWidget> createState() => _TurnstileWidgetState();
}

class _TurnstileWidgetState extends State<TurnstileWidget> {
  static int _seq = 0;
  late final String _viewType;
  String? _handle;

  @override
  void initState() {
    super.initState();
    _seq++;
    _viewType = 'sod-turnstile-$_seq';
    widget.controller?.attachReset(_resetWidget);

    ui_web.platformViewRegistry.registerViewFactory(_viewType, (int _) {
      final div = _createElement('div');
      final style = div.getProperty<JSObject>('style'.toJS);
      style.setProperty('width'.toJS, '100%'.toJS);
      style.setProperty('minHeight'.toJS, '68px'.toJS);
      style.setProperty('display'.toJS, 'flex'.toJS);
      style.setProperty('justifyContent'.toJS, 'center'.toJS);
      style.setProperty('alignItems'.toJS, 'center'.toJS);

      final ts = _window.getProperty<JSObject?>('sodTurnstile'.toJS);
      if (ts != null) {
        final onTok = ((JSString token) {
          if (mounted) {
            widget.onToken(token.toDart);
          }
        }).toJS;
        final onExp = (() {
          if (mounted) {
            widget.onExpired?.call();
          }
        }).toJS;
        final handle = ts.callMethodVarArgs<JSString>(
          'render'.toJS,
          [div, widget.siteKey.toJS, widget.action.toJS, onTok, onExp],
        );
        _handle = handle.toDart;
      }
      return div;
    });
  }

  void _resetWidget() {
    final h = _handle;
    if (h == null) return;
    final ts = _window.getProperty<JSObject?>('sodTurnstile'.toJS);
    ts?.callMethod<JSAny?>('reset'.toJS, h.toJS);
  }

  @override
  void dispose() {
    widget.controller?.detach();
    final h = _handle;
    if (h != null) {
      final ts = _window.getProperty<JSObject?>('sodTurnstile'.toJS);
      ts?.callMethod<JSAny?>('remove'.toJS, h.toJS);
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (widget.siteKey.trim().isEmpty) {
      return const SizedBox.shrink();
    }
    return SizedBox(
      height: 74,
      child: HtmlElementView(viewType: _viewType),
    );
  }
}
