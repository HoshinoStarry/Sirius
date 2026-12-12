import 'dart:js_interop';
import 'dart:js_interop_unsafe';
import 'dart:ui_web' as ui_web;
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/web_download_web.dart';

@JS('document.createElement')
external JSObject _createElement(String tag);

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

class ChartViewerFrame extends StatefulWidget {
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
  State<ChartViewerFrame> createState() => _ChartViewerFrameState();
}

class _ChartViewerFrameState extends State<ChartViewerFrame> {
  static int _seq = 0;
  late final String _viewType;
  late final String _embedUrl;

  @override
  void initState() {
    super.initState();
    _seq++;
    _viewType = 'sirius-chart-viewer-$_seq';
    _embedUrl = buildChartViewerEmbedUrl(
      viewerBaseUrl: widget.viewerBaseUrl,
      chartRawUrl: widget.chartRawUrl,
      audioUrl: widget.audioUrl,
      chartFileName: widget.chartFileName,
    );
    ui_web.platformViewRegistry.registerViewFactory(_viewType, (int _) {
      final iframe = _createElement('iframe');
      iframe.setProperty('src'.toJS, _embedUrl.toJS);
      iframe.setProperty('allow'.toJS, 'autoplay; fullscreen'.toJS);
      final style = iframe.getProperty<JSObject>('style'.toJS);
      style.setProperty('border'.toJS, 'none'.toJS);
      style.setProperty('width'.toJS, '100%'.toJS);
      style.setProperty('height'.toJS, '100%'.toJS);
      return iframe;
    });
  }

  @override
  Widget build(BuildContext context) {
    final frame = ClipRRect(
      borderRadius: BorderRadius.circular(14),
      child: HtmlElementView(viewType: _viewType),
    );
    if (!widget.showHeader) return frame;
    return Column(
      children: [
        Row(
          children: [
            Expanded(
              child: Text(
                widget.chartFileName,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600),
              ),
            ),
            TextButton.icon(
              onPressed: () => openBrowserUrl(_embedUrl),
              icon: const Icon(Icons.open_in_new, size: 16),
              label: Text(context.tr('chart_open_new_tab')),
            ),
          ],
        ),
        const SizedBox(height: 8),
        Expanded(child: frame),
      ],
    );
  }
}
