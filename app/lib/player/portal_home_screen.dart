import 'dart:convert';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/player_api.dart';
import '../services/player_storage_stub.dart'
    if (dart.library.js_interop) '../services/player_storage_web.dart' as storage;
import '../ui/app_widgets.dart';
import '../widgets/game_asset_image.dart';

class PortalHomeScreen extends StatefulWidget {
  final PlayerApi api;
  final bool isAdmin;
  final VoidCallback? onOpenAdminAnnouncements;
  final ValueChanged<int>? onNavigateTab;
  final VoidCallback? onOpenLogin;

  const PortalHomeScreen({
    super.key,
    required this.api,
    this.isAdmin = false,
    this.onOpenAdminAnnouncements,
    this.onNavigateTab,
    this.onOpenLogin,
  });

  @override
  State<PortalHomeScreen> createState() => _PortalHomeScreenState();
}

class AnnouncementRichBody extends StatelessWidget {
  final String body;
  final String? baseUrl;

  const AnnouncementRichBody({
    super.key,
    required this.body,
    this.baseUrl,
  });

  static Future<void> _openOrCopyUrl(BuildContext context, String rawUrl) async {
    final url = rawUrl.trim();
    if (url.isEmpty) return;
    if (storage.openExternalUrl(url)) return;
    final copiedMsg = context.tr('common_copied');
    final ok = await copyTextToClipboard(url);
    if (!context.mounted || !ok) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(copiedMsg)));
  }

  static final RegExp _inlineTokenRegex = RegExp(
    r'`([^`]+)`|\*\*(.+?)\*\*|__(.+?)__|~~(.+?)~~|\*(.+?)\*|\[([^\]]+)\]\(([^)]+)\)',
  );

  List<InlineSpan> _buildInlineSpans(
    BuildContext context,
    String text,
    TextStyle baseStyle,
  ) {
    final cs = Theme.of(context).colorScheme;
    final spans = <InlineSpan>[];
    var cursor = 0;

    for (final m in _inlineTokenRegex.allMatches(text)) {
      if (m.start > cursor) {
        spans.add(TextSpan(text: text.substring(cursor, m.start)));
      }
      final code = m.group(1);
      final boldStar = m.group(2);
      final boldUnder = m.group(3);
      final strike = m.group(4);
      final italic = m.group(5);
      final linkLabel = m.group(6);
      final linkUrl = m.group(7);

      if (code != null) {
        spans.add(
          WidgetSpan(
            alignment: PlaceholderAlignment.baseline,
            baseline: TextBaseline.alphabetic,
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
              decoration: BoxDecoration(
                color: cs.surfaceContainerHighest,
                borderRadius: BorderRadius.circular(5),
              ),
              child: Text(
                code,
                style: baseStyle.copyWith(
                  fontFamily: 'monospace',
                  fontSize: (baseStyle.fontSize ?? 14) * 0.9,
                  color: cs.primary,
                ),
              ),
            ),
          ),
        );
      } else if (boldStar != null || boldUnder != null) {
        spans.add(
          TextSpan(
            text: boldStar ?? boldUnder,
            style: baseStyle.copyWith(fontWeight: FontWeight.w700),
          ),
        );
      } else if (strike != null) {
        spans.add(
          TextSpan(
            text: strike,
            style: baseStyle.copyWith(decoration: TextDecoration.lineThrough),
          ),
        );
      } else if (italic != null) {
        spans.add(
          TextSpan(
            text: italic,
            style: baseStyle.copyWith(fontStyle: FontStyle.italic),
          ),
        );
      } else if (linkLabel != null && linkUrl != null) {
        final targetUrl = linkUrl.trim();
        spans.add(
          WidgetSpan(
            alignment: PlaceholderAlignment.baseline,
            baseline: TextBaseline.alphabetic,
            child: MouseRegion(
              cursor: SystemMouseCursors.click,
              child: GestureDetector(
                onTap: () => _openOrCopyUrl(context, targetUrl),
                child: Text(
                  linkLabel,
                  style: baseStyle.copyWith(
                    color: cs.primary,
                    fontWeight: FontWeight.w600,
                    decoration: TextDecoration.underline,
                    decorationColor: cs.primary,
                  ),
                ),
              ),
            ),
          ),
        );
      }
      cursor = m.end;
    }

    if (cursor < text.length) {
      spans.add(TextSpan(text: text.substring(cursor)));
    }
    if (spans.isEmpty) {
      spans.add(TextSpan(text: text));
    }
    return spans;
  }

  Widget _richParagraph(
    BuildContext context,
    String text, {
    TextStyle? style,
  }) {
    final effectiveStyle =
        style ?? Theme.of(context).textTheme.bodyMedium?.copyWith(height: 1.55) ??
            const TextStyle(fontSize: 14, height: 1.55);
    return Text.rich(
      TextSpan(
        style: effectiveStyle,
        children: _buildInlineSpans(context, text, effectiveStyle),
      ),
    );
  }

  List<String> _splitTableCells(String rawLine) {
    var s = rawLine.trim();
    if (s.startsWith('|')) s = s.substring(1);
    if (s.endsWith('|')) s = s.substring(0, s.length - 1);
    return s.split('|').map((c) => c.trim()).toList();
  }

  bool _isTableSeparatorLine(String rawLine) {
    final t = rawLine.trim();
    if (!t.contains('|') && !t.contains('-')) return false;
    final cells = _splitTableCells(t);
    if (cells.isEmpty) return false;
    return cells.every((c) => RegExp(r'^:?-{2,}:?$').hasMatch(c));
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final trimmed = body.trim();
    if (trimmed.isEmpty) {
      return const SizedBox.shrink();
    }
    if (trimmed.startsWith('[')) {
      try {
        final decoded = jsonDecode(trimmed);
        if (decoded is List) {
          final widgets = <Widget>[];
          for (final item in decoded) {
            if (item is! Map) continue;
            final elem = (item['Element'] as num?)?.toInt() ?? 4;
            final data = (item['Data'] ?? '').toString();
            if (data.isEmpty) continue;
            if (elem == 2) {
              widgets.add(Padding(
                padding: const EdgeInsets.only(top: 6, bottom: 4),
                child: Text(data, style: tt.titleMedium?.copyWith(fontWeight: FontWeight.w700)),
              ));
            } else if (elem == 3) {
              widgets.add(Padding(
                padding: const EdgeInsets.only(top: 4, bottom: 2),
                child: Text(data, style: tt.titleSmall?.copyWith(fontWeight: FontWeight.w600)),
              ));
            } else if (elem == 6) {
              widgets.add(Padding(
                padding: const EdgeInsets.symmetric(vertical: 8),
                child: GameAssetImage.fromUrl(
                  path: data,
                  baseUrl: baseUrl,
                  width: double.infinity,
                  fit: BoxFit.contain,
                  borderRadius: 12,
                  caption: data,
                ),
              ));
            } else if (elem == 7) {
              final comma = data.indexOf(',');
              final label = comma >= 0 ? data.substring(0, comma).trim() : data;
              final url = comma >= 0 ? data.substring(comma + 1).trim() : data;
              widgets.add(Padding(
                padding: const EdgeInsets.only(bottom: 6),
                child: ActionChip(
                  avatar: const Icon(Icons.open_in_new, size: 16),
                  label: Text(label.isEmpty ? url : label),
                  onPressed: () => _openOrCopyUrl(context, url),
                ),
              ));
            } else {
              widgets.add(Padding(
                padding: const EdgeInsets.only(bottom: 6),
                child: Text(data),
              ));
            }
          }
          if (widgets.isNotEmpty) {
            return SelectionArea(
              child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: widgets),
            );
          }
        }
      } catch (_) {}
    }

    final lines = trimmed.replaceAll('\r\n', '\n').split('\n');
    final blocks = <Widget>[];
    final imgRegex = RegExp(r'^!\[([^\]]*)\]\(([^)]+)\)$');
    final ulRegex = RegExp(r'^[-*+]\s+(.+)$');
    final taskRegex = RegExp(r'^[-*+]\s+\[([ xX])\]\s+(.+)$');
    final olRegex = RegExp(r'^(\d+)\.\s+(.+)$');
    final hrRegex = RegExp(r'^(?:-{3,}|\*{3,}|_{3,})$');

    var i = 0;
    while (i < lines.length) {
      final rawLine = lines[i];
      final line = rawLine.trim();

      if (line.isEmpty) {
        i++;
        continue;
      }

      // Fenced code block ```
      if (line.startsWith('```')) {
        final codeLines = <String>[];
        i++;
        while (i < lines.length && !lines[i].trim().startsWith('```')) {
          codeLines.add(lines[i]);
          i++;
        }
        if (i < lines.length && lines[i].trim().startsWith('```')) {
          i++;
        }
        blocks.add(
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 6),
            child: Container(
              width: double.infinity,
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: cs.surfaceContainerHighest,
                borderRadius: BorderRadius.circular(12),
              ),
              child: SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                child: Text(
                  codeLines.join('\n'),
                  style: TextStyle(
                    fontFamily: 'monospace',
                    fontSize: 13,
                    height: 1.5,
                    color: cs.onSurface,
                  ),
                ),
              ),
            ),
          ),
        );
        continue;
      }

      // Standalone image ![alt](url)
      final imgMatch = imgRegex.firstMatch(line);
      if (imgMatch != null) {
        final target = imgMatch.group(2)!.trim();
        final alt = imgMatch.group(1)?.trim();
        blocks.add(Padding(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: GameAssetImage.fromUrl(
            path: target,
            baseUrl: baseUrl,
            width: double.infinity,
            fit: BoxFit.contain,
            borderRadius: 12,
            caption: (alt != null && alt.isNotEmpty) ? alt : null,
          ),
        ));
        i++;
        continue;
      }

      // Horizontal rule
      if (hrRegex.hasMatch(line)) {
        blocks.add(const Divider(height: 20));
        i++;
        continue;
      }

      // Headings #### / ### / ## / #
      if (line.startsWith('#### ')) {
        blocks.add(Padding(
          padding: const EdgeInsets.only(top: 6, bottom: 4),
          child: _richParagraph(
            context,
            line.substring(5).trim(),
            style: tt.bodyLarge?.copyWith(fontWeight: FontWeight.w700),
          ),
        ));
        i++;
        continue;
      }
      if (line.startsWith('### ')) {
        blocks.add(Padding(
          padding: const EdgeInsets.only(top: 8, bottom: 4),
          child: _richParagraph(
            context,
            line.substring(4).trim(),
            style: tt.titleSmall?.copyWith(fontWeight: FontWeight.w700),
          ),
        ));
        i++;
        continue;
      }
      if (line.startsWith('## ')) {
        blocks.add(Padding(
          padding: const EdgeInsets.only(top: 10, bottom: 5),
          child: _richParagraph(
            context,
            line.substring(3).trim(),
            style: tt.titleMedium?.copyWith(fontWeight: FontWeight.w700),
          ),
        ));
        i++;
        continue;
      }
      if (line.startsWith('# ')) {
        blocks.add(Padding(
          padding: const EdgeInsets.only(top: 10, bottom: 6),
          child: _richParagraph(
            context,
            line.substring(2).trim(),
            style: tt.titleLarge?.copyWith(fontWeight: FontWeight.w800),
          ),
        ));
        i++;
        continue;
      }

      // Markdown table: header + separator + body rows
      if (line.contains('|') &&
          i + 1 < lines.length &&
          _isTableSeparatorLine(lines[i + 1])) {
        final headers = _splitTableCells(line);
        i += 2;
        final dataRows = <List<String>>[];
        while (i < lines.length) {
          final rLine = lines[i].trim();
          if (rLine.isEmpty || !rLine.contains('|')) break;
          dataRows.add(_splitTableCells(rLine));
          i++;
        }
        final colCount = headers.length;
        if (colCount > 0) {
          blocks.add(
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 8),
              child: SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(12),
                  child: Table(
                    defaultColumnWidth: const IntrinsicColumnWidth(),
                    border: TableBorder.all(
                      color: cs.outlineVariant.withValues(alpha: 0.5),
                      width: 0.8,
                    ),
                    children: [
                      TableRow(
                        decoration: BoxDecoration(color: cs.surfaceContainerHigh),
                        children: [
                          for (var c = 0; c < colCount; c++)
                            Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                              child: _richParagraph(
                                context,
                                headers[c],
                                style: tt.labelLarge?.copyWith(fontWeight: FontWeight.w700),
                              ),
                            ),
                        ],
                      ),
                      for (final row in dataRows)
                        TableRow(
                          decoration: BoxDecoration(color: cs.surface),
                          children: [
                            for (var c = 0; c < colCount; c++)
                              Padding(
                                padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                                child: _richParagraph(
                                  context,
                                  c < row.length ? row[c] : '',
                                  style: tt.bodySmall,
                                ),
                              ),
                          ],
                        ),
                    ],
                  ),
                ),
              ),
            ),
          );
        }
        continue;
      }

      // Blockquote > ...
      if (line.startsWith('>')) {
        final quoteLines = <String>[];
        while (i < lines.length) {
          final q = lines[i].trim();
          if (!q.startsWith('>')) break;
          quoteLines.add(q.substring(1).trimLeft());
          i++;
        }
        blocks.add(
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 6),
            child: Container(
              width: double.infinity,
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
              decoration: BoxDecoration(
                color: cs.surfaceContainerHigh,
                borderRadius: BorderRadius.circular(12),
                border: Border(
                  left: BorderSide(color: cs.primary, width: 3.5),
                ),
              ),
              child: _richParagraph(
                context,
                quoteLines.join('\n'),
                style: tt.bodyMedium?.copyWith(
                  color: cs.onSurfaceVariant,
                  height: 1.5,
                ),
              ),
            ),
          ),
        );
        continue;
      }

      // Task checkbox list: - [ ] / - [x]
      final taskMatch = taskRegex.firstMatch(line);
      if (taskMatch != null) {
        final checked = taskMatch.group(1)!.toLowerCase() == 'x';
        final content = taskMatch.group(2)!;
        blocks.add(
          Padding(
            padding: const EdgeInsets.only(bottom: 4),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Padding(
                  padding: const EdgeInsets.only(top: 2, right: 8),
                  child: Icon(
                    checked ? Icons.check_box_outlined : Icons.check_box_outline_blank,
                    size: 18,
                    color: checked ? cs.primary : cs.onSurfaceVariant,
                  ),
                ),
                Expanded(child: _richParagraph(context, content)),
              ],
            ),
          ),
        );
        i++;
        continue;
      }

      // Unordered list: - / * / +
      final ulMatch = ulRegex.firstMatch(line);
      if (ulMatch != null) {
        blocks.add(
          Padding(
            padding: const EdgeInsets.only(left: 4, bottom: 4),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Padding(
                  padding: const EdgeInsets.only(right: 8, top: 1),
                  child: Text(
                    '•',
                    style: tt.bodyMedium?.copyWith(
                      fontWeight: FontWeight.w900,
                      color: cs.primary,
                    ),
                  ),
                ),
                Expanded(child: _richParagraph(context, ulMatch.group(1)!)),
              ],
            ),
          ),
        );
        i++;
        continue;
      }

      // Ordered list: 1. / 2.
      final olMatch = olRegex.firstMatch(line);
      if (olMatch != null) {
        blocks.add(
          Padding(
            padding: const EdgeInsets.only(left: 4, bottom: 4),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Padding(
                  padding: const EdgeInsets.only(right: 8),
                  child: Text(
                    '${olMatch.group(1)}.',
                    style: tt.bodyMedium?.copyWith(
                      fontWeight: FontWeight.w700,
                      color: cs.primary,
                    ),
                  ),
                ),
                Expanded(child: _richParagraph(context, olMatch.group(2)!)),
              ],
            ),
          ),
        );
        i++;
        continue;
      }

      // Regular paragraph (group consecutive plain lines)
      final paraLines = <String>[rawLine];
      i++;
      while (i < lines.length) {
        final nextRaw = lines[i];
        final next = nextRaw.trim();
        if (next.isEmpty ||
            next.startsWith('#') ||
            next.startsWith('```') ||
            next.startsWith('>') ||
            imgRegex.hasMatch(next) ||
            hrRegex.hasMatch(next) ||
            ulRegex.hasMatch(next) ||
            olRegex.hasMatch(next) ||
            (next.contains('|') &&
                i + 1 < lines.length &&
                _isTableSeparatorLine(lines[i + 1]))) {
          break;
        }
        paraLines.add(nextRaw);
        i++;
      }
      blocks.add(
        Padding(
          padding: const EdgeInsets.only(bottom: 8),
          child: _richParagraph(context, paraLines.join('\n')),
        ),
      );
    }

    return SelectionArea(
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: blocks),
    );
  }
}

class _PortalHomeScreenState extends State<PortalHomeScreen> {
  Map<String, dynamic>? _mySummary;
  Map<String, dynamic>? _clientDownloads;
  List<Map<String, dynamic>> _announcements = [];
  bool _loading = true;
  int _catFilter = 0;

  @override
  void initState() {
    super.initState();
    widget.api.addListener(_onApiChanged);
    _refresh();
  }

  @override
  void dispose() {
    widget.api.removeListener(_onApiChanged);
    super.dispose();
  }

  void _onApiChanged() {
    if (mounted) _refresh();
  }

  Future<void> _refresh() async {
    setState(() => _loading = true);
    final isBound = widget.api.isLoggedIn && widget.api.activeGameUserId != null;
    final results = await Future.wait<dynamic>([
      widget.api.fetchPublicAnnouncements(),
      widget.api.fetchClientDownloads(),
      if (isBound) widget.api.fetchMySummary(),
    ]);
    if (!mounted) return;
    final ann = (results[0] as List<dynamic>).cast<Map<String, dynamic>>();
    final dlRaw = results[1] as Map<String, dynamic>;
    Map<String, dynamic>? sum;
    if (isBound && results.length > 2) {
      final rawSum = results[2] as Map<String, dynamic>;
      if (rawSum['ok'] == true) {
        sum = rawSum;
      }
    }
    setState(() {
      _announcements = ann;
      if (dlRaw['ok'] == true) {
        _clientDownloads = dlRaw;
      }
      _mySummary = sum;
      _loading = false;
    });
  }

  String _fmtBytes(int bytes) {
    if (bytes <= 0) return '0 B';
    const units = ['B', 'KB', 'MB', 'GB'];
    var v = bytes.toDouble();
    var idx = 0;
    while (v >= 1024 && idx < units.length - 1) {
      v /= 1024;
      idx++;
    }
    return '${v.toStringAsFixed(idx == 0 ? 0 : 1)} ${units[idx]}';
  }

  Widget? _buildClientDownloadsCard(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final dl = _clientDownloads ?? widget.api.clientDownloads;
    if (dl['enabled'] != true) return null;
    final android = (dl['android'] as Map<String, dynamic>?) ?? const {};
    final ios = (dl['ios'] as Map<String, dynamic>?) ?? const {};
    final aStatus = (android['status'] ?? 'missing').toString();
    final iStatus = (ios['status'] ?? 'missing').toString();
    final showAndroid = aStatus == 'ready' || aStatus == 'patching';
    final showIos = iStatus == 'ready' || iStatus == 'patching';
    if (!showAndroid && !showIos) return null;

    final requireLogin = dl['require_login_to_download'] == true;
    final targetApi = (dl['api_url'] ?? '').toString().trim();

    Widget buildPlatformCard({
      required String platform,
      required IconData icon,
      required String title,
      required String tip,
      required Map<String, dynamic> info,
    }) {
      final ready = info['ready'] == true;
      final patching = info['status'] == 'patching';
      final ver = (info['client_version'] ?? '').toString().trim();
      final size = (info['size'] as num?)?.toInt() ?? 0;
      final sha = (info['sha256'] ?? '').toString().trim();
      final shortSha = sha.length >= 10 ? sha.substring(0, 10) : sha;
      final fname = (info['filename'] ?? '').toString().trim();

      return Container(
        padding: const EdgeInsets.all(14),
        decoration: BoxDecoration(
          color: cs.surface,
          borderRadius: BorderRadius.circular(16),
          border: Border.all(color: cs.outlineVariant.withValues(alpha: 0.45)),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(icon, size: 20, color: cs.primary),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    title,
                    style: tt.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                  ),
                ),
                if (ver.isNotEmpty)
                  InlineBadge(
                    label: 'v$ver',
                    backgroundColor: cs.primaryContainer,
                    foregroundColor: cs.onPrimaryContainer,
                  ),
              ],
            ),
            const SizedBox(height: 6),
            Text(
              tip,
              style: tt.bodySmall?.copyWith(color: cs.onSurfaceVariant),
            ),
            const SizedBox(height: 10),
            if (patching) ...[
              const LinearProgressIndicator(),
              const SizedBox(height: 6),
              Text(
                context.tr('portal_client_dl_patching'),
                style: tt.labelSmall?.copyWith(color: cs.onSurfaceVariant),
              ),
            ] else if (ready) ...[
              Wrap(
                spacing: 8,
                runSpacing: 4,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  if (fname.isNotEmpty)
                    Text(
                      fname,
                      style: tt.labelSmall?.copyWith(fontFamily: 'monospace'),
                    ),
                  if (size > 0)
                    InlineBadge(
                      label: _fmtBytes(size),
                      backgroundColor: cs.surfaceContainerHighest,
                      foregroundColor: cs.onSurfaceVariant,
                    ),
                  if (shortSha.isNotEmpty)
                    Text(
                      'SHA256: $shortSha…',
                      style: tt.labelSmall?.copyWith(
                        fontFamily: 'monospace',
                        color: cs.onSurfaceVariant,
                      ),
                    ),
                ],
              ),
              const SizedBox(height: 10),
              FilledButton.icon(
                onPressed: () {
                  if (requireLogin && !widget.api.isLoggedIn) {
                    ScaffoldMessenger.of(context).showSnackBar(
                      SnackBar(
                        content: Text(context.tr('portal_client_dl_login_required')),
                      ),
                    );
                    widget.onOpenLogin?.call();
                    return;
                  }
                  final base = widget.api.baseUrl;
                  final path = '$base/_player/public/clients/$platform';
                  final url = (requireLogin && widget.api.token.isNotEmpty)
                      ? '$path?token=${Uri.encodeQueryComponent(widget.api.token)}'
                      : path;
                  widget.api.openUrl(url);
                },
                icon: const Icon(Icons.download_rounded, size: 18),
                label: Text(context.tr('portal_client_dl_btn')),
              ),
            ],
          ],
        ),
      );
    }

    return ExpressiveHeroCard(
      color: cs.secondaryContainer.withValues(alpha: 0.35),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(Icons.install_mobile_rounded, size: 22, color: cs.primary),
              const SizedBox(width: 8),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      context.tr('portal_client_dl_title'),
                      style: tt.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                    ),
                    Text(
                      targetApi.isNotEmpty
                          ? '${context.tr('portal_client_dl_sub')} · $targetApi'
                          : context.tr('portal_client_dl_sub'),
                      style: tt.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                    ),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          ResponsiveFormRow(
            mobileColumns: 1,
            children: [
              if (showAndroid)
                buildPlatformCard(
                  platform: 'android',
                  icon: Icons.android_rounded,
                  title: context.tr('portal_client_dl_android'),
                  tip: context.tr('portal_client_dl_android_tip'),
                  info: android,
                ),
              if (showIos)
                buildPlatformCard(
                  platform: 'ios',
                  icon: Icons.apple_rounded,
                  title: context.tr('portal_client_dl_ios'),
                  tip: context.tr('portal_client_dl_ios_tip'),
                  info: ios,
                ),
            ],
          ),
        ],
      ),
    );
  }

  String _extractPreviewBanner(Map<String, dynamic> ann) {
    final direct = (ann['banner_path'] ?? '').toString().trim();
    if (direct.isNotEmpty) return direct;
    final body = (ann['body'] ?? ann['content'] ?? '').toString().trim();
    if (body.isEmpty) return '';
    if (body.startsWith('[')) {
      try {
        final decoded = jsonDecode(body);
        if (decoded is List) {
          for (final item in decoded) {
            if (item is Map && (item['Element'] as num?)?.toInt() == 6) {
              final data = (item['Data'] ?? '').toString().trim();
              if (data.isNotEmpty) return data;
            }
          }
        }
      } catch (_) {}
    }
    final imgMatch = RegExp(r'!\[[^\]]*\]\(([^)]+)\)').firstMatch(body);
    return imgMatch?.group(1)?.trim() ?? '';
  }

  String _catLabel(BuildContext context, int cat) {
    if (cat >= 1 && cat <= 6) {
      return context.tr('content_ann_cat$cat');
    }
    return context.tr('content_ann_cat1');
  }

  Color _catBg(ColorScheme cs, int cat) {
    switch (cat) {
      case 2:
        return cs.tertiaryContainer;
      case 3:
      case 4:
        return cs.primaryContainer;
      case 5:
        return cs.secondaryContainer;
      case 6:
        return cs.errorContainer;
      default:
        return cs.surfaceContainerHighest;
    }
  }

  Color _catFg(ColorScheme cs, int cat) {
    switch (cat) {
      case 2:
        return cs.onTertiaryContainer;
      case 3:
      case 4:
        return cs.onPrimaryContainer;
      case 5:
        return cs.onSecondaryContainer;
      case 6:
        return cs.onErrorContainer;
      default:
        return cs.onSurfaceVariant;
    }
  }

  String _fmtDate(String raw) {
    if (raw.trim().isEmpty) return '';
    final dt = DateTime.tryParse(raw.trim());
    if (dt == null) return raw.trim();
    final l = dt.toLocal();
    String p2(int n) => n.toString().padLeft(2, '0');
    return '${l.year}-${p2(l.month)}-${p2(l.day)} ${p2(l.hour)}:${p2(l.minute)}';
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final portal = widget.api.portalConfig;
    final siteTitle = (portal['site_title'] ?? 'Sirius').toString();
    final webUser = widget.api.webUser ?? {};
    final uname = (webUser['username'] ?? '').toString();
    final isBound = widget.api.isLoggedIn && widget.api.activeGameUserId != null && _mySummary != null;

    final userObj = (_mySummary?['user'] as Map<String, dynamic>?) ?? {};
    final profile = (_mySummary?['profile'] as Map<String, dynamic>?) ?? {};
    final currency = (_mySummary?['currency'] as Map<String, dynamic>?) ?? {};
    final scoreStats = (_mySummary?['score_stats'] as Map<String, dynamic>?) ?? {};
    final playerName = '${profile['name'] ?? userObj['name'] ?? (uname.isNotEmpty ? uname : 'Actor')}';
    final mainCharId = ((profile['main_character_master_id'] ?? userObj['main_character_master_id']) as num?)?.toInt() ?? 0;
    final rank = userObj['player_rank'] ?? profile['rank'] ?? 1;
    final playerRate = profile['player_rate'] ?? userObj['player_rate'] ?? 0;
    final jewelTotal = ((currency['free_jewel'] as num?)?.toInt() ?? 0) + ((currency['paid_jewel'] as num?)?.toInt() ?? 0);
    final apCount = scoreStats['ap_count'] ?? 0;
    final fcCount = scoreStats['fc_count'] ?? 0;

    final filteredAnn = _catFilter == 0
        ? _announcements
        : _announcements.where((a) {
            final c = (a['notification_category'] ?? a['category'] ?? 1) as int;
            return c == _catFilter;
          }).toList();

    return RefreshIndicator(
      onRefresh: _refresh,
      child: ResponsiveBody(
        children: [
          ExpressiveHeroCard(
            color: cs.primaryContainer.withValues(alpha: 0.42),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (isBound) ...[
                  Row(
                    children: [
                      mainCharId > 0
                          ? GameAssetImage.asset(
                              kind: 'character',
                              id: mainCharId,
                              baseUrl: widget.api.baseUrl,
                              thumbWidth: 128,
                              width: 48,
                              height: 48,
                              borderRadius: 14,
                              fallbackIcon: Icons.person,
                              caption: playerName,
                            )
                          : CircleAvatar(
                              radius: 24,
                              child: Text(playerName.isNotEmpty ? playerName[0].toUpperCase() : 'A'),
                            ),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              context.trFmt('portal_home_welcome', {'name': playerName}),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: Theme.of(context).textTheme.titleMedium?.copyWith(
                                    fontWeight: FontWeight.w700,
                                    color: cs.onPrimaryContainer,
                                  ),
                            ),
                            if (uname.isNotEmpty)
                              Text(
                                '@$uname · UID ${widget.api.activeGameUserId}',
                                style: Theme.of(context).textTheme.labelSmall?.copyWith(
                                      color: cs.onPrimaryContainer.withValues(alpha: 0.78),
                                    ),
                              ),
                          ],
                        ),
                      ),
                      IconButton(
                        tooltip: context.tr('common_refresh'),
                        onPressed: _refresh,
                        icon: const Icon(Icons.refresh),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  MetricGrid(
                    mobileColumns: 2,
                    wideColumns: 4,
                    items: [
                      MetricItem(
                        label: 'Rank',
                        value: 'Lv.$rank',
                        containerColor: cs.surface,
                      ),
                      MetricItem(
                        label: 'Rate',
                        value: '$playerRate',
                        containerColor: cs.primaryContainer,
                        contentColor: cs.onPrimaryContainer,
                      ),
                      MetricItem(
                        label: context.tr('thing_type_13'),
                        value: '$jewelTotal',
                        containerColor: cs.surface,
                      ),
                      MetricItem(
                        label: 'AP / FC',
                        value: '$apCount / $fcCount',
                        containerColor: cs.surface,
                      ),
                    ],
                  ),
                ] else ...[
                  Row(
                    children: [
                      Icon(Icons.auto_awesome, size: 22, color: cs.onPrimaryContainer),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              siteTitle.isEmpty ? 'Sirius' : siteTitle,
                              style: Theme.of(context).textTheme.titleMedium?.copyWith(
                                    fontWeight: FontWeight.w700,
                                    color: cs.onPrimaryContainer,
                                  ),
                            ),
                            Text(
                              context.tr('portal_home_guest_sub'),
                              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                                    color: cs.onPrimaryContainer.withValues(alpha: 0.8),
                                  ),
                            ),
                          ],
                        ),
                      ),
                      IconButton(
                        tooltip: context.tr('common_refresh'),
                        onPressed: _refresh,
                        icon: const Icon(Icons.refresh),
                      ),
                    ],
                  ),
                ],
                const SizedBox(height: 12),
                if (_loading && _announcements.isEmpty) ...[
                  const LinearProgressIndicator(),
                  const SizedBox(height: 12),
                ],
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    if (!widget.api.isLoggedIn && widget.onOpenLogin != null)
                      FilledButton.icon(
                        onPressed: widget.onOpenLogin,
                        icon: const Icon(Icons.login_rounded, size: 18),
                        label: Text(context.tr('portal_login_register')),
                      )
                    else if (widget.api.isLoggedIn && widget.api.activeGameUserId == null && widget.onNavigateTab != null)
                      FilledButton.icon(
                        onPressed: () => widget.onNavigateTab!(1),
                        icon: const Icon(Icons.person_add_alt_1, size: 18),
                        label: Text(context.tr('portal_onboard_title')),
                      ),
                    if (widget.onNavigateTab != null) ...[
                      if (isBound)
                        ActionChip(
                          avatar: const Icon(Icons.person_outline, size: 16),
                          label: Text(context.tr('portal_tab_profile')),
                          onPressed: () => widget.onNavigateTab!(1),
                        ),
                      ActionChip(
                        avatar: const Icon(Icons.leaderboard_outlined, size: 16),
                        label: Text(context.tr('portal_tab_community')),
                        onPressed: () => widget.onNavigateTab!(2),
                      ),
                      ActionChip(
                        avatar: const Icon(Icons.music_note_outlined, size: 16),
                        label: Text(context.tr('portal_tab_charts')),
                        onPressed: () => widget.onNavigateTab!(3),
                      ),
                    ],
                  ],
                ),
              ],
            ),
          ),
          if (_buildClientDownloadsCard(context) case final clientCard?) ...[
            const SizedBox(height: 14),
            clientCard,
          ],
          const SizedBox(height: 18),
          SectionHeader(
            title: context.trFmt('portal_ann_header', {'n': _announcements.length}),
            trailing: (widget.isAdmin && widget.onOpenAdminAnnouncements != null)
                ? FilledButton.tonalIcon(
                    onPressed: widget.onOpenAdminAnnouncements,
                    icon: const Icon(Icons.edit_note, size: 18),
                    label: Text(context.tr('ann_maintain_btn')),
                  )
                : null,
          ),
          const SizedBox(height: 10),
          HorizontalFilterBar(
            children: [
              ExpressiveFilterChip(
                label: context.tr('common_all'),
                selected: _catFilter == 0,
                onSelected: () => setState(() => _catFilter = 0),
              ),
              for (final c in [1, 2, 3, 4, 5, 6])
                ExpressiveFilterChip(
                  label: _catLabel(context, c),
                  selected: _catFilter == c,
                  onSelected: () => setState(() => _catFilter = c),
                ),
            ],
          ),
          const SizedBox(height: 10),
          if (filteredAnn.isEmpty)
            EmptyStateBox(
              message: context.tr('content_ann_empty'),
              icon: Icons.campaign_outlined,
            )
          else
            ExpressiveListGroup(
              children: filteredAnn.map((a) {
                final title = (a['title'] ?? context.tr('content_tab_ann')).toString();
                final previewBanner = _extractPreviewBanner(a);
                final cat = (a['notification_category'] ?? a['category'] ?? 1) as int;
                final sortOrder = (a['sort_order'] as num?)?.toInt() ?? 0;
                final posted = _fmtDate((a['posting_at'] ?? '').toString());
                return InkWell(
                  onTap: () {
                    Navigator.of(context).push<void>(
                      MaterialPageRoute(
                        builder: (_) => PortalAnnouncementDetailPage(
                          announcement: a,
                          baseUrl: widget.api.baseUrl,
                        ),
                      ),
                    );
                  },
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (previewBanner.isNotEmpty)
                        Padding(
                          padding: const EdgeInsets.fromLTRB(12, 12, 12, 0),
                          child: GameAssetImage.fromUrl(
                            path: previewBanner,
                            baseUrl: widget.api.baseUrl,
                            width: double.infinity,
                            height: 156,
                            fit: BoxFit.cover,
                            borderRadius: 14,
                            enableLightbox: false,
                          ),
                        ),
                      Padding(
                        padding: const EdgeInsets.fromLTRB(16, 12, 12, 14),
                        child: Row(
                          children: [
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Row(
                                    children: [
                                      if (sortOrder < 0)
                                        Padding(
                                          padding: const EdgeInsets.only(right: 6),
                                          child: Icon(Icons.push_pin, size: 15, color: cs.primary),
                                        ),
                                      Expanded(
                                        child: Text(
                                          title,
                                          maxLines: 2,
                                          overflow: TextOverflow.ellipsis,
                                          style: const TextStyle(fontWeight: FontWeight.w600),
                                        ),
                                      ),
                                    ],
                                  ),
                                  const SizedBox(height: 6),
                                  Wrap(
                                    spacing: 8,
                                    runSpacing: 4,
                                    crossAxisAlignment: WrapCrossAlignment.center,
                                    children: [
                                      InlineBadge(
                                        label: _catLabel(context, cat),
                                        backgroundColor: _catBg(cs, cat),
                                        foregroundColor: _catFg(cs, cat),
                                      ),
                                      if (posted.isNotEmpty)
                                        Text(
                                          posted,
                                          style: TextStyle(fontSize: 11, color: cs.onSurfaceVariant),
                                        ),
                                    ],
                                  ),
                                ],
                              ),
                            ),
                            const SizedBox(width: 8),
                            Icon(Icons.chevron_right, size: 20, color: cs.onSurfaceVariant),
                          ],
                        ),
                      ),
                    ],
                  ),
                );
              }).toList(),
            ),
        ],
      ),
    );
  }
}

class PortalAnnouncementDetailPage extends StatelessWidget {
  final Map<String, dynamic> announcement;
  final String? baseUrl;

  const PortalAnnouncementDetailPage({
    super.key,
    required this.announcement,
    this.baseUrl,
  });

  String _catLabel(BuildContext context, int cat) {
    if (cat >= 1 && cat <= 6) {
      return context.tr('content_ann_cat$cat');
    }
    return context.tr('content_ann_cat1');
  }

  Color _catBg(ColorScheme cs, int cat) {
    switch (cat) {
      case 2:
        return cs.tertiaryContainer;
      case 3:
      case 4:
        return cs.primaryContainer;
      case 5:
        return cs.secondaryContainer;
      case 6:
        return cs.errorContainer;
      default:
        return cs.surfaceContainerHighest;
    }
  }

  Color _catFg(ColorScheme cs, int cat) {
    switch (cat) {
      case 2:
        return cs.onTertiaryContainer;
      case 3:
      case 4:
        return cs.onPrimaryContainer;
      case 5:
        return cs.onSecondaryContainer;
      case 6:
        return cs.onErrorContainer;
      default:
        return cs.onSurfaceVariant;
    }
  }

  String _fmtDate(String raw) {
    if (raw.trim().isEmpty) return '';
    final dt = DateTime.tryParse(raw.trim());
    if (dt == null) return raw.trim();
    final l = dt.toLocal();
    String p2(int n) => n.toString().padLeft(2, '0');
    return '${l.year}-${p2(l.month)}-${p2(l.day)} ${p2(l.hour)}:${p2(l.minute)}';
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final title = (announcement['title'] ?? context.tr('content_tab_ann')).toString();
    final body = (announcement['body'] ?? announcement['content'] ?? '').toString();
    final bannerPath = (announcement['banner_path'] ?? '').toString().trim();
    final cat = (announcement['notification_category'] ?? announcement['category'] ?? 1) as int;
    final sortOrder = (announcement['sort_order'] as num?)?.toInt() ?? 0;
    final posted = _fmtDate((announcement['posting_at'] ?? '').toString());

    return Scaffold(
      appBar: AppBar(title: Text(context.tr('ann_detail_title'))),
      body: ResponsiveBody(
        children: [
          if (bannerPath.isNotEmpty) ...[
            GameAssetImage.fromUrl(
              path: bannerPath,
              baseUrl: baseUrl,
              width: double.infinity,
              height: 220,
              fit: BoxFit.cover,
              borderRadius: 20,
              enableLightbox: true,
              caption: title,
            ),
            const SizedBox(height: 16),
          ],
          ExpressiveHeroCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Wrap(
                  spacing: 8,
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    if (sortOrder < 0)
                      Icon(Icons.push_pin, size: 16, color: cs.primary),
                    InlineBadge(
                      label: _catLabel(context, cat),
                      backgroundColor: _catBg(cs, cat),
                      foregroundColor: _catFg(cs, cat),
                    ),
                    if (posted.isNotEmpty)
                      Text(
                        posted,
                        style: tt.labelMedium?.copyWith(color: cs.onSurfaceVariant),
                      ),
                  ],
                ),
                const SizedBox(height: 10),
                Text(
                  title,
                  style: tt.headlineSmall?.copyWith(fontWeight: FontWeight.w700),
                ),
              ],
            ),
          ),
          const SizedBox(height: 14),
          ExpressiveHeroCard(
            child: body.trim().isEmpty
                ? EmptyStateBox(
                    message: context.tr('ann_empty_body'),
                    icon: Icons.article_outlined,
                  )
                : AnnouncementRichBody(body: body, baseUrl: baseUrl),
          ),
        ],
      ),
    );
  }
}
