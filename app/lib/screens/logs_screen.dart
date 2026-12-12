import 'dart:async';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/sod_bridge.dart';
import '../ui/app_widgets.dart';

class LogsScreen extends StatefulWidget {
  final SodBridge bridge;
  const LogsScreen({super.key, required this.bridge});

  @override
  State<LogsScreen> createState() => _LogsScreenState();
}

class _LogsScreenState extends State<LogsScreen> {
  final List<Map<String, dynamic>> _logs = [];
  String _category = 'all';
  int _lastId = 0;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _poll();
    _timer = Timer.periodic(const Duration(seconds: 1), (_) => _poll());
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _poll() async {
    final fresh = await widget.bridge.fetchLogs(category: _category, sinceId: _lastId);
    if (!mounted || fresh.isEmpty) return;
    setState(() {
      _logs.addAll(fresh);
      if (_logs.length > 400) {
        _logs.removeRange(0, _logs.length - 400);
      }
      _lastId = (fresh.last['id'] as int?) ?? _lastId;
    });
  }

  void _changeCat(String cat) {
    setState(() {
      _category = cat;
      _logs.clear();
      _lastId = 0;
    });
    _poll();
  }

  @override
  Widget build(BuildContext context) {
    const cats = ['all', 'vpn', 'dns', 'tls', 'api', 'assets', 'proxy', 'lan', 'realtime'];
    final cs = Theme.of(context).colorScheme;
    return SafeArea(
      top: false,
      child: ResponsiveBody(
        padding: const EdgeInsets.fromLTRB(16, 10, 16, 32),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            HorizontalFilterBar(
              trailing: IconButton.filledTonal(
                tooltip: context.tr('common_delete'),
                onPressed: () async {
                  await widget.bridge.clearLogs();
                  if (!mounted) return;
                  setState(() {
                    _logs.clear();
                    _lastId = 0;
                  });
                },
                icon: const Icon(Icons.delete_outline, size: 20),
              ),
              children: [
                for (final c in cats)
                  ExpressiveFilterChip(
                    label: c.toUpperCase(),
                    selected: _category == c,
                    onSelected: () => _changeCat(c),
                  ),
              ],
            ),
            const SizedBox(height: 10),
            Expanded(
              child: _logs.isEmpty
                  ? Align(
                      alignment: Alignment.topCenter,
                      child: EmptyStateBox(
                        message: context.tr('common_no_records'),
                        icon: Icons.terminal_outlined,
                      ),
                    )
                  : Container(
                      decoration: BoxDecoration(
                        color: cs.surfaceContainerLow,
                        borderRadius: BorderRadius.circular(24),
                      ),
                      clipBehavior: Clip.antiAlias,
                      child: ListView.separated(
                        reverse: true,
                        padding: const EdgeInsets.fromLTRB(14, 14, 14, 28),
                      itemCount: _logs.length,
                      separatorBuilder: (_, _) => const SizedBox(height: 4),
                      itemBuilder: (ctx, idx) {
                        final e = _logs[_logs.length - 1 - idx];
                        final level = (e['level'] ?? 'info').toString().toLowerCase();
                        final color = level == 'error'
                            ? cs.error
                            : level == 'warn'
                                ? Colors.amber.shade700
                                : cs.onSurface;
                        return SelectableText(
                          '[${e['timestamp']}] [${e['category']}] ${e['message']}',
                          style: TextStyle(
                            fontFamily: 'monospace',
                            fontSize: 12,
                            height: 1.35,
                            color: color,
                            fontFeatures: const [FontFeature.tabularFigures()],
                          ),
                        );
                      },
                    ),
                  ),
            ),
          ],
        ),
      ),
    );
  }
}
