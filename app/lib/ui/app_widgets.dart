import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';

const double kMobileBreakpoint = 600;
const double kWideBreakpoint = 800;

class ResponsiveBody extends StatelessWidget {
  final Widget? child;
  final List<Widget>? children;
  final EdgeInsetsGeometry padding;
  final double maxWidth;

  const ResponsiveBody({
    super.key,
    this.child,
    this.children,
    this.padding = const EdgeInsets.fromLTRB(20, 16, 20, 28),
    this.maxWidth = 880,
  }) : assert(child != null || children != null);

  @override
  Widget build(BuildContext context) {
    final isWide = MediaQuery.sizeOf(context).width >= kMobileBreakpoint;
    final base = padding.resolve(Directionality.of(context));
    final effectivePadding = EdgeInsets.fromLTRB(
      math.max(base.left, isWide ? 28.0 : 18.0),
      math.max(base.top, isWide ? 20.0 : 16.0),
      math.max(base.right, isWide ? 28.0 : 18.0),
      math.max(base.bottom, isWide ? 36.0 : 28.0),
    );
    final content = child ??
        ListView(
          padding: effectivePadding,
          children: children!,
        );
    return Align(
      alignment: Alignment.topCenter,
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: maxWidth),
        child: child != null ? Padding(padding: effectivePadding, child: content) : content,
      ),
    );
  }
}

class ExpressiveHeroCard extends StatelessWidget {
  final Widget child;
  final Color? color;
  final EdgeInsetsGeometry padding;
  final double radius;

  const ExpressiveHeroCard({
    super.key,
    required this.child,
    this.color,
    this.padding = const EdgeInsets.all(20),
    this.radius = 28,
  });

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return AnimatedContainer(
      duration: const Duration(milliseconds: 240),
      curve: Curves.easeOutCubic,
      decoration: BoxDecoration(
        color: color ?? cs.surfaceContainerLow,
        borderRadius: BorderRadius.circular(radius),
      ),
      child: Padding(
        padding: padding,
        child: child,
      ),
    );
  }
}

class ExpressiveListGroup extends StatelessWidget {
  final List<Widget> children;
  final Color? itemColor;
  final double gap;

  const ExpressiveListGroup({
    super.key,
    required this.children,
    this.itemColor,
    this.gap = 2,
  });

  @override
  Widget build(BuildContext context) {
    if (children.isEmpty) return const SizedBox.shrink();
    final cs = Theme.of(context).colorScheme;
    final bg = itemColor ?? cs.surfaceContainerLow;
    final count = children.length;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: List.generate(count, (i) {
        final BorderRadius radius;
        if (count == 1) {
          radius = BorderRadius.circular(24);
        } else if (i == 0) {
          radius = const BorderRadius.vertical(
            top: Radius.circular(24),
            bottom: Radius.circular(6),
          );
        } else if (i == count - 1) {
          radius = const BorderRadius.vertical(
            top: Radius.circular(6),
            bottom: Radius.circular(24),
          );
        } else {
          radius = BorderRadius.circular(6);
        }

        return Padding(
          padding: EdgeInsets.only(bottom: i == count - 1 ? 0 : gap),
          child: Material(
            color: bg,
            borderRadius: radius,
            clipBehavior: Clip.antiAlias,
            child: children[i],
          ),
        );
      }),
    );
  }
}

class SectionHeader extends StatelessWidget {
  final String title;
  final String? badge;
  final Widget? trailing;

  const SectionHeader({
    super.key,
    required this.title,
    this.badge,
    this.trailing,
  });

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Expanded(
          child: Row(
            children: [
              Flexible(
                child: Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: Theme.of(context).textTheme.titleMedium?.copyWith(
                        fontWeight: FontWeight.w700,
                        letterSpacing: -0.2,
                      ),
                ),
              ),
              if (badge != null && badge!.isNotEmpty) ...[
                const SizedBox(width: 8),
                InlineBadge(label: badge!),
              ],
            ],
          ),
        ),
        if (trailing != null) ...[
          const SizedBox(width: 8),
          trailing!,
        ],
      ],
    );
  }
}

class MetricItem {
  final String label;
  final String value;
  final Color? containerColor;
  final Color? contentColor;
  final VoidCallback? onTap;

  const MetricItem({
    required this.label,
    required this.value,
    this.containerColor,
    this.contentColor,
    this.onTap,
  });
}

class MetricGrid extends StatelessWidget {
  final List<MetricItem> items;
  final int mobileColumns;
  final int wideColumns;
  final double spacing;

  const MetricGrid({
    super.key,
    required this.items,
    this.mobileColumns = 2,
    this.wideColumns = 4,
    this.spacing = 8,
  });

  @override
  Widget build(BuildContext context) {
    if (items.isEmpty) return const SizedBox.shrink();
    final cs = Theme.of(context).colorScheme;

    return LayoutBuilder(
      builder: (context, constraints) {
        final cols = constraints.maxWidth >= kMobileBreakpoint ? wideColumns : mobileColumns;
        final safeCols = cols.clamp(1, items.length);
        final tileWidth = (constraints.maxWidth - spacing * (safeCols - 1)) / safeCols;

        return Wrap(
          spacing: spacing,
          runSpacing: spacing,
          children: items.map((item) {
            final bg = item.containerColor ?? cs.surfaceContainer;
            final fg = item.contentColor ?? cs.onSurface;
            final tile = Container(
              width: tileWidth,
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
              decoration: BoxDecoration(
                color: bg,
                borderRadius: BorderRadius.circular(20),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    item.label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.labelMedium?.copyWith(
                          color: fg.withValues(alpha: 0.78),
                          fontWeight: FontWeight.w600,
                        ),
                  ),
                  const SizedBox(height: 3),
                  FittedBox(
                    fit: BoxFit.scaleDown,
                    alignment: Alignment.centerLeft,
                    child: Text(
                      item.value,
                      maxLines: 1,
                      style: Theme.of(context).textTheme.titleLarge?.copyWith(
                            color: fg,
                            fontWeight: FontWeight.w800,
                            letterSpacing: -0.4,
                            fontFeatures: const [FontFeature.tabularFigures()],
                          ),
                    ),
                  ),
                ],
              ),
            );

            if (item.onTap == null) return tile;
            return InkWell(
              borderRadius: BorderRadius.circular(20),
              onTap: item.onTap,
              child: tile,
            );
          }).toList(),
        );
      },
    );
  }
}

class InlineBadge extends StatelessWidget {
  final String label;
  final Color? backgroundColor;
  final Color? foregroundColor;
  final IconData? icon;

  const InlineBadge({
    super.key,
    required this.label,
    this.backgroundColor,
    this.foregroundColor,
    this.icon,
  });

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final bg = backgroundColor ?? cs.surfaceContainerHigh;
    final fg = foregroundColor ?? cs.onSurfaceVariant;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(8),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (icon != null) ...[
            Icon(icon, size: 13, color: fg),
            const SizedBox(width: 4),
          ],
          Flexible(
            child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: 11,
                fontWeight: FontWeight.w600,
                color: fg,
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class ResponsiveFormRow extends StatelessWidget {
  final List<Widget> children;
  final int mobileColumns;
  final double spacing;
  final double breakpoint;

  const ResponsiveFormRow({
    super.key,
    required this.children,
    this.mobileColumns = 2,
    this.spacing = 12,
    this.breakpoint = 520,
  });

  @override
  Widget build(BuildContext context) {
    if (children.isEmpty) return const SizedBox.shrink();

    return LayoutBuilder(
      builder: (context, constraints) {
        if (constraints.maxWidth >= breakpoint) {
          return Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              for (int i = 0; i < children.length; i++) ...[
                if (i > 0) SizedBox(width: spacing),
                Expanded(child: children[i]),
              ],
            ],
          );
        }

        final cols = mobileColumns.clamp(1, children.length);
        if (cols == 1) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (int i = 0; i < children.length; i++) ...[
                if (i > 0) SizedBox(height: spacing),
                children[i],
              ],
            ],
          );
        }

        final itemWidth = (constraints.maxWidth - spacing * (cols - 1)) / cols;
        return Wrap(
          spacing: spacing,
          runSpacing: 14,
          children: children.map((child) {
            return SizedBox(
              width: itemWidth,
              child: child,
            );
          }).toList(),
        );
      },
    );
  }
}

class HorizontalFilterBar extends StatelessWidget {
  final List<Widget> children;
  final Widget? trailing;
  final EdgeInsetsGeometry padding;

  const HorizontalFilterBar({
    super.key,
    required this.children,
    this.trailing,
    this.padding = EdgeInsets.zero,
  });

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: padding,
      child: Row(
        children: [
          Expanded(
            child: SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: Row(
                children: [
                  for (int i = 0; i < children.length; i++) ...[
                    if (i > 0) const SizedBox(width: 6),
                    children[i],
                  ],
                ],
              ),
            ),
          ),
          if (trailing != null) ...[
            const SizedBox(width: 6),
            trailing!,
          ],
        ],
      ),
    );
  }
}

class ExpressiveFilterChip extends StatelessWidget {
  final String label;
  final bool selected;
  final VoidCallback onSelected;

  const ExpressiveFilterChip({
    super.key,
    required this.label,
    required this.selected,
    required this.onSelected,
  });

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    final bg = selected ? cs.secondaryContainer : cs.surfaceContainerHigh;
    final fg = selected ? cs.onSecondaryContainer : cs.onSurfaceVariant;
    final radius = BorderRadius.circular(selected ? 10 : 999);

    return Material(
      color: Colors.transparent,
      child: InkWell(
        borderRadius: radius,
        onTap: onSelected,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 200),
          curve: Curves.easeOutCubic,
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
          decoration: BoxDecoration(
            color: bg,
            borderRadius: radius,
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (selected) ...[
                Icon(Icons.check, size: 15, color: fg),
                const SizedBox(width: 6),
              ],
              Text(
                label,
                maxLines: 1,
                softWrap: false,
                style: Theme.of(context).textTheme.labelLarge?.copyWith(
                      color: fg,
                      fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                    ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class ExpressiveSearchField extends StatelessWidget {
  final TextEditingController? controller;
  final String hintText;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final VoidCallback? onClear;

  const ExpressiveSearchField({
    super.key,
    this.controller,
    required this.hintText,
    this.onChanged,
    this.onSubmitted,
    this.onClear,
  });

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return TextField(
      controller: controller,
      onChanged: onChanged,
      onSubmitted: onSubmitted,
      decoration: InputDecoration(
        hintText: hintText,
        prefixIcon: const Icon(Icons.search, size: 20),
        suffixIcon: controller != null && controller!.text.isNotEmpty
            ? IconButton(
                icon: const Icon(Icons.close, size: 18),
                onPressed: () {
                  controller!.clear();
                  onClear?.call();
                  onChanged?.call('');
                },
              )
            : null,
        filled: true,
        fillColor: cs.surfaceContainerHigh,
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(999),
          borderSide: BorderSide.none,
        ),
        enabledBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(999),
          borderSide: BorderSide.none,
        ),
        focusedBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(999),
          borderSide: BorderSide(color: cs.primary, width: 1.5),
        ),
        contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 11),
      ),
    );
  }
}

class EmptyStateBox extends StatelessWidget {
  final String message;
  final IconData icon;

  const EmptyStateBox({
    super.key,
    required this.message,
    this.icon = Icons.inbox_outlined,
  });

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 28),
      decoration: BoxDecoration(
        color: cs.surfaceContainerLow,
        borderRadius: BorderRadius.circular(24),
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 28, color: cs.onSurfaceVariant),
          const SizedBox(height: 8),
          Text(
            message,
            textAlign: TextAlign.center,
            style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                  color: cs.onSurfaceVariant,
                ),
          ),
        ],
      ),
    );
  }
}

Future<T?> showResponsiveSheet<T>({
  required BuildContext context,
  required String title,
  required WidgetBuilder builder,
  List<Widget>? actions,
}) {
  final isWide = MediaQuery.sizeOf(context).width >= kMobileBreakpoint;
  if (isWide) {
    return showDialog<T>(
      context: context,
      builder: (ctx) {
        final screenSize = MediaQuery.sizeOf(ctx);
        final modalWidth = (screenSize.width - 64).clamp(320.0, 560.0);
        final maxH = screenSize.height * 0.80;
        return AlertDialog(
          insetPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 24),
          titlePadding: const EdgeInsets.fromLTRB(24, 20, 16, 4),
          contentPadding: const EdgeInsets.fromLTRB(24, 12, 24, 24),
          actionsPadding: const EdgeInsets.fromLTRB(24, 0, 24, 20),
          title: Row(
            children: [
              Expanded(
                child: Text(
                  title,
                  style: Theme.of(ctx).textTheme.titleLarge?.copyWith(
                        fontWeight: FontWeight.w700,
                      ),
                ),
              ),
              IconButton(
                icon: const Icon(Icons.close),
                onPressed: () => Navigator.of(ctx).pop(),
              ),
            ],
          ),
          content: SizedBox(
            width: modalWidth,
            child: ConstrainedBox(
              constraints: BoxConstraints(maxHeight: maxH),
              child: SingleChildScrollView(
                child: Padding(
                  padding: const EdgeInsets.only(top: 10),
                  child: builder(ctx),
                ),
              ),
            ),
          ),
          actions: actions,
        );
      },
    );
  }

  return showModalBottomSheet<T>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (ctx) => Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(ctx).bottom),
      child: ConstrainedBox(
        constraints: BoxConstraints(
          minWidth: double.infinity,
          maxHeight: MediaQuery.sizeOf(ctx).height * 0.92,
        ),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(22, 4, 22, 24),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      title,
                      style: Theme.of(ctx).textTheme.titleLarge?.copyWith(
                            fontWeight: FontWeight.w700,
                          ),
                    ),
                  ),
                  IconButton(
                    icon: const Icon(Icons.close),
                    onPressed: () => Navigator.of(ctx).pop(),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              Flexible(
                child: SingleChildScrollView(
                  child: Padding(
                    padding: const EdgeInsets.only(top: 10),
                    child: builder(ctx),
                  ),
                ),
              ),
              if (actions != null && actions.isNotEmpty) ...[
                const SizedBox(height: 16),
                Wrap(
                  alignment: WrapAlignment.end,
                  spacing: 8,
                  runSpacing: 8,
                  children: actions,
                ),
              ],
            ],
          ),
        ),
      ),
    ),
  );
}

class SiteLogoWidget extends StatelessWidget {
  final String? logoUrl;
  final double size;
  final double borderRadius;

  const SiteLogoWidget({
    super.key,
    this.logoUrl,
    this.size = 26,
    this.borderRadius = 7,
  });

  static String resolveUrl(String? raw) {
    final trimmed = (raw ?? '').trim();
    if (trimmed.isEmpty) return '';
    if (trimmed.startsWith('http://') || trimmed.startsWith('https://')) {
      return trimmed;
    }
    if (trimmed.startsWith('/') && kIsWeb) {
      return '${Uri.base.origin}$trimmed';
    }
    return trimmed;
  }

  @override
  Widget build(BuildContext context) {
    final resolved = resolveUrl(logoUrl);
    final fallback = Image.asset(
      'assets/app_icon.png',
      width: size,
      height: size,
      fit: BoxFit.cover,
    );
    if (resolved.isEmpty ||
        (!resolved.startsWith('http://') && !resolved.startsWith('https://'))) {
      return ClipRRect(
        borderRadius: BorderRadius.circular(borderRadius),
        child: fallback,
      );
    }
    return ClipRRect(
      borderRadius: BorderRadius.circular(borderRadius),
      child: Image.network(
        resolved,
        width: size,
        height: size,
        fit: BoxFit.cover,
        errorBuilder: (_, _, _) => fallback,
      ),
    );
  }
}

Future<bool> confirmLogoutDialog(BuildContext context) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (dCtx) {
      final cs = Theme.of(dCtx).colorScheme;
      return AlertDialog(
        icon: Icon(Icons.logout, color: cs.error),
        title: Text(dCtx.tr('logout_confirm_title')),
        content: Text(dCtx.tr('logout_confirm_body')),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dCtx).pop(false),
            child: Text(dCtx.tr('common_cancel')),
          ),
          FilledButton(
            style: FilledButton.styleFrom(
              backgroundColor: cs.error,
              foregroundColor: cs.onError,
            ),
            onPressed: () => Navigator.of(dCtx).pop(true),
            child: Text(dCtx.tr('portal_logout')),
          ),
        ],
      );
    },
  );
  return confirmed == true;
}

class TopSnackBarMessenger extends ScaffoldMessenger {
  const TopSnackBarMessenger({super.key, required super.child});

  @override
  ScaffoldMessengerState createState() => _TopSnackBarMessengerState();
}

class _TopSnackBarController
    implements ScaffoldFeatureController<SnackBar, SnackBarClosedReason> {
  final Completer<SnackBarClosedReason> _done =
      Completer<SnackBarClosedReason>();
  @override
  final VoidCallback close;
  @override
  final StateSetter? setState = null;

  _TopSnackBarController(this.close);

  @override
  Future<SnackBarClosedReason> get closed => _done.future;

  void complete(SnackBarClosedReason reason) {
    if (!_done.isCompleted) {
      _done.complete(reason);
    }
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _TopSnackBarMessengerState extends ScaffoldMessengerState {
  late final AnimationController _topAnim = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 220),
    reverseDuration: const Duration(milliseconds: 180),
  );
  Timer? _topTimer;
  SnackBar? _activeSnackBar;
  _TopSnackBarController? _activeController;
  int _toastSeq = 0;

  @override
  ScaffoldFeatureController<SnackBar, SnackBarClosedReason> showSnackBar(
    SnackBar snackBar, {
    AnimationStyle? snackBarAnimationStyle,
  }) {
    _topTimer?.cancel();
    _topTimer = null;
    _activeController?.complete(SnackBarClosedReason.remove);

    final ctrl = _TopSnackBarController(
      () => hideCurrentSnackBar(reason: SnackBarClosedReason.action),
    );
    setState(() {
      _toastSeq++;
      _activeSnackBar = snackBar;
      _activeController = ctrl;
    });
    _topAnim.forward(from: 0);
    _topTimer = Timer(
      snackBar.duration,
      () => hideCurrentSnackBar(reason: SnackBarClosedReason.timeout),
    );
    return ctrl;
  }

  @override
  void hideCurrentSnackBar({
    SnackBarClosedReason reason = SnackBarClosedReason.hide,
  }) {
    _topTimer?.cancel();
    _topTimer = null;
    if (_activeSnackBar == null) return;
    final seq = _toastSeq;
    final ctrl = _activeController;
    _topAnim.reverse().then((_) {
      if (!mounted || _toastSeq != seq) return;
      setState(() {
        _activeSnackBar = null;
        _activeController = null;
      });
      ctrl?.complete(reason);
    });
  }

  @override
  void removeCurrentSnackBar({
    SnackBarClosedReason reason = SnackBarClosedReason.remove,
  }) {
    _topTimer?.cancel();
    _topTimer = null;
    if (_activeSnackBar == null) return;
    final ctrl = _activeController;
    _topAnim.value = 0;
    setState(() {
      _activeSnackBar = null;
      _activeController = null;
    });
    ctrl?.complete(reason);
  }

  @override
  void clearSnackBars() =>
      removeCurrentSnackBar(reason: SnackBarClosedReason.remove);

  @override
  void dispose() {
    _topTimer?.cancel();
    _topAnim.dispose();
    super.dispose();
  }

  Widget _buildTopToast(BuildContext context, SnackBar snackBar) {
    final theme = Theme.of(context);
    final cs = theme.colorScheme;
    final snackTheme = theme.snackBarTheme;
    final width = math.min(
      snackTheme.width ?? 340.0,
      MediaQuery.sizeOf(context).width - 32,
    );
    final bg =
        snackBar.backgroundColor ??
        snackTheme.backgroundColor ??
        cs.inverseSurface;
    final textStyle = (snackTheme.contentTextStyle ??
            theme.textTheme.bodyMedium?.copyWith(color: cs.onInverseSurface)) ??
        TextStyle(color: cs.onInverseSurface);
    final curved = CurvedAnimation(
      parent: _topAnim,
      curve: Curves.easeOutCubic,
      reverseCurve: Curves.easeInCubic,
    );

    return FadeTransition(
      opacity: curved,
      child: SlideTransition(
        position: Tween<Offset>(
          begin: const Offset(0, -0.35),
          end: Offset.zero,
        ).animate(curved),
        child: Dismissible(
          key: ValueKey(_toastSeq),
          direction: DismissDirection.up,
          onDismissed: (_) =>
              removeCurrentSnackBar(reason: SnackBarClosedReason.swipe),
          child: SizedBox(
            width: width,
            child: ConstrainedBox(
              constraints: const BoxConstraints(minHeight: 48),
              child: Material(
                color: bg,
                elevation: snackBar.elevation ?? snackTheme.elevation ?? 4,
                shadowColor: Colors.black.withValues(alpha: 0.24),
                shape: snackBar.shape ??
                    snackTheme.shape ??
                    RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(16),
                    ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 16,
                    vertical: 12,
                  ),
                  child: Row(
                    children: [
                      Expanded(
                        child: DefaultTextStyle(
                          style: textStyle,
                          child: snackBar.content,
                        ),
                      ),
                      if (snackBar.action != null) ...[
                        const SizedBox(width: 8),
                        snackBar.action!,
                      ],
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Stack(
      children: [
        super.build(context),
        if (_activeSnackBar != null)
          Align(
            alignment: Alignment.topCenter,
            child: SafeArea(
              bottom: false,
              child: Padding(
                padding: const EdgeInsets.only(top: 14),
                child: _buildTopToast(context, _activeSnackBar!),
              ),
            ),
          ),
      ],
    );
  }
}
