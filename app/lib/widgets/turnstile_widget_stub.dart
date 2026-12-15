import 'package:flutter/material.dart';

class TurnstileController {
  VoidCallback? _onReset;

  void attachReset(VoidCallback fn) => _onReset = fn;
  void detach() => _onReset = null;
  void reset() => _onReset?.call();
}

class TurnstileWidget extends StatelessWidget {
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
  Widget build(BuildContext context) => const SizedBox.shrink();
}
