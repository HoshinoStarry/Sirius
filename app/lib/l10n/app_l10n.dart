import 'package:flutter/material.dart';
import '../services/player_storage_stub.dart'
    if (dart.library.js_interop) '../services/player_storage_web.dart' as storage;
import 'strings_en.dart';
import 'strings_ja.dart';
import 'strings_zh.dart';

export 'strings_en.dart' show enStrings;
export 'strings_ja.dart' show jaStrings;
export 'strings_zh.dart' show zhStrings;

enum AppLang { zh, en, ja }

extension AppLangExt on AppLang {
  String get code {
    switch (this) {
      case AppLang.zh:
        return 'zh';
      case AppLang.en:
        return 'en';
      case AppLang.ja:
        return 'ja';
    }
  }

  String get nativeName {
    switch (this) {
      case AppLang.zh:
        return '中文';
      case AppLang.en:
        return 'English';
      case AppLang.ja:
        return '日本語';
    }
  }

  Locale get locale => Locale(code);
}

class AppL10n {
  final AppLang lang;
  const AppL10n(this.lang);

  Map<String, String> get _map {
    switch (lang) {
      case AppLang.zh:
        return zhStrings;
      case AppLang.en:
        return enStrings;
      case AppLang.ja:
        return jaStrings;
    }
  }

  String tr(String key) => _map[key] ?? zhStrings[key] ?? key;

  String trFmt(String key, Map<String, Object?> args) {
    var s = tr(key);
    args.forEach((k, v) {
      s = s.replaceAll('{$k}', '${v ?? ''}');
    });
    return s;
  }
}

class AppLocaleController extends ChangeNotifier {
  static const String storageKey = 'sod_lang';

  late AppLang _lang;

  AppLocaleController({AppLang? initialLang}) {
    if (initialLang != null) {
      _lang = initialLang;
    } else {
      final saved = storage.readWebStorage(storageKey)?.trim();
      final parsed = _parseLang(saved);
      _lang = parsed ?? detectPlatformLang();
    }
  }

  static AppLang? _parseLang(String? raw) {
    switch (raw) {
      case 'zh':
        return AppLang.zh;
      case 'en':
        return AppLang.en;
      case 'ja':
        return AppLang.ja;
      default:
        return null;
    }
  }

  static AppLang detectPlatformLang() {
    final code = WidgetsBinding.instance.platformDispatcher.locale.languageCode
        .toLowerCase();
    if (code.startsWith('ja')) return AppLang.ja;
    if (code.startsWith('zh')) return AppLang.zh;
    return AppLang.en;
  }

  AppLang get lang => _lang;
  Locale get flutterLocale => _lang.locale;
  AppL10n get l10n => AppL10n(_lang);

  void setLang(AppLang next) {
    if (_lang == next) return;
    _lang = next;
    storage.writeWebStorage(storageKey, next.code);
    notifyListeners();
  }
}

class AppL10nScope extends InheritedNotifier<AppLocaleController> {
  const AppL10nScope({
    super.key,
    required AppLocaleController controller,
    required super.child,
  }) : super(notifier: controller);

  static AppLocaleController? maybeOf(BuildContext context) {
    return context
        .dependOnInheritedWidgetOfExactType<AppL10nScope>()
        ?.notifier;
  }

  static AppLocaleController of(BuildContext context) {
    final ctrl = maybeOf(context);
    assert(ctrl != null, 'No AppL10nScope found in widget tree');
    return ctrl!;
  }
}

extension AppL10nExt on BuildContext {
  AppL10n get l10n =>
      AppL10nScope.maybeOf(this)?.l10n ?? const AppL10n(AppLang.zh);

  String tr(String key) => l10n.tr(key);

  String trFmt(String key, Map<String, Object?> args) => l10n.trFmt(key, args);
}

class LanguageSwitcherButton extends StatelessWidget {
  const LanguageSwitcherButton({super.key});

  @override
  Widget build(BuildContext context) {
    final ctrl = AppL10nScope.maybeOf(context);
    final current = ctrl?.lang ?? AppLang.zh;
    return PopupMenuButton<AppLang>(
      tooltip: context.tr('common_language'),
      icon: const Icon(Icons.translate, size: 20),
      onSelected: (lang) => ctrl?.setLang(lang),
      itemBuilder: (_) => AppLang.values.map((lang) {
        final selected = lang == current;
        return PopupMenuItem<AppLang>(
          value: lang,
          child: Row(
            children: [
              Icon(
                selected ? Icons.check : Icons.language,
                size: 16,
              ),
              const SizedBox(width: 8),
              Text(lang.nativeName),
            ],
          ),
        );
      }).toList(),
    );
  }
}
