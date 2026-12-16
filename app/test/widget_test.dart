import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:sod_mobile/l10n/app_l10n.dart';
import 'package:sod_mobile/main.dart';
import 'package:sod_mobile/player/player_portal_shell.dart';
import 'package:sod_mobile/player/portal_charts_screen.dart';
import 'package:sod_mobile/player/portal_community_screen.dart';
import 'package:sod_mobile/player/portal_home_screen.dart';
import 'package:sod_mobile/player/portal_shop_screen.dart';
import 'package:sod_mobile/services/player_api.dart';
import 'package:sod_mobile/ui/app_theme.dart';
import 'package:sod_mobile/ui/credits_page.dart';

void main() {
  group('Trilingual i18n parity', () {
    test('zhStrings, enStrings, and jaStrings have 100% key parity and non-empty values', () {
      final zhKeys = zhStrings.keys.toSet();
      final enKeys = enStrings.keys.toSet();
      final jaKeys = jaStrings.keys.toSet();

      expect(enKeys.difference(zhKeys), isEmpty, reason: 'Extra keys in enStrings');
      expect(zhKeys.difference(enKeys), isEmpty, reason: 'Missing keys in enStrings');
      expect(jaKeys.difference(zhKeys), isEmpty, reason: 'Extra keys in jaStrings');
      expect(zhKeys.difference(jaKeys), isEmpty, reason: 'Missing keys in jaStrings');
      expect(zhKeys.length, greaterThanOrEqualTo(654));

      for (final key in zhKeys) {
        expect(zhStrings[key]!.trim(), isNotEmpty, reason: 'Empty zhStrings[$key]');
        expect(enStrings[key]!.trim(), isNotEmpty, reason: 'Empty enStrings[$key]');
        expect(jaStrings[key]!.trim(), isNotEmpty, reason: 'Empty jaStrings[$key]');
      }
    });
  });

  group('Routing & Layout', () {
    testWidgets('Compact mobile !kIsWeb view renders HomeShell without WebOps tab', (WidgetTester tester) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      await tester.pumpWidget(const SodMobileApp(initialLang: AppLang.zh));
      await tester.pump();

      expect(find.byType(HomeShell), findsOneWidget);
      expect(find.byType(PlayerPortalShell), findsNothing);
      expect(find.text('Sirius'), findsOneWidget);
      for (final key in const ['nav_overview', 'nav_users', 'nav_content', 'nav_assets', 'nav_settings']) {
        expect(find.text(zhStrings[key]!), findsAtLeastNWidgets(1));
      }
      expect(find.text(zhStrings['nav_community']!), findsNothing);
    });

    testWidgets('/ route renders PlayerPortalShell on Home tab', (WidgetTester tester) async {
      await tester.pumpWidget(
        const SodMobileApp(
          initialIsAdmin: false,
          initialPortalTab: 0,
          initialLang: AppLang.zh,
        ),
      );
      await tester.pump();

      expect(find.byType(PlayerPortalShell), findsOneWidget);
      expect(find.byType(HomeShell), findsNothing);
      expect(find.text(zhStrings['portal_tab_home']!), findsAtLeastNWidgets(1));
      expect(find.text(zhStrings['portal_tab_community']!), findsAtLeastNWidgets(1));
      expect(find.byType(PortalShopScreen), findsNothing);
    });

    testWidgets('/admin/ route renders HomeShell in Web Admin mode', (WidgetTester tester) async {
      await tester.pumpWidget(
        AppL10nScope(
          controller: AppLocaleController(initialLang: AppLang.zh),
          child: const MaterialApp(
            home: HomeShell(forceWebAdminLayout: true),
          ),
        ),
      );
      await tester.pump();

      expect(find.byType(HomeShell), findsOneWidget);
      expect(find.text(zhStrings['nav_admin_title']!), findsAtLeastNWidgets(1));
      expect(find.text(zhStrings['nav_community']!), findsAtLeastNWidgets(1));
      await tester.tap(find.byIcon(Icons.admin_panel_settings_outlined));
      await tester.pumpAndSettle();
      expect(find.text(zhStrings['nav_portal_link']!), findsOneWidget);
    });

    testWidgets('/web-shop route renders PlayerPortalShell on Shop tab', (WidgetTester tester) async {
      await tester.pumpWidget(
        const SodMobileApp(
          initialIsAdmin: false,
          openShopOnLaunch: true,
          initialLang: AppLang.zh,
        ),
      );
      await tester.pumpAndSettle();

      expect(find.byType(PlayerPortalShell, skipOffstage: false), findsOneWidget);
      expect(find.byType(PortalShopScreen), findsOneWidget);
      expect(find.text(zhStrings['portal_tab_shop']!), findsAtLeastNWidgets(1));
    });
  });

  group('Runtime Language Switching', () {
    testWidgets('PlayerPortalShell switches between 中文, English, and 日本語 at runtime', (WidgetTester tester) async {
      await tester.pumpWidget(
        const SodMobileApp(
          initialIsAdmin: false,
          initialPortalTab: 0,
          initialLang: AppLang.zh,
        ),
      );
      await tester.pump();

      expect(find.text(zhStrings['portal_tab_home']!), findsAtLeastNWidgets(1));

      // Switch to English
      await tester.tap(find.byIcon(Icons.translate));
      await tester.pumpAndSettle();
      await tester.tap(find.text('English'));
      await tester.pumpAndSettle();
      expect(find.text(enStrings['portal_tab_home']!), findsAtLeastNWidgets(1));
      expect(find.text(enStrings['portal_tab_community']!), findsAtLeastNWidgets(1));

      // Switch to 日本語
      await tester.tap(find.byIcon(Icons.translate));
      await tester.pumpAndSettle();
      await tester.tap(find.text('日本語'));
      await tester.pumpAndSettle();
      expect(find.text(jaStrings['portal_tab_home']!), findsAtLeastNWidgets(1));
      expect(find.text(jaStrings['portal_tab_community']!), findsAtLeastNWidgets(1));
    });

    testWidgets('HomeShell switches between 中文, English, and 日本語 at runtime', (WidgetTester tester) async {
      await tester.pumpWidget(const SodMobileApp(initialIsAdmin: true, initialLang: AppLang.zh));
      await tester.pump();

      expect(find.text(zhStrings['nav_overview']!), findsAtLeastNWidgets(1));
      expect(find.text(zhStrings['nav_settings']!), findsAtLeastNWidgets(1));

      // Switch to English via unified Admin menu sheet
      await tester.tap(find.byIcon(Icons.admin_panel_settings_outlined));
      await tester.pumpAndSettle();
      await tester.tap(find.byIcon(Icons.translate));
      await tester.pumpAndSettle();
      await tester.tap(find.text('English'));
      await tester.pumpAndSettle();
      expect(find.text(enStrings['nav_overview']!), findsAtLeastNWidgets(1));
      expect(find.text(enStrings['nav_settings']!), findsAtLeastNWidgets(1));

      // Switch to 日本語 via unified Admin menu sheet
      await tester.tap(find.byIcon(Icons.admin_panel_settings_outlined));
      await tester.pumpAndSettle();
      await tester.tap(find.byIcon(Icons.translate));
      await tester.pumpAndSettle();
      await tester.tap(find.text('日本語'));
      await tester.pumpAndSettle();
      expect(find.text(jaStrings['nav_overview']!), findsAtLeastNWidgets(1));
      expect(find.text(jaStrings['nav_settings']!), findsAtLeastNWidgets(1));
    });
  });

  group('Mobile viewport (360x780 & 390x844) zero-overflow', () {
    void setViewport(WidgetTester tester, Size size) {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
    }

    Future<void> disposeTree(WidgetTester tester) async {
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pump();
      expect(tester.takeException(), isNull);
    }

    testWidgets('HomeShell native mobile at 360x780 switches all 5 tabs with zero overflow', (WidgetTester tester) async {
      setViewport(tester, const Size(360, 780));
      final recordedErrors = <FlutterErrorDetails>[];
      final prevOnError = FlutterError.onError;
      FlutterError.onError = (details) {
        recordedErrors.add(details);
        prevOnError?.call(details);
      };
      addTearDown(() => FlutterError.onError = prevOnError);

      await tester.pumpWidget(const SodMobileApp(initialIsAdmin: true, initialLang: AppLang.zh));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 200));
      expect(tester.takeException(), isNull);

      expect(find.byType(HomeShell), findsOneWidget);
      expect(find.byType(NavigationBar), findsOneWidget);

      for (final key in const ['nav_overview', 'nav_users', 'nav_content', 'nav_assets', 'nav_settings']) {
        final tabFinder = find.descendant(
          of: find.byType(NavigationBar),
          matching: find.text(zhStrings[key]!),
        );
        expect(tabFinder, findsOneWidget, reason: 'Missing bottom tab $key');
        await tester.tap(tabFinder);
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 300));
        expect(tester.takeException(), isNull, reason: 'Unexpected error/overflow on $key');
      }

      expect(recordedErrors, isEmpty);
      await disposeTree(tester);
    });

    testWidgets('HomeShell(forceWebAdminLayout: true) at 390x844 renders 5 bottom tabs + AppBar without overflow', (WidgetTester tester) async {
      setViewport(tester, const Size(390, 844));
      final recordedErrors = <FlutterErrorDetails>[];
      final prevOnError = FlutterError.onError;
      FlutterError.onError = (details) {
        recordedErrors.add(details);
        prevOnError?.call(details);
      };
      addTearDown(() => FlutterError.onError = prevOnError);

      await tester.pumpWidget(
        AppL10nScope(
          controller: AppLocaleController(initialLang: AppLang.zh),
          child: const MaterialApp(
            home: HomeShell(forceWebAdminLayout: true),
          ),
        ),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 200));
      expect(tester.takeException(), isNull);

      expect(find.byType(AppBar), findsOneWidget);
      expect(find.text(zhStrings['nav_admin_title']!), findsOneWidget);
      expect(find.byIcon(Icons.translate), findsOneWidget);
      expect(find.byType(NavigationBar), findsOneWidget);

      for (final key in const ['nav_overview', 'nav_users', 'nav_content', 'nav_assets', 'nav_settings']) {
        final tabFinder = find.descendant(
          of: find.byType(NavigationBar),
          matching: find.text(zhStrings[key]!),
        );
        expect(tabFinder, findsOneWidget, reason: 'Missing bottom tab $key');
        await tester.tap(tabFinder);
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 300));
        expect(tester.takeException(), isNull, reason: 'Unexpected error/overflow on $key');
      }

      expect(recordedErrors, isEmpty);
      await disposeTree(tester);
    });

    testWidgets('PlayerPortalShell at 360x780 switches all 5 tabs, explore subtabs, and languages with zero overflow', (WidgetTester tester) async {
      setViewport(tester, const Size(360, 780));
      final recordedErrors = <FlutterErrorDetails>[];
      final prevOnError = FlutterError.onError;
      FlutterError.onError = (details) {
        recordedErrors.add(details);
        prevOnError?.call(details);
      };
      addTearDown(() => FlutterError.onError = prevOnError);

      await tester.pumpWidget(
        const SodMobileApp(
          initialIsAdmin: false,
          initialPortalTab: 0,
          initialLang: AppLang.zh,
        ),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 200));
      expect(tester.takeException(), isNull);

      expect(find.byType(PlayerPortalShell), findsOneWidget);
      expect(find.byType(NavigationBar), findsOneWidget);

      for (final key in const [
        'portal_tab_home',
        'portal_tab_profile',
        'portal_tab_community',
        'portal_tab_charts',
      ]) {
        final tabFinder = find.descendant(
          of: find.byType(NavigationBar),
          matching: find.text(zhStrings[key]!),
        );
        expect(tabFinder, findsOneWidget, reason: 'Missing portal tab $key');
        await tester.tap(tabFinder);
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 300));
        expect(tester.takeException(), isNull, reason: 'Unexpected error/overflow on $key');
      }

      expect(find.byType(PortalChartsScreen), findsOneWidget);
      await tester.tap(find.descendant(
        of: find.byType(NavigationBar),
        matching: find.text(zhStrings['portal_tab_community']!),
      ));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.byType(PortalCommunityScreen), findsOneWidget);
      expect(tester.takeException(), isNull);

      // Runtime language switching (zh -> en -> ja) at 360x780
      await tester.tap(find.byIcon(Icons.translate));
      await tester.pumpAndSettle();
      await tester.tap(find.text('English'));
      await tester.pumpAndSettle();
      expect(find.text(enStrings['portal_tab_home']!), findsAtLeastNWidgets(1));
      expect(find.text(enStrings['portal_tab_charts']!), findsAtLeastNWidgets(1));
      expect(tester.takeException(), isNull);

      await tester.tap(find.byIcon(Icons.translate));
      await tester.pumpAndSettle();
      await tester.tap(find.text('日本語'));
      await tester.pumpAndSettle();
      expect(find.text(jaStrings['portal_tab_home']!), findsAtLeastNWidgets(1));
      expect(find.text(jaStrings['portal_tab_charts']!), findsAtLeastNWidgets(1));
      expect(tester.takeException(), isNull);

      expect(recordedErrors, isEmpty);
      await disposeTree(tester);
    });
  });

  group('Monet theme controller & picker', () {
    test('AppThemeController updates seed color, variant, theme mode, and resets cleanly', () {
      final ctrl = AppThemeController();
      expect(ctrl.seedColor, kDefaultMonetSeed);
      expect(ctrl.variant, DynamicSchemeVariant.expressive);
      expect(ctrl.themeMode, ThemeMode.system);

      ctrl.setSeedColor(const Color(0xFFE91E63));
      ctrl.setVariant(DynamicSchemeVariant.vibrant);
      ctrl.setThemeMode(ThemeMode.dark);

      expect(ctrl.seedHex, '#E91E63');
      expect(ctrl.variant, DynamicSchemeVariant.vibrant);
      expect(ctrl.themeMode, ThemeMode.dark);

      ctrl.reset();
      expect(ctrl.seedColor, kDefaultMonetSeed);
      expect(ctrl.variant, DynamicSchemeVariant.expressive);
      expect(ctrl.themeMode, ThemeMode.system);
    });

    testWidgets('showMonetThemeSheet opens and updates theme at 390x844 with zero overflow', (WidgetTester tester) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      await tester.pumpWidget(
        const SodMobileApp(
          initialIsAdmin: false,
          initialPortalTab: 0,
          initialLang: AppLang.zh,
        ),
      );
      await tester.pump();

      await tester.tap(find.byIcon(Icons.menu));
      await tester.pumpAndSettle();

      expect(find.text(zhStrings['theme_monet_title']!), findsOneWidget);
      await tester.tap(find.text(zhStrings['theme_monet_title']!));
      await tester.pumpAndSettle();

      expect(find.text(zhStrings['theme_seed_color']!), findsOneWidget);
      await tester.enterText(find.byType(TextField), '#E91E63');
      await tester.tap(find.text(zhStrings['common_apply']!));
      await tester.pumpAndSettle();

      await tester.tap(find.text('Vibrant'));
      await tester.pumpAndSettle();

      final themeScope = tester.element(find.byType(PlayerPortalShell));
      expect(AppThemeScope.of(themeScope).seedHex, '#E91E63');
      expect(AppThemeScope.of(themeScope).variant, DynamicSchemeVariant.vibrant);
      expect(tester.takeException(), isNull);
    });

    testWidgets('Portal login trigger opens auth modal directly at 390x844 with zero overflow', (WidgetTester tester) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      await tester.pumpWidget(
        const SodMobileApp(
          initialIsAdmin: false,
          initialPortalTab: 0,
          initialLang: AppLang.zh,
        ),
      );
      await tester.pump();

      await tester.tap(find.byIcon(Icons.menu));
      await tester.pumpAndSettle();

      await tester.tap(find.text(zhStrings['portal_login_register']!).last);
      await tester.pumpAndSettle();

      expect(find.text(zhStrings['portal_web_username']!), findsOneWidget);
      expect(find.text(zhStrings['portal_password']!), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('CreditsPage renders cleanly at 390x844 with project attribution & license', (WidgetTester tester) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      final localeCtrl = AppLocaleController(initialLang: AppLang.zh);
      await tester.pumpWidget(
        AppL10nScope(
          controller: localeCtrl,
          child: const MaterialApp(
            home: CreditsPage(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Sirius'), findsOneWidget);
      expect(find.text('GPL-3.0'), findsOneWidget);
      await tester.scrollUntilVisible(
        find.text(zhStrings['credits_repo_title']!),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text(zhStrings['credits_repo_title']!), findsOneWidget);
      expect(find.text(zhStrings['credits_repo_desc']!), findsOneWidget);
      await tester.scrollUntilVisible(
        find.text(zhStrings['credits_author_title']!),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text(zhStrings['credits_author_title']!), findsOneWidget);
      expect(find.text(zhStrings['credits_author_desc']!), findsOneWidget);
      await tester.scrollUntilVisible(
        find.text('UnknownSekai/server-of-dreams'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('UnknownSekai/server-of-dreams'), findsOneWidget);
      await tester.scrollUntilVisible(
        find.text(zhStrings['credits_oss_licenses']!),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text(zhStrings['credits_oss_licenses']!), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('PortalAnnouncementDetailPage renders banner, title, badge, and rich Markdown at 390x844', (WidgetTester tester) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      const mdBody = '''
# Overview
**Important** maintenance `v2` update [Details](https://example.com)

> Please backup before maintenance.

- Item A
- [x] Checklist done

| Env | Status |
| --- | --- |
| Prod | Online |

```
systemctl restart sod-server
```
''';

      final localeCtrl = AppLocaleController(initialLang: AppLang.zh);
      await tester.pumpWidget(
        AppL10nScope(
          controller: localeCtrl,
          child: const MaterialApp(
            home: PortalAnnouncementDetailPage(
              announcement: {
                'id': 1,
                'title': 'System Maintenance Notice',
                'notification_category': 5,
                'sort_order': -1,
                'posting_at': '2026-12-13T03:00:00Z',
                'banner_path': '/static/welcome.png',
                'body': mdBody,
              },
            ),
          ),
        ),
      );
      await tester.pump();

      expect(find.text('System Maintenance Notice'), findsOneWidget);
      expect(find.text(zhStrings['content_ann_cat5']!), findsOneWidget);
      expect(find.text('Overview'), findsOneWidget);
      expect(find.byType(Table), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('PortalChartSubmitPage renders song-grouped multi-difficulty editor cleanly at 390x844', (WidgetTester tester) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      final api = PlayerApi();
      final localeCtrl = AppLocaleController(initialLang: AppLang.zh);
      await tester.pumpWidget(
        AppL10nScope(
          controller: localeCtrl,
          child: MaterialApp(
            home: PortalChartSubmitPage(api: api),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Music ID'), findsNothing);
      expect(find.text(zhStrings['chart_section_song']!), findsOneWidget);
      expect(find.text('4 · Stella'), findsAtLeastNWidgets(2));

      await tester.scrollUntilVisible(
        find.text('1 · Normal'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('1 · Normal'));
      await tester.pumpAndSettle();

      expect(find.text(zhStrings['chart_section_diffs']!.replaceAll('{n}', '2')), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('PlayerPortalShell logs in automatically via email login link token', (WidgetTester tester) async {
      final api = _FakeEmailLinkPlayerApi();
      final localeCtrl = AppLocaleController(initialLang: AppLang.zh);
      await tester.pumpWidget(
        AppL10nScope(
          controller: localeCtrl,
          child: MaterialApp(
            home: PlayerPortalShell(
              initialEmailLoginToken: 'valid-tok',
              api: api,
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(api.lastLoginToken, 'valid-tok');
      expect(find.text(zhStrings['portal_email_link_login_ok']!), findsOneWidget);
      expect(tester.takeException(), isNull);
    });

    testWidgets('PlayerPortalShell shows error notice when email login link token is invalid', (WidgetTester tester) async {
      final api = _FakeEmailLinkPlayerApi(shouldSucceed: false);
      final localeCtrl = AppLocaleController(initialLang: AppLang.zh);
      await tester.pumpWidget(
        AppL10nScope(
          controller: localeCtrl,
          child: MaterialApp(
            home: PlayerPortalShell(
              initialEmailLoginToken: 'expired-tok',
              api: api,
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(api.lastLoginToken, 'expired-tok');
      expect(find.text(zhStrings['portal_email_link_login_fail']!), findsOneWidget);
      expect(tester.takeException(), isNull);
    });
  });
}

class _FakeEmailLinkPlayerApi extends PlayerApi {
  final bool shouldSucceed;
  String? lastLoginToken;

  _FakeEmailLinkPlayerApi({this.shouldSucceed = true});

  @override
  Future<Map<String, dynamic>> fetchPublicInfo() async {
    return {
      'ok': true,
      'portal': {'enabled': true, 'site_title': 'Sirius'},
    };
  }

  @override
  Future<Map<String, dynamic>> loginByEmailToken({required String loginToken}) async {
    lastLoginToken = loginToken;
    if (shouldSucceed) {
      return {
        'ok': true,
        'token': 'fake-jwt',
        'web_user': {
          'web_user_id': 1,
          'username': 'player1',
          'display_name': 'Player One',
        },
      };
    }
    return {
      'ok': false,
      'error': 'invalid or expired email login link',
    };
  }
}
