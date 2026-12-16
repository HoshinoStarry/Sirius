import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/player_api.dart';
import '../ui/app_widgets.dart';

class PortalClientDownloadPage extends StatefulWidget {
  final PlayerApi api;
  final VoidCallback? onOpenLogin;

  const PortalClientDownloadPage({
    super.key,
    required this.api,
    this.onOpenLogin,
  });

  @override
  State<PortalClientDownloadPage> createState() =>
      _PortalClientDownloadPageState();
}

class _PortalClientDownloadPageState extends State<PortalClientDownloadPage> {
  Map<String, dynamic>? _data;
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  Future<void> _refresh() async {
    setState(() => _loading = true);
    final res = await widget.api.fetchClientDownloads();
    if (!mounted) return;
    setState(() {
      if (res['ok'] == true) {
        _data = res;
      }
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

  void _startDownload(String platform, bool requireLogin) {
    if (requireLogin && !widget.api.isLoggedIn) {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(context.tr('portal_client_dl_login_required'))),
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
  }

  Widget _buildPlatformCard(
    BuildContext context, {
    required String platform,
    required IconData icon,
    required String title,
    required Map<String, dynamic> info,
    required bool requireLogin,
  }) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final status = (info['status'] ?? 'missing').toString();
    final ready = info['ready'] == true;
    final patching = status == 'patching';
    final ver = (info['client_version'] ?? '').toString().trim();
    final size = (info['size'] as num?)?.toInt() ?? 0;

    return ExpressiveHeroCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: 22, color: cs.primary),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  title,
                  style: tt.titleMedium?.copyWith(fontWeight: FontWeight.w700),
                ),
              ),
              if (ver.isNotEmpty)
                InlineBadge(
                  label: 'v$ver',
                  backgroundColor: cs.primaryContainer,
                  foregroundColor: cs.onPrimaryContainer,
                ),
              if (size > 0) ...[
                const SizedBox(width: 6),
                InlineBadge(
                  label: _fmtBytes(size),
                  backgroundColor: cs.surfaceContainerHighest,
                  foregroundColor: cs.onSurfaceVariant,
                ),
              ],
            ],
          ),
          const SizedBox(height: 12),
          if (patching)
            const LinearProgressIndicator()
          else if (ready)
            FilledButton.icon(
              onPressed: () => _startDownload(platform, requireLogin),
              icon: const Icon(Icons.download_rounded, size: 18),
              label: Text(context.tr('portal_client_dl_btn')),
            ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final dl = _data ?? widget.api.clientDownloads;
    final enabled = dl['enabled'] == true;
    final requireLogin = dl['require_login_to_download'] == true;
    final android = (dl['android'] as Map<String, dynamic>?) ?? const {};
    final ios = (dl['ios'] as Map<String, dynamic>?) ?? const {};
    final hasAny = enabled &&
        ((android['ready'] == true || android['status'] == 'patching') ||
            (ios['ready'] == true || ios['status'] == 'patching'));

    return Scaffold(
      appBar: AppBar(
        title: Text(context.tr('portal_client_dl_page_title')),
        actions: [
          IconButton(
            tooltip: context.tr('common_refresh'),
            onPressed: _refresh,
            icon: const Icon(Icons.refresh),
          ),
        ],
      ),
      body: RefreshIndicator(
        onRefresh: _refresh,
        child: ResponsiveBody(
          children: [
            if (_loading && _data == null) const LinearProgressIndicator(),
            if (!hasAny)
              EmptyStateBox(
                message: context.tr('portal_client_dl_empty'),
                icon: Icons.download_for_offline_outlined,
              )
            else
              ResponsiveFormRow(
                mobileColumns: 1,
                children: [
                  if (android['ready'] == true ||
                      android['status'] == 'patching')
                    _buildPlatformCard(
                      context,
                      platform: 'android',
                      icon: Icons.android_rounded,
                      title: context.tr('portal_client_dl_android'),
                      info: android,
                      requireLogin: requireLogin,
                    ),
                  if (ios['ready'] == true || ios['status'] == 'patching')
                    _buildPlatformCard(
                      context,
                      platform: 'ios',
                      icon: Icons.apple_rounded,
                      title: context.tr('portal_client_dl_ios'),
                      info: ios,
                      requireLogin: requireLogin,
                    ),
                ],
              ),
          ],
        ),
      ),
    );
  }
}
