import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/player_storage_stub.dart'
    if (dart.library.js_interop) '../services/player_storage_web.dart' as storage;
import 'app_widgets.dart';

const Color kDefaultMonetSeed = Color(0xFF4F46E5);

const List<({String name, Color color})> kMonetSeedPresets = [
  (name: 'Indigo', color: Color(0xFF4F46E5)),
  (name: 'Sakura', color: Color(0xFFE91E63)),
  (name: 'Crimson', color: Color(0xFFDC2626)),
  (name: 'Amber', color: Color(0xFFD97706)),
  (name: 'Emerald', color: Color(0xFF059669)),
  (name: 'Teal', color: Color(0xFF0D9488)),
  (name: 'Azure', color: Color(0xFF2563EB)),
  (name: 'Violet', color: Color(0xFF7C3AED)),
];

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
  DynamicSchemeVariant get variant => _variant;
  ThemeMode get themeMode => _themeMode;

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

Future<void> showMonetThemeSheet(BuildContext context) async {
  final ctrl = AppThemeScope.maybeOf(context);
  if (ctrl == null) return;
  final hexCtrl = TextEditingController(text: ctrl.seedHex);
  String? hexError;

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
              Wrap(
                spacing: 10,
                runSpacing: 10,
                children: kMonetSeedPresets.map((preset) {
                  final selected = ctrl.seedColor.toARGB32() == preset.color.toARGB32();
                  final fg = ThemeData.estimateBrightnessForColor(preset.color) == Brightness.dark
                      ? Colors.white
                      : Colors.black;
                  return InkWell(
                    borderRadius: BorderRadius.circular(999),
                    onTap: () {
                      ctrl.setSeedColor(preset.color);
                      hexCtrl.text = ctrl.seedHex;
                      setS(() => hexError = null);
                    },
                    child: AnimatedContainer(
                      duration: const Duration(milliseconds: 180),
                      curve: Curves.easeOutCubic,
                      width: 40,
                      height: 40,
                      decoration: BoxDecoration(
                        color: preset.color,
                        shape: BoxShape.circle,
                        border: selected
                            ? Border.all(color: cs.onSurface, width: 2.5)
                            : Border.all(color: cs.outlineVariant.withValues(alpha: 0.4)),
                      ),
                      child: selected
                          ? Icon(Icons.check, size: 20, color: fg)
                          : null,
                    ),
                  );
                }).toList(),
              ),
              const SizedBox(height: 14),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(
                    child: TextField(
                      controller: hexCtrl,
                      decoration: InputDecoration(
                        labelText: ctx.tr('theme_custom_hex'),
                        errorText: hexError,
                      ),
                      onSubmitted: (val) {
                        final parsed = AppThemeController.parseHexColor(val);
                        if (parsed == null) {
                          setS(() => hexError = '#RRGGBB');
                        } else {
                          ctrl.setSeedColor(parsed);
                          hexCtrl.text = ctrl.seedHex;
                          setS(() => hexError = null);
                        }
                      },
                    ),
                  ),
                  const SizedBox(width: 8),
                  FilledButton.tonal(
                    onPressed: () {
                      final parsed = AppThemeController.parseHexColor(hexCtrl.text);
                      if (parsed == null) {
                        setS(() => hexError = '#RRGGBB');
                      } else {
                        ctrl.setSeedColor(parsed);
                        hexCtrl.text = ctrl.seedHex;
                        setS(() => hexError = null);
                      }
                    },
                    child: Text(ctx.tr('common_apply')),
                  ),
                ],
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
              HorizontalFilterBar(
                children: variants.map((v) {
                  return ExpressiveFilterChip(
                    label: v.label,
                    selected: ctrl.variant == v.variant,
                    onSelected: () {
                      ctrl.setVariant(v.variant);
                      setS(() {});
                    },
                  );
                }).toList(),
              ),
              const SizedBox(height: 12),
              Align(
                alignment: Alignment.centerRight,
                child: TextButton.icon(
                  onPressed: () {
                    ctrl.reset();
                    hexCtrl.text = ctrl.seedHex;
                    setS(() => hexError = null);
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
  hexCtrl.dispose();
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
      filled: true,
      fillColor: scheme.surfaceContainerHighest.withValues(alpha: 0.72),
      isDense: true,
      border: OutlineInputBorder(
        borderRadius: BorderRadius.circular(16),
        borderSide: BorderSide(color: scheme.outlineVariant.withValues(alpha: 0.45)),
      ),
      enabledBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(16),
        borderSide: BorderSide(color: scheme.outlineVariant.withValues(alpha: 0.45)),
      ),
      focusedBorder: OutlineInputBorder(
        borderRadius: BorderRadius.circular(16),
        borderSide: BorderSide(color: scheme.primary, width: 1.5),
      ),
      contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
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
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
      ),
    ),
    appBarTheme: AppBarTheme(
      backgroundColor: scheme.surface,
      surfaceTintColor: Colors.transparent,
      centerTitle: false,
      scrolledUnderElevation: 0,
    ),
  );
}
