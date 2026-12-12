import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';

String resolveServerBaseUrl([String? override]) {
  final o = override?.trim() ?? '';
  if (o.isNotEmpty) {
    return o.endsWith('/') ? o.substring(0, o.length - 1) : o;
  }
  if (kIsWeb) {
    final origin = Uri.base.origin;
    if (origin.startsWith('http://') || origin.startsWith('https://')) {
      return origin;
    }
  }
  return 'http://127.0.0.1:18080';
}

/// Resolves banner paths or game image specs into a full loadable HTTP URL.
/// Supports:
/// - full http(s):// URLs
/// - `/static/...` or `/_player/assets/image/...`
/// - `game_{kind}_{id}` (e.g. `game_event_20001.png` -> `/_player/assets/image/event/20001?w=720`)
/// - bare uploaded filename (`welcome.png` -> `/static/welcome.png`)
String resolveGameBannerUrl(String rawPath, {String? baseUrl}) {
  var p = rawPath.trim();
  if (p.isEmpty) return '';
  final base = resolveServerBaseUrl(baseUrl);
  if (p.startsWith('http://') || p.startsWith('https://')) {
    return p;
  }
  if (p.startsWith('/')) {
    return '$base$p';
  }
  if (p.startsWith('Resources/Textures/Banners/')) {
    p = p.substring('Resources/Textures/Banners/'.length);
  }
  final stem = p
      .replaceFirst(RegExp(r'\.(png|jpg|jpeg|webp)$', caseSensitive: false), '');
  if (stem.startsWith('game_')) {
    final rest = stem.substring(5);
    final idx = rest.indexOf('_');
    if (idx > 0 && idx < rest.length - 1) {
      final kind = rest.substring(0, idx);
      final id = rest.substring(idx + 1);
      return '$base/_player/assets/image/${Uri.encodeComponent(kind)}/${Uri.encodeComponent(id)}?w=720';
    }
  }
  return '$base/static/${Uri.encodeComponent(p)}';
}

class GameAssetImage extends StatelessWidget {
  final String url;
  final String? fullUrl;
  final double? width;
  final double? height;
  final BoxFit fit;
  final double borderRadius;
  final IconData fallbackIcon;
  final bool enableLightbox;
  final String? caption;

  const GameAssetImage._({
    super.key,
    required this.url,
    this.fullUrl,
    this.width,
    this.height,
    this.fit = BoxFit.cover,
    this.borderRadius = 10,
    this.fallbackIcon = Icons.image_outlined,
    this.enableLightbox = false,
    this.caption,
  });

  factory GameAssetImage.asset({
    Key? key,
    required String kind,
    required dynamic id,
    String? baseUrl,
    int thumbWidth = 256,
    int variant = 0,
    double? width,
    double? height,
    BoxFit fit = BoxFit.cover,
    double borderRadius = 10,
    IconData fallbackIcon = Icons.image_outlined,
    bool enableLightbox = true,
    String? caption,
  }) {
    final idStr = (id ?? '').toString().trim();
    if (idStr.isEmpty || idStr == '0' || idStr == 'null') {
      return GameAssetImage._(
        key: key,
        url: '',
        width: width,
        height: height,
        fit: fit,
        borderRadius: borderRadius,
        fallbackIcon: fallbackIcon,
        enableLightbox: false,
      );
    }
    final base = resolveServerBaseUrl(baseUrl);
    final q = <String>[
      if (thumbWidth > 0) 'w=$thumbWidth',
      if (variant > 0) 'variant=$variant',
    ].join('&');
    final u = '$base/_player/assets/image/${Uri.encodeComponent(kind)}/${Uri.encodeComponent(idStr)}${q.isEmpty ? '' : '?$q'}';
    final fu = '$base/_player/assets/image/${Uri.encodeComponent(kind)}/${Uri.encodeComponent(idStr)}?w=1024${variant > 0 ? '&variant=$variant' : ''}';
    return GameAssetImage._(
      key: key,
      url: u,
      fullUrl: fu,
      width: width,
      height: height,
      fit: fit,
      borderRadius: borderRadius,
      fallbackIcon: fallbackIcon,
      enableLightbox: enableLightbox,
      caption: caption,
    );
  }

  factory GameAssetImage.fromUrl({
    Key? key,
    required String path,
    String? baseUrl,
    double? width,
    double? height,
    BoxFit fit = BoxFit.cover,
    double borderRadius = 12,
    IconData fallbackIcon = Icons.image_outlined,
    bool enableLightbox = true,
    String? caption,
  }) {
    final resolved = resolveGameBannerUrl(path, baseUrl: baseUrl);
    return GameAssetImage._(
      key: key,
      url: resolved,
      fullUrl: resolved,
      width: width,
      height: height,
      fit: fit,
      borderRadius: borderRadius,
      fallbackIcon: fallbackIcon,
      enableLightbox: enableLightbox,
      caption: caption,
    );
  }

  void _openLightbox(BuildContext context) {
    final target = (fullUrl ?? url).trim();
    if (target.isEmpty) return;
    showDialog<void>(
      context: context,
      builder: (ctx) => Dialog(
        clipBehavior: Clip.antiAlias,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 820, maxHeight: 680),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (caption != null && caption!.trim().isNotEmpty)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 12, 8, 4),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          caption!,
                          style: Theme.of(ctx).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w600),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                        ),
                      ),
                      IconButton(
                        icon: const Icon(Icons.close),
                        onPressed: () => Navigator.of(ctx).pop(),
                      ),
                    ],
                  ),
                ),
              Flexible(
                child: InteractiveViewer(
                  child: Padding(
                    padding: const EdgeInsets.all(12),
                    child: Image.network(
                      target,
                      fit: BoxFit.contain,
                      errorBuilder: (_, _, _) => const Padding(
                        padding: EdgeInsets.all(32),
                        child: Icon(Icons.broken_image_outlined, size: 48),
                      ),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    Widget fallback() => Container(
          width: width,
          height: height,
          decoration: BoxDecoration(
            color: cs.surfaceContainerHighest.withValues(alpha: 0.55),
            borderRadius: BorderRadius.circular(borderRadius),
          ),
          child: Icon(
            fallbackIcon,
            size: ((width ?? height ?? 44) * 0.45).clamp(16, 36).toDouble(),
            color: cs.onSurfaceVariant,
          ),
        );

    if (url.isEmpty) {
      return fallback();
    }

    Widget img = ClipRRect(
      borderRadius: BorderRadius.circular(borderRadius),
      child: Image.network(
        url,
        width: width,
        height: height,
        fit: fit,
        errorBuilder: (_, _, _) => fallback(),
        loadingBuilder: (ctx, child, progress) {
          if (progress == null) return child;
          return Container(
            width: width,
            height: height,
            color: cs.surfaceContainerHighest.withValues(alpha: 0.35),
          );
        },
      ),
    );

    if (enableLightbox) {
      img = InkWell(
        borderRadius: BorderRadius.circular(borderRadius),
        onTap: () => _openLightbox(context),
        child: img,
      );
    }
    return img;
  }
}
