import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';

String buildChartViewerEmbedUrl({
  required String viewerBaseUrl,
  required String chartRawUrl,
  String? audioUrl,
  required String chartFileName,
}) {
  final base = viewerBaseUrl.trim().isEmpty
      ? 'https://teamopensirius.github.io/SiriusChartViewer/'
      : viewerBaseUrl.trim();
  final sep = base.contains('?') ? '&' : '?';
  final buf = StringBuffer(
    '$base${sep}chart=${Uri.encodeComponent(chartRawUrl)}&name=${Uri.encodeComponent(chartFileName)}',
  );
  if (audioUrl != null && audioUrl.isNotEmpty) {
    buf.write('&music=${Uri.encodeComponent(audioUrl)}');
  }
  return buf.toString();
}

class ChartViewerFrame extends StatelessWidget {
  final String viewerBaseUrl;
  final String chartRawUrl;
  final String? audioUrl;
  final String chartFileName;
  final bool showHeader;

  const ChartViewerFrame({
    super.key,
    required this.viewerBaseUrl,
    required this.chartRawUrl,
    this.audioUrl,
    required this.chartFileName,
    this.showHeader = true,
  });

  @override
  Widget build(BuildContext context) {
    if (!showHeader) {
      return Card(
        child: Center(
          child: Padding(
            padding: const EdgeInsets.all(20),
            child: Text(
              context.tr('chart_3d_web_only'),
              style: Theme.of(context).textTheme.bodyMedium,
            ),
          ),
        ),
      );
    }
    final embedUrl = buildChartViewerEmbedUrl(
      viewerBaseUrl: viewerBaseUrl,
      chartRawUrl: chartRawUrl,
      audioUrl: audioUrl,
      chartFileName: chartFileName,
    );
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(20),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              context.tr('chart_3d_web_only'),
              style: Theme.of(context).textTheme.bodyMedium,
            ),
            const SizedBox(height: 12),
            SelectableText(
              embedUrl,
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
            const SizedBox(height: 12),
            FilledButton.tonalIcon(
              onPressed: () async {
                final ok = await copyTextToClipboard(embedUrl);
                if (!context.mounted) return;
                ScaffoldMessenger.of(context).showSnackBar(
                  SnackBar(
                    content: Text(
                      context.tr(ok ? 'common_copied' : 'common_op_failed'),
                    ),
                  ),
                );
              },
              icon: const Icon(Icons.copy, size: 18),
              label: Text(context.tr('common_copy')),
            ),
          ],
        ),
      ),
    );
  }
}
