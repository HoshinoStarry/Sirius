import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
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

  String _fmtDate(String raw) {
    if (raw.trim().isEmpty) return '';
    final dt = DateTime.tryParse(raw.trim());
    if (dt == null) return raw.trim();
    final l = dt.toLocal();
    String p2(int n) => n.toString().padLeft(2, '0');
    return '${l.year}-${p2(l.month)}-${p2(l.day)} ${p2(l.hour)}:${p2(l.minute)}';
  }

  Future<void> _copySha(String sha) async {
    final copiedMsg = context.tr('common_copied');
    final ok = await copyTextToClipboard(sha);
    if (!mounted || !ok) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(copiedMsg)),
    );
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
    required String tip,
    required Map<String, dynamic> info,
    required bool requireLogin,
  }) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final status = (info['status'] ?? 'missing').toString();
    final ready = info['ready'] == true;
    final patching = status == 'patching';
    final ver = (info['client_version'] ?? '').toString().trim();
    final fname = (info['filename'] ?? '').toString().trim();
    final size = (info['size'] as num?)?.toInt() ?? 0;
    final sha = (info['sha256'] ?? '').toString().trim();
    final patchedAt = _fmtDate((info['patched_at'] ?? '').toString());

    return ExpressiveHeroCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(icon, size: 24, color: cs.primary),
              const SizedBox(width: 10),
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
            ],
          ),
          const SizedBox(height: 8),
          Text(
            tip,
            style: tt.bodySmall?.copyWith(color: cs.onSurfaceVariant),
          ),
          const SizedBox(height: 12),
          if (patching) ...[
            const LinearProgressIndicator(),
            const SizedBox(height: 8),
            Text(
              context.tr('portal_client_dl_patching'),
              style: tt.bodySmall?.copyWith(color: cs.onSurfaceVariant),
            ),
          ] else if (ready) ...[
            Wrap(
              spacing: 8,
              runSpacing: 6,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                if (fname.isNotEmpty)
                  Text(
                    fname,
                    style: tt.bodySmall?.copyWith(fontFamily: 'monospace'),
                  ),
                if (size > 0)
                  InlineBadge(
                    label: _fmtBytes(size),
                    backgroundColor: cs.surfaceContainerHighest,
                    foregroundColor: cs.onSurfaceVariant,
                  ),
                if (patchedAt.isNotEmpty)
                  Text(
                    patchedAt,
                    style: tt.labelSmall?.copyWith(color: cs.onSurfaceVariant),
                  ),
              ],
            ),
            if (sha.isNotEmpty) ...[
              const SizedBox(height: 8),
              Row(
                children: [
                  Expanded(
                    child: SelectableText(
                      'SHA-256: $sha',
                      style: tt.labelSmall?.copyWith(
                        fontFamily: 'monospace',
                        color: cs.onSurfaceVariant,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: context.tr('portal_client_dl_copy_sha'),
                    onPressed: () => _copySha(sha),
                    icon: const Icon(Icons.copy_rounded, size: 18),
                  ),
                ],
              ),
            ],
            const SizedBox(height: 12),
            FilledButton.icon(
              onPressed: () => _startDownload(platform, requireLogin),
              icon: const Icon(Icons.download_rounded, size: 18),
              label: Text(context.tr('portal_client_dl_btn')),
            ),
          ] else ...[
            Text(
              context.tr('settings_cp_status_missing'),
              style: tt.bodySmall?.copyWith(color: cs.onSurfaceVariant),
            ),
          ],
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;
    final dl = _data ?? widget.api.clientDownloads;
    final enabled = dl['enabled'] == true;
    final requireLogin = dl['require_login_to_download'] == true;
    final targetApi = (dl['api_url'] ?? '').toString().trim();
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
            ExpressiveHeroCard(
              color: cs.primaryContainer.withValues(alpha: 0.42),
              child: Row(
                children: [
                  Icon(
                    Icons.install_mobile_rounded,
                    size: 28,
                    color: cs.onPrimaryContainer,
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          context.tr('portal_client_dl_title'),
                          style: tt.titleMedium?.copyWith(
                            fontWeight: FontWeight.w700,
                            color: cs.onPrimaryContainer,
                          ),
                        ),
                        const SizedBox(height: 4),
                        Text(
                          targetApi.isNotEmpty
                              ? '${context.tr('portal_client_dl_sub')} · $targetApi'
                              : context.tr('portal_client_dl_sub'),
                          style: tt.bodySmall?.copyWith(
                            color: cs.onPrimaryContainer.withValues(alpha: 0.85),
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 16),
            if (!hasAny)
              EmptyStateBox(
                message: context.tr('portal_client_dl_empty'),
                icon: Icons.download_for_offline_outlined,
              )
            else ...[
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
                      tip: context.tr('portal_client_dl_android_tip'),
                      info: android,
                      requireLogin: requireLogin,
                    ),
                  if (ios['ready'] == true || ios['status'] == 'patching')
                    _buildPlatformCard(
                      context,
                      platform: 'ios',
                      icon: Icons.apple_rounded,
                      title: context.tr('portal_client_dl_ios'),
                      tip: context.tr('portal_client_dl_ios_tip'),
                      info: ios,
                      requireLogin: requireLogin,
                    ),
                ],
              ),
              const SizedBox(height: 16),
              ExpressiveHeroCard(
                color: cs.surfaceContainerHigh,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Icon(Icons.help_outline, size: 18, color: cs.primary),
                        const SizedBox(width: 8),
                        Text(
                          context.tr('portal_client_dl_guide_title'),
                          style: tt.titleSmall?.copyWith(
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 8),
                    Text(
                      context.tr('portal_client_dl_guide_android'),
                      style: tt.bodySmall,
                    ),
                    const SizedBox(height: 6),
                    Text(
                      context.tr('portal_client_dl_guide_ios'),
                      style: tt.bodySmall,
                    ),
                  ],
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
