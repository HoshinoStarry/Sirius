import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/player_storage_stub.dart'
    if (dart.library.js_interop) '../services/player_storage_web.dart' as storage;
import 'app_widgets.dart';

const Color kDefaultMonetSeed = Color(0xFF4F46E5);

class AppThemeController extends ChangeNotifier {
  static const String seedStorageKey = 'sod_theme_seed';
  static const String variantStorageKey = 'sod_theme_variant';
  static const String modeStorageKey = 'sod_theme_mode';

  late Color _seedColor;
  late DynamicSchemeVariant _variant;
  late ThemeMode _themeMode;

  AppThemeController({
    Color? initialSeed,
    DynamicSchemeVariant? initialVariant,
    ThemeMode? initialThemeMode,
  }) {
    _seedColor = initialSeed ??
        _parseHexColor(storage.readWebStorage(seedStorageKey)) ??
        kDefaultMonetSeed;
    _variant = initialVariant ??
        _parseVariant(storage.readWebStorage(variantStorageKey));
    _themeMode = initialThemeMode ??
        _parseThemeMode(storage.readWebStorage(modeStorageKey));
  }

  Color get seedColor => _seedColor;
  double get seedHue => HSLColor.fromColor(_seedColor).hue;
  DynamicSchemeVariant get variant => _variant;
  ThemeMode get themeMode => _themeMode;

  static Color colorFromHue(double hue) {
    final normalized = ((hue % 360.0) + 360.0) % 360.0;
    return HSLColor.fromAHSL(1.0, normalized, 0.75, 0.55).toColor();
  }

  String get seedHex {
    final rgb = _seedColor.toARGB32() & 0x00FFFFFF;
    return '#${rgb.toRadixString(16).padLeft(6, '0').toUpperCase()}';
  }

  static Color? parseHexColor(String? raw) => _parseHexColor(raw);

  static Color? _parseHexColor(String? raw) {
    if (raw == null) return null;
    var clean = raw.trim().toUpperCase();
    if (clean.startsWith('#')) clean = clean.substring(1);
    if (clean.length != 6) return null;
    final val = int.tryParse(clean, radix: 16);
    if (val == null) return null;
    return Color(0xFF000000 | val);
  }

  static DynamicSchemeVariant _parseVariant(String? raw) {
    switch (raw?.trim()) {
      case 'vibrant':
        return DynamicSchemeVariant.vibrant;
      case 'tonalSpot':
        return DynamicSchemeVariant.tonalSpot;
      case 'neutral':
        return DynamicSchemeVariant.neutral;
      default:
        return DynamicSchemeVariant.expressive;
    }
  }

  static String _variantName(DynamicSchemeVariant v) {
    switch (v) {
      case DynamicSchemeVariant.vibrant:
        return 'vibrant';
      case DynamicSchemeVariant.tonalSpot:
        return 'tonalSpot';
      case DynamicSchemeVariant.neutral:
        return 'neutral';
      default:
        return 'expressive';
    }
  }

  static ThemeMode _parseThemeMode(String? raw) {
    switch (raw?.trim()) {
      case 'light':
        return ThemeMode.light;
      case 'dark':
        return ThemeMode.dark;
      default:
        return ThemeMode.system;
    }
  }

  static String _modeName(ThemeMode m) {
    switch (m) {
      case ThemeMode.light:
        return 'light';
      case ThemeMode.dark:
        return 'dark';
      case ThemeMode.system:
        return 'system';
    }
  }

  void setSeedColor(Color next) {
    if (_seedColor.toARGB32() == next.toARGB32()) return;
    _seedColor = next;
    storage.writeWebStorage(seedStorageKey, seedHex);
    notifyListeners();
  }

  void setSeedHue(double hue, {bool persist = true}) {
    final next = colorFromHue(hue);
    final changed = _seedColor.toARGB32() != next.toARGB32();
    _seedColor = next;
    if (persist) {
      storage.writeWebStorage(seedStorageKey, seedHex);
    }
    if (changed) {
      notifyListeners();
    }
  }

  void setVariant(DynamicSchemeVariant next) {
    if (_variant == next) return;
    _variant = next;
    storage.writeWebStorage(variantStorageKey, _variantName(next));
    notifyListeners();
  }

  void setThemeMode(ThemeMode next) {
    if (_themeMode == next) return;
    _themeMode = next;
    storage.writeWebStorage(modeStorageKey, _modeName(next));
    notifyListeners();
  }

  void reset() {
    _seedColor = kDefaultMonetSeed;
    _variant = DynamicSchemeVariant.expressive;
    _themeMode = ThemeMode.system;
    storage.removeWebStorage(seedStorageKey);
    storage.removeWebStorage(variantStorageKey);
    storage.removeWebStorage(modeStorageKey);
    notifyListeners();
  }
}

class AppThemeScope extends InheritedNotifier<AppThemeController> {
  const AppThemeScope({
    super.key,
    required AppThemeController controller,
    required super.child,
  }) : super(notifier: controller);

  static AppThemeController? maybeOf(BuildContext context) {
    return context
        .dependOnInheritedWidgetOfExactType<AppThemeScope>()
        ?.notifier;
  }

  static AppThemeController of(BuildContext context) {
    final ctrl = maybeOf(context);
    assert(ctrl != null, 'No AppThemeScope found in widget tree');
    return ctrl!;
  }
}

class _HueSliderTrackShape extends SliderTrackShape with BaseSliderTrackShape {
  final Color borderColor;

  const _HueSliderTrackShape({required this.borderColor});

  @override
  void paint(
    PaintingContext context,
    Offset offset, {
    required RenderBox parentBox,
    required SliderThemeData sliderTheme,
    required Animation<double> enableAnimation,
    required TextDirection textDirection,
    required Offset thumbCenter,
    Offset? secondaryOffset,
    bool isDiscrete = false,
    bool isEnabled = false,
  }) {
    final trackRect = getPreferredRect(
      parentBox: parentBox,
      offset: offset,
      sliderTheme: sliderTheme,
      isEnabled: isEnabled,
      isDiscrete: isDiscrete,
    );
    final rrect = RRect.fromRectAndRadius(
      trackRect,
      Radius.circular(trackRect.height / 2),
    );
    final gradient = LinearGradient(
      colors: [
        for (var h = 0; h <= 360; h += 30)
          AppThemeController.colorFromHue(h.toDouble()),
      ],
    );
    final fillPaint = Paint()..shader = gradient.createShader(trackRect);
    context.canvas.drawRRect(rrect, fillPaint);

    final borderPaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1
      ..color = borderColor;
    context.canvas.drawRRect(rrect, borderPaint);
  }
}

class _HueSliderThumbShape extends SliderComponentShape {
  final Color color;

  const _HueSliderThumbShape({required this.color});

  @override
  Size getPreferredSize(bool isEnabled, bool isDiscrete) =>
      const Size.fromRadius(14);

  @override
  void paint(
    PaintingContext context,
    Offset center, {
    required Animation<double> activationAnimation,
    required Animation<double> enableAnimation,
    required bool isDiscrete,
    required TextPainter labelPainter,
    required RenderBox parentBox,
    required SliderThemeData sliderTheme,
    required TextDirection textDirection,
    required double value,
    required double textScaleFactor,
    required Size sizeWithOverflow,
  }) {
    final canvas = context.canvas;
    final shadowPaint = Paint()
      ..color = Colors.black.withValues(alpha: 0.22)
      ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 3);
    canvas.drawCircle(center.translate(0, 1.5), 14, shadowPaint);

    final ringPaint = Paint()..color = Colors.white;
    canvas.drawCircle(center, 14, ringPaint);

    final outerStrokePaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1
      ..color = Colors.black.withValues(alpha: 0.14);
    canvas.drawCircle(center, 14, outerStrokePaint);

    final innerPaint = Paint()..color = color;
    canvas.drawCircle(center, 10, innerPaint);
  }
}

Future<void> showMonetThemeSheet(BuildContext context) async {
  final ctrl = AppThemeScope.maybeOf(context);
  if (ctrl == null) return;
  double hue = ctrl.seedHue;

  await showResponsiveSheet<void>(
    context: context,
    title: context.tr('theme_monet_title'),
    builder: (ctx) {
      return StatefulBuilder(
        builder: (ctx, setS) {
          final cs = Theme.of(ctx).colorScheme;
          const variants = [
            (variant: DynamicSchemeVariant.expressive, label: 'Expressive'),
            (variant: DynamicSchemeVariant.vibrant, label: 'Vibrant'),
            (variant: DynamicSchemeVariant.tonalSpot, label: 'Tonal'),
            (variant: DynamicSchemeVariant.neutral, label: 'Neutral'),
          ];
          return Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                ctx.tr('theme_seed_color'),
                style: Theme.of(ctx).textTheme.labelLarge?.copyWith(fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 10),
              SliderTheme(
                data: SliderTheme.of(ctx).copyWith(
                  trackHeight: 28,
                  trackShape: _HueSliderTrackShape(
                    borderColor: cs.outlineVariant.withValues(alpha: 0.45),
                  ),
                  thumbShape: _HueSliderThumbShape(
                    color: AppThemeController.colorFromHue(hue),
                  ),
                  overlayShape: const RoundSliderOverlayShape(overlayRadius: 16),
                  overlayColor: ctrl.seedColor.withValues(alpha: 0.16),
                ),
                child: Slider(
                  value: hue.clamp(0.0, 360.0),
                  min: 0,
                  max: 360,
                  onChanged: (v) {
                    setS(() => hue = v);
                    ctrl.setSeedHue(v, persist: false);
                  },
                  onChangeEnd: (v) {
                    ctrl.setSeedHue(v, persist: true);
                  },
                ),
              ),
              const SizedBox(height: 16),
              Text(
                ctx.tr('theme_mode'),
                style: Theme.of(ctx).textTheme.labelLarge?.copyWith(fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 8),
              SizedBox(
                width: double.infinity,
                child: SegmentedButton<ThemeMode>(
                  showSelectedIcon: false,
                  segments: [
                    ButtonSegment(
                      value: ThemeMode.system,
                      label: Text(ctx.tr('theme_mode_system'), maxLines: 1, overflow: TextOverflow.ellipsis),
                    ),
                    ButtonSegment(
                      value: ThemeMode.light,
                      label: Text(ctx.tr('theme_mode_light'), maxLines: 1, overflow: TextOverflow.ellipsis),
                    ),
                    ButtonSegment(
                      value: ThemeMode.dark,
                      label: Text(ctx.tr('theme_mode_dark'), maxLines: 1, overflow: TextOverflow.ellipsis),
                    ),
                  ],
                  selected: {ctrl.themeMode},
                  onSelectionChanged: (s) {
                    ctrl.setThemeMode(s.first);
                    setS(() {});
                  },
                ),
              ),
              const SizedBox(height: 16),
              Text(
                ctx.tr('theme_style'),
                style: Theme.of(ctx).textTheme.labelLarge?.copyWith(fontWeight: FontWeight.w700),
              ),
              const SizedBox(height: 8),
              SizedBox(
                width: double.infinity,
                child: SegmentedButton<DynamicSchemeVariant>(
                  showSelectedIcon: false,
                  segments: variants
                      .map(
                        (v) => ButtonSegment(
                          value: v.variant,
                          label: Text(v.label, maxLines: 1, overflow: TextOverflow.ellipsis),
                        ),
                      )
                      .toList(),
                  selected: {ctrl.variant},
                  onSelectionChanged: (s) {
                    ctrl.setVariant(s.first);
                    setS(() {});
                  },
                ),
              ),
              const SizedBox(height: 12),
              Align(
                alignment: Alignment.centerRight,
                child: TextButton.icon(
                  onPressed: () {
                    ctrl.reset();
                    setS(() => hue = ctrl.seedHue);
                  },
                  icon: const Icon(Icons.restart_alt, size: 18),
                  label: Text(ctx.tr('theme_reset')),
                ),
              ),
            ],
          );
        },
      );
    },
  );
}

ThemeData buildAppTheme(
  Brightness brightness, {
  Color seedColor = kDefaultMonetSeed,
  DynamicSchemeVariant variant = DynamicSchemeVariant.expressive,
}) {
  final scheme = ColorScheme.fromSeed(
    seedColor: seedColor,
    brightness: brightness,
    dynamicSchemeVariant: variant,
  );

  final morphShape = WidgetStateProperty.resolveWith<OutlinedBorder>((states) {
    if (states.contains(WidgetState.pressed) || states.contains(WidgetState.selected)) {
      return RoundedRectangleBorder(borderRadius: BorderRadius.circular(12));
    }
    return const StadiumBorder();
  });

  return ThemeData(
    useMaterial3: true,
    colorScheme: scheme,
    fontFamilyFallback: const [
      'PingFang SC',
      'Hiragino Sans GB',
      'Microsoft YaHei',
      'Noto Sans SC',
      'Noto Sans JP',
      'sans-serif',
    ],
    scaffoldBackgroundColor: scheme.surface,
    cardTheme: CardThemeData(
      elevation: 0,
      margin: EdgeInsets.zero,
      color: scheme.surfaceContainerLow,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(24),
      ),
    ),
    filledButtonTheme: FilledButtonThemeData(
      style: ButtonStyle(
        minimumSize: const WidgetStatePropertyAll(Size(0, 44)),
        padding: const WidgetStatePropertyAll(
          EdgeInsets.symmetric(horizontal: 18, vertical: 10),
        ),
        shape: morphShape,
        textStyle: const WidgetStatePropertyAll(
          TextStyle(fontWeight: FontWeight.w600),
        ),
      ),
    ),
    outlinedButtonTheme: OutlinedButtonThemeData(
      style: ButtonStyle(
        minimumSize: const WidgetStatePropertyAll(Size(0, 44)),
        padding: const WidgetStatePropertyAll(
          EdgeInsets.symmetric(horizontal: 18, vertical: 10),
        ),
        shape: morphShape,
        side: WidgetStatePropertyAll(
          BorderSide(color: scheme.outlineVariant.withValues(alpha: 0.7)),
        ),
      ),
    ),
    textButtonTheme: TextButtonThemeData(
      style: ButtonStyle(
        shape: morphShape,
        padding: const WidgetStatePropertyAll(
          EdgeInsets.symmetric(horizontal: 14, vertical: 8),
        ),
      ),
    ),
    segmentedButtonTheme: SegmentedButtonThemeData(
      style: ButtonStyle(
        visualDensity: VisualDensity.compact,
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        padding: const WidgetStatePropertyAll(
          EdgeInsets.symmetric(horizontal: 12, vertical: 8),
        ),
        side: WidgetStatePropertyAll(
          BorderSide(color: scheme.outlineVariant.withValues(alpha: 0.45)),
        ),
        backgroundColor: WidgetStateProperty.resolveWith((states) {
          if (states.contains(WidgetState.selected)) {
            return scheme.secondaryContainer;
          }
          return scheme.surfaceContainerLow;
        }),
        foregroundColor: WidgetStateProperty.resolveWith((states) {
          if (states.contains(WidgetState.selected)) {
            return scheme.onSecondaryContainer;
          }
          return scheme.onSurfaceVariant;
        }),
      ),
    ),
    chipTheme: ChipThemeData(
      shape: const StadiumBorder(),
      side: BorderSide.none,
      backgroundColor: scheme.surfaceContainerHigh,
      selectedColor: scheme.secondaryContainer,
    ),
    inputDecorationTheme: InputDecorationTheme(
      filled: false,
      isDense: true,
      border: OutlineInputBorder(
        borderRadius: BorderRadius.circular(16),
        borderSide: BorderSide(color: scheme.outlineVariant),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(16),
        borderSide: BorderSide(color: scheme.outlineVariant),
      ),
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(16),
        borderSide: BorderSide(color: scheme.primary, width: 1.8),
      ),
      contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
    ),
    switchTheme: SwitchThemeData(
      thumbIcon: WidgetStateProperty.resolveWith((states) {
        if (states.contains(WidgetState.selected)) {
          return const Icon(Icons.check, size: 15);
        }
        return null;
      }),
    ),
    expansionTileTheme: const ExpansionTileThemeData(
      shape: Border(),
      collapsedShape: Border(),
      tilePadding: EdgeInsets.symmetric(horizontal: 16, vertical: 2),
      childrenPadding: EdgeInsets.fromLTRB(16, 14, 16, 16),
    ),
    tabBarTheme: const TabBarThemeData(
      tabAlignment: TabAlignment.start,
      dividerHeight: 0.5,
    ),
    floatingActionButtonTheme: FloatingActionButtonThemeData(
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(18),
      ),
      backgroundColor: scheme.primaryContainer,
      foregroundColor: scheme.onPrimaryContainer,
      elevation: 2,
      highlightElevation: 4,
      extendedPadding: const EdgeInsets.symmetric(horizontal: 20),
    ),
    navigationBarTheme: NavigationBarThemeData(
      height: 66,
      indicatorShape: const StadiumBorder(),
      backgroundColor: scheme.surfaceContainerLow,
      surfaceTintColor: Colors.transparent,
      labelBehavior: NavigationDestinationLabelBehavior.alwaysShow,
      labelTextStyle: WidgetStateProperty.resolveWith((states) {
        final selected = states.contains(WidgetState.selected);
        return TextStyle(
          fontSize: 11,
          fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
          overflow: TextOverflow.ellipsis,
        );
      }),
    ),
    bottomSheetTheme: BottomSheetThemeData(
      showDragHandle: true,
      backgroundColor: scheme.surfaceContainerLow,
      surfaceTintColor: Colors.transparent,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(28)),
      ),
    ),
    dialogTheme: DialogThemeData(
      backgroundColor: scheme.surfaceContainerHigh,
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(28),
      ),
    ),
    progressIndicatorTheme: ProgressIndicatorThemeData(
      borderRadius: BorderRadius.circular(8),
    ),
    snackBarTheme: SnackBarThemeData(
      behavior: SnackBarBehavior.floating,
      width: 340,
      insetPadding: const EdgeInsets.fromLTRB(16, 0, 16, 20),
      elevation: 3,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(16),
      ),
      backgroundColor: scheme.inverseSurface,
      contentTextStyle: TextStyle(
        color: scheme.onInverseSurface,
        fontSize: 13.5,
        fontWeight: FontWeight.w500,
      ),
      actionTextColor: scheme.inversePrimary,
    ),
    appBarTheme: AppBarTheme(
      backgroundColor: scheme.surface,
      surfaceTintColor: Colors.transparent,
      centerTitle: false,
      scrolledUnderElevation: 0,
    ),
  );
}
