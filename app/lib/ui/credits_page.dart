import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/clipboard_helper.dart';
import '../services/player_storage_stub.dart'
    if (dart.library.js_interop) '../services/player_storage_web.dart' as storage;
import 'app_widgets.dart';

class CreditsPage extends StatelessWidget {
  const CreditsPage({super.key});

  Future<void> _openOrCopyUrl(BuildContext context, String url) async {
    if (storage.openExternalUrl(url)) return;
    final copiedMsg = context.tr('common_copied');
    final ok = await copyTextToClipboard(url);
    if (!context.mounted || !ok) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(copiedMsg)));
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final tt = Theme.of(context).textTheme;

    return Scaffold(
      appBar: AppBar(title: Text(context.tr('credits_title'))),
      body: ResponsiveBody(
        children: [
          Material(
            color: cs.primaryContainer.withValues(alpha: 0.42),
            borderRadius: BorderRadius.circular(28),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              onTap: () => _openOrCopyUrl(
                context,
                'https://github.com/HoshinoStarry/Sirius',
              ),
              child: Padding(
                padding: const EdgeInsets.all(20),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        ClipRRect(
                          borderRadius: BorderRadius.circular(16),
                          child: Image.asset(
                            'assets/app_icon.png',
                            width: 52,
                            height: 52,
                          ),
                        ),
                        const SizedBox(width: 14),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                'Sirius',
                                style: tt.headlineSmall?.copyWith(
                                  fontWeight: FontWeight.w800,
                                  color: cs.onPrimaryContainer,
                                ),
                              ),
                              const SizedBox(height: 2),
                              Text(
                                'HoshinoStarry/Sirius · v1.0.0 · GPL-3.0',
                                style: tt.bodySmall?.copyWith(
                                  color: cs.onPrimaryContainer.withValues(alpha: 0.8),
                                ),
                              ),
                            ],
                          ),
                        ),
                        Icon(
                          kIsWeb ? Icons.open_in_new : Icons.copy,
                          size: 18,
                          color: cs.onPrimaryContainer.withValues(alpha: 0.75),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    Text(
                      context.tr('credits_intro'),
                      style: tt.bodyMedium?.copyWith(
                        color: cs.onPrimaryContainer.withValues(alpha: 0.92),
                        height: 1.5,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
          const SizedBox(height: 18),
          SectionHeader(title: context.tr('credits_author_title')),
          const SizedBox(height: 10),
          ExpressiveListGroup(
            children: [
              ListTile(
                leading: ClipOval(
                  child: Image.network(
                    'https://avatars.githubusercontent.com/u/29855441?v=4&s=160',
                    width: 42,
                    height: 42,
                    fit: BoxFit.cover,
                    errorBuilder: (_, _, _) => CircleAvatar(
                      radius: 21,
                      backgroundColor: cs.primaryContainer,
                      child: Icon(
                        Icons.person_outline_rounded,
                        size: 22,
                        color: cs.onPrimaryContainer,
                      ),
                    ),
                  ),
                ),
                title: const Text(
                  'HoshinoStarry',
                  style: TextStyle(fontWeight: FontWeight.w600),
                ),
                subtitle: const Text('github.com/HoshinoStarry'),
                trailing: Icon(
                  kIsWeb ? Icons.open_in_new : Icons.copy,
                  size: 18,
                  color: cs.onSurfaceVariant,
                ),
                onTap: () => _openOrCopyUrl(
                  context,
                  'https://github.com/HoshinoStarry',
                ),
              ),
            ],
          ),
          const SizedBox(height: 18),
          SectionHeader(title: context.tr('credits_section_upstream')),
          const SizedBox(height: 10),
          ExpressiveListGroup(
            children: [
              for (final item in [
                (
                  'UnknownSekai/server-of-dreams',
                  'credits_upstream_sod',
                  'https://github.com/UnknownSekai/server-of-dreams',
                ),
                (
                  'Ryota537/asset-of-dreams',
                  'credits_upstream_aod',
                  'https://github.com/Ryota537/asset-of-dreams',
                ),
                (
                  'TeamOpenSirius/SiriusChartViewer',
                  'credits_upstream_viewer',
                  'https://github.com/TeamOpenSirius/SiriusChartViewer',
                ),
              ])
                ListTile(
                  leading: const Icon(Icons.code_rounded, size: 20),
                  title: Text(
                    item.$1,
                    style: const TextStyle(fontWeight: FontWeight.w600),
                  ),
                  subtitle: Text(context.tr(item.$2)),
                  trailing: Icon(
                    kIsWeb ? Icons.open_in_new : Icons.copy,
                    size: 18,
                    color: cs.onSurfaceVariant,
                  ),
                  onTap: () => _openOrCopyUrl(context, item.$3),
                ),
            ],
          ),
          const SizedBox(height: 18),
          SectionHeader(title: context.tr('credits_section_license')),
          const SizedBox(height: 10),
          ExpressiveListGroup(
            children: [
              Padding(
                padding: const EdgeInsets.all(16),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      context.tr('credits_license_desc'),
                      style: tt.bodySmall?.copyWith(color: cs.onSurface, height: 1.5),
                    ),
                    const SizedBox(height: 8),
                    Text(
                      context.tr('credits_disclaimer'),
                      style: tt.bodySmall?.copyWith(
                        color: cs.onSurfaceVariant,
                        height: 1.5,
                      ),
                    ),
                  ],
                ),
              ),
              ListTile(
                leading: const Icon(Icons.description_outlined, size: 20),
                title: Text(context.tr('credits_oss_licenses')),
                trailing: const Icon(Icons.chevron_right, size: 20),
                onTap: () => showLicensePage(
                  context: context,
                  applicationName: 'Sirius',
                  applicationVersion: '1.0.0',
                  applicationIcon: Padding(
                    padding: const EdgeInsets.all(8),
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(14),
                      child: Image.asset('assets/app_icon.png', width: 48, height: 48),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
