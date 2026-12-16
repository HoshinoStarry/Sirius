import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/player_api.dart';
import '../services/player_storage_stub.dart'
    if (dart.library.js_interop) '../services/player_storage_web.dart' as storage;
import '../ui/app_theme.dart';
import '../ui/app_widgets.dart';
import '../ui/credits_page.dart';
import 'portal_account_settings_page.dart';
import 'portal_charts_screen.dart';
import 'portal_community_screen.dart';
import 'portal_download_page.dart';
import 'portal_home_screen.dart';
import 'portal_profile_screen.dart';
import 'portal_shop_screen.dart';

class PlayerPortalShell extends StatefulWidget {
  final int initialTab;
  final bool openShopOnLaunch;
  final bool openDownloadOnLaunch;
  final String? initialEmailLoginToken;
  final PlayerApi? api;
  final void Function({int? adminTab, int? contentTab})? onOpenAdmin;

  const PlayerPortalShell({
    super.key,
    this.initialTab = 0,
    this.openShopOnLaunch = false,
    this.openDownloadOnLaunch = false,
    this.initialEmailLoginToken,
    this.api,
    this.onOpenAdmin,
  });

  @override
  State<PlayerPortalShell> createState() => _PlayerPortalShellState();
}

class _PlayerPortalShellState extends State<PlayerPortalShell> {
  late final PlayerApi _api;
  late final bool _ownsApi;
  late int _index;
  late bool _loggingInByEmailLink;
  String? _lastBrandTitle;
  String? _lastBrandLogo;

  @override
  void initState() {
    super.initState();
    _ownsApi = widget.api == null;
    _api = widget.api ?? PlayerApi();
    _index = widget.initialTab.clamp(0, 3);
    _loggingInByEmailLink = (widget.initialEmailLoginToken?.trim().isNotEmpty ?? false);
    _api.addListener(_onApiChanged);
    _bootstrap();
    if (widget.openShopOnLaunch) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _openShopPage();
      });
    } else if (widget.openDownloadOnLaunch) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _openDownloadPage();
      });
    }
  }

  @override
  void dispose() {
    _api.removeListener(_onApiChanged);
    if (_ownsApi) _api.dispose();
    super.dispose();
  }

  void _onApiChanged() {
    if (mounted) setState(() {});
  }

  Future<void> _bootstrap() async {
    await _api.fetchPublicInfo();
    final magicToken = widget.initialEmailLoginToken?.trim() ?? '';
    if (magicToken.isNotEmpty) {
      if (kIsWeb) {
        storage.replaceBrowserPath('/');
      }
      final res = await _api.loginByEmailToken(loginToken: magicToken);
      if (!mounted) return;
      setState(() => _loggingInByEmailLink = false);
      if (res['ok'] == true) {
        ScaffoldMessenger.maybeOf(context)?.showSnackBar(
          SnackBar(content: Text(context.tr('portal_email_link_login_ok'))),
        );
      } else {
        if (_api.hasToken) {
          await _api.fetchMe();
        }
        if (!mounted) return;
        ScaffoldMessenger.maybeOf(context)?.showSnackBar(
          SnackBar(content: Text(context.tr('portal_email_link_login_fail'))),
        );
      }
      return;
    }
    if (_api.hasToken) {
      await _api.fetchMe();
    }
  }

  void _openAdminConsole() {
    if (kIsWeb) {
      storage.replaceBrowserPath('/admin/');
    }
    widget.onOpenAdmin?.call();
  }

  void _openSettings() {
    Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => PortalAccountSettingsPage(
          api: _api,
          onOpenAdmin: _openAdminConsole,
        ),
      ),
    );
  }

  void _openCredits() {
    Navigator.of(context).push<void>(
      MaterialPageRoute(builder: (_) => const CreditsPage()),
    );
  }

  void _openShopPage() {
    Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => Scaffold(
          appBar: AppBar(title: Text(context.tr('portal_tab_shop'))),
          body: PortalShopScreen(
            api: _api,
            onOpenLogin: () => showPortalAuthModal(context, _api),
          ),
        ),
      ),
    );
  }

  void _openDownloadPage() {
    Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => PortalClientDownloadPage(
          api: _api,
          onOpenLogin: () => showPortalAuthModal(context, _api),
        ),
      ),
    );
  }

  void _openMobileMenuSheet({
    required String siteTitle,
    required Map<String, dynamic>? webUser,
    required bool isAdmin,
  }) {
    final themeCtrl = AppThemeScope.maybeOf(context);
    final rawDisplay = (webUser?['display_name'] ?? '').toString().trim();
    final rawUsername = (webUser?['username'] ?? '').toString().trim();
    final fullNick = rawDisplay.isNotEmpty
        ? rawDisplay
        : (rawUsername.isNotEmpty ? rawUsername : 'User');
    showResponsiveSheet<void>(
      context: context,
      title: _api.isLoggedIn ? fullNick : (siteTitle.isEmpty ? 'Sirius' : siteTitle),
      builder: (ctx) {
        final cs = Theme.of(ctx).colorScheme;
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ExpressiveListGroup(
              children: [
                ListTile(
                  leading: Icon(_api.isLoggedIn ? Icons.account_circle : Icons.login, size: 20),
                  title: Text(
                    _api.isLoggedIn
                        ? (rawDisplay.isNotEmpty && rawDisplay != rawUsername
                            ? '$rawDisplay (@$rawUsername)'
                            : '@${rawUsername.isNotEmpty ? rawUsername : 'User'}')
                        : ctx.tr('portal_login_register'),
                  ),
                  subtitle: _api.isLoggedIn ? Text(ctx.tr('portal_tab_profile')) : null,
                  trailing: const Icon(Icons.chevron_right, size: 20),
                  onTap: () {
                    Navigator.of(ctx).pop();
                    if (_api.isLoggedIn) {
                      setState(() => _index = 1);
                    } else {
                      showPortalAuthModal(context, _api);
                    }
                  },
                ),
                if (_api.isLoggedIn)
                  ListTile(
                    leading: const Icon(Icons.settings_outlined, size: 20),
                    title: Text(ctx.tr('nav_settings')),
                    trailing: const Icon(Icons.chevron_right, size: 20),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      _openSettings();
                    },
                  ),
                ListTile(
                  leading: const Icon(Icons.download_rounded, size: 20),
                  title: Text(ctx.tr('portal_client_dl_page_title')),
                  trailing: const Icon(Icons.chevron_right, size: 20),
                  onTap: () {
                    Navigator.of(ctx).pop();
                    _openDownloadPage();
                  },
                ),
                ListTile(
                  leading: Icon(Icons.palette_outlined, size: 20, color: themeCtrl?.seedColor ?? cs.primary),
                  title: Text(ctx.tr('theme_monet_title')),
                  trailing: Container(
                    width: 18,
                    height: 18,
                    decoration: BoxDecoration(
                      color: themeCtrl?.seedColor ?? cs.primary,
                      shape: BoxShape.circle,
                    ),
                  ),
                  onTap: () {
                    Navigator.of(ctx).pop();
                    showMonetThemeSheet(context);
                  },
                ),
                if (isAdmin)
                  ListTile(
                    leading: const Icon(Icons.admin_panel_settings_outlined, size: 20),
                    title: Text(ctx.tr('nav_admin_title')),
                    trailing: const Icon(Icons.chevron_right, size: 20),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      _openAdminConsole();
                    },
                  ),
                ListTile(
                  leading: const Icon(Icons.info_outline, size: 20),
                  title: Text(ctx.tr('credits_title')),
                  trailing: const Icon(Icons.chevron_right, size: 20),
                  onTap: () {
                    Navigator.of(ctx).pop();
                    _openCredits();
                  },
                ),
              ],
            ),
            if (_api.isLoggedIn) ...[
              const SizedBox(height: 12),
              ExpressiveListGroup(
                children: [
                  ListTile(
                    leading: Icon(Icons.logout, size: 20, color: cs.error),
                    title: Text(ctx.tr('portal_logout'), style: TextStyle(color: cs.error)),
                    onTap: () async {
                      Navigator.of(ctx).pop();
                      final ok = await confirmLogoutDialog(context);
                      if (ok && mounted) {
                        _api.logout();
                      }
                    },
                  ),
                ],
              ),
            ],
          ],
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final isWide = MediaQuery.sizeOf(context).width >= kWideBreakpoint;
    final cs = Theme.of(context).colorScheme;
    final portal = _api.portalConfig;
    final siteTitle = (portal['site_title'] ?? 'Sirius').toString();
    final siteLogoUrl = (portal['site_logo_url'] ?? '').toString().trim();
    final siteNotice = (portal['site_notice'] ?? '').toString().trim();
    final portalEnabled = portal['enabled'] != false;
    final effectiveTitle = siteTitle.trim().isEmpty ? 'Sirius' : siteTitle.trim();
    if (kIsWeb &&
        (_lastBrandTitle != effectiveTitle || _lastBrandLogo != siteLogoUrl)) {
      _lastBrandTitle = effectiveTitle;
      _lastBrandLogo = siteLogoUrl;
      storage.updateBrowserBrand(
        title: effectiveTitle,
        faviconUrl: siteLogoUrl,
      );
    }

    final webUser = _api.webUser;
    final isAdmin = (webUser?['role'] ?? '').toString() == 'admin';
    final rawDisplay = (webUser?['display_name'] ?? '').toString().trim();
    final rawUsername = (webUser?['username'] ?? '').toString().trim();
    final fullNick = rawDisplay.isNotEmpty
        ? rawDisplay
        : (rawUsername.isNotEmpty ? rawUsername : 'User');
    final pages = [
      PortalHomeScreen(
        api: _api,
        isAdmin: isAdmin,
        onNavigateTab: (i) => setState(() => _index = i.clamp(0, 3)),
        onOpenLogin: () => showPortalAuthModal(context, _api),
        onOpenAdminAnnouncements: () {
          if (kIsWeb) {
            storage.replaceBrowserPath('/admin/');
          }
          widget.onOpenAdmin?.call(adminTab: 2, contentTab: 2);
        },
      ),
      PortalProfileScreen(api: _api, onOpenAdmin: _openAdminConsole),
      PortalCommunityScreen(api: _api),
      PortalChartsScreen(api: _api),
    ];

    final activeView = pages[_index];

    final bodyContent = !portalEnabled
        ? Center(
            child: Padding(
              padding: const EdgeInsets.all(24),
              child: Text(context.tr('portal_closed_notice')),
            ),
          )
        : Column(
            children: [
              if (siteNotice.isNotEmpty)
                Container(
                  width: double.infinity,
                  color: cs.secondaryContainer,
                  padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
                  child: Row(
                    children: [
                      Icon(Icons.campaign_outlined, size: 16, color: cs.onSecondaryContainer),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          siteNotice,
                          style: Theme.of(context).textTheme.bodySmall?.copyWith(
                                color: cs.onSecondaryContainer,
                                fontWeight: FontWeight.w500,
                              ),
                        ),
                      ),
                    ],
                  ),
                ),
              Expanded(
                child: _loggingInByEmailLink
                    ? Center(
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const CircularProgressIndicator(),
                            const SizedBox(height: 12),
                            Text(context.tr('portal_email_link_logging_in')),
                          ],
                        ),
                      )
                    : activeView,
              ),
            ],
          );

    return Scaffold(
      appBar: AppBar(
        titleSpacing: 16,
        title: Row(
          children: [
            SiteLogoWidget(logoUrl: siteLogoUrl, size: 26, borderRadius: 7),
            const SizedBox(width: 10),
            Expanded(
              child: Text(
                siteTitle.isEmpty ? 'Sirius' : siteTitle,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: Theme.of(context).textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600),
              ),
            ),
          ],
        ),
        actions: isWide
            ? (!_api.isLoggedIn
                ? [
                    if (_api.clientDownloads['enabled'] == true)
                      IconButton(
                        tooltip: context.tr('portal_client_dl_page_title'),
                        icon: const Icon(Icons.download_rounded, size: 22),
                        onPressed: _openDownloadPage,
                      ),
                    IconButton(
                      tooltip: context.tr('theme_monet_title'),
                      icon: const Icon(Icons.palette_outlined, size: 22),
                      onPressed: () => showMonetThemeSheet(context),
                    ),
                    IconButton(
                      tooltip: context.tr('credits_title'),
                      icon: const Icon(Icons.info_outline, size: 22),
                      onPressed: _openCredits,
                    ),
                    const LanguageSwitcherButton(),
                    const SizedBox(width: 4),
                    FilledButton.tonalIcon(
                      style: FilledButton.styleFrom(
                        minimumSize: const Size(0, 34),
                        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 0),
                      ),
                      onPressed: () => showPortalAuthModal(context, _api),
                      icon: const Icon(Icons.login_rounded, size: 18),
                      label: Text(context.tr('portal_login_register')),
                    ),
                    const SizedBox(width: 10),
                  ]
                : [
                    if (_api.clientDownloads['enabled'] == true)
                      IconButton(
                        tooltip: context.tr('portal_client_dl_page_title'),
                        icon: const Icon(Icons.download_rounded, size: 22),
                        onPressed: _openDownloadPage,
                      ),
                    TextButton.icon(
                      style: TextButton.styleFrom(
                        minimumSize: const Size(0, 36),
                        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 0),
                      ),
                      onPressed: () => _openMobileMenuSheet(
                        siteTitle: siteTitle,
                        webUser: webUser,
                        isAdmin: isAdmin,
                      ),
                      icon: const Icon(Icons.account_circle_outlined, size: 20),
                      label: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 240),
                        child: Text(
                          fullNick,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: Theme.of(context).textTheme.labelLarge?.copyWith(fontWeight: FontWeight.w600),
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                  ])
            : (!_api.isLoggedIn
                ? [
                    const LanguageSwitcherButton(),
                    IconButton(
                      tooltip: context.tr('common_more'),
                      icon: const Icon(Icons.menu, size: 22),
                      onPressed: () => _openMobileMenuSheet(
                        siteTitle: siteTitle,
                        webUser: webUser,
                        isAdmin: isAdmin,
                      ),
                    ),
                    const SizedBox(width: 4),
                  ]
                : [
                    if (_api.clientDownloads['enabled'] == true)
                      IconButton(
                        tooltip: context.tr('portal_client_dl_page_title'),
                        icon: const Icon(Icons.download_rounded, size: 22),
                        onPressed: _openDownloadPage,
                      ),
                    TextButton.icon(
                      style: TextButton.styleFrom(
                        minimumSize: const Size(0, 36),
                        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 0),
                      ),
                      onPressed: () => _openMobileMenuSheet(
                        siteTitle: siteTitle,
                        webUser: webUser,
                        isAdmin: isAdmin,
                      ),
                      icon: const Icon(Icons.account_circle_outlined, size: 20),
                      label: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 150),
                        child: Text(
                          fullNick,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: Theme.of(context).textTheme.labelLarge?.copyWith(fontWeight: FontWeight.w600),
                        ),
                      ),
                    ),
                    const SizedBox(width: 4),
                  ]),
      ),
      body: isWide
          ? Row(
              children: [
                NavigationRail(
                  selectedIndex: _index,
                  labelType: NavigationRailLabelType.all,
                  onDestinationSelected: (i) => setState(() => _index = i),
                  destinations: [
                    NavigationRailDestination(icon: const Icon(Icons.home_outlined), selectedIcon: const Icon(Icons.home), label: Text(context.tr('portal_tab_home'))),
                    NavigationRailDestination(icon: const Icon(Icons.person_outline), selectedIcon: const Icon(Icons.person), label: Text(context.tr('portal_tab_profile'))),
                    NavigationRailDestination(icon: const Icon(Icons.leaderboard_outlined), selectedIcon: const Icon(Icons.leaderboard), label: Text(context.tr('portal_tab_community'))),
                    NavigationRailDestination(icon: const Icon(Icons.music_note_outlined), selectedIcon: const Icon(Icons.music_note), label: Text(context.tr('portal_tab_charts'))),
                  ],
                ),
                const VerticalDivider(thickness: 1, width: 1),
                Expanded(child: bodyContent),
              ],
            )
          : bodyContent,
      bottomNavigationBar: isWide
          ? null
          : NavigationBar(
              selectedIndex: _index,
              onDestinationSelected: (i) => setState(() => _index = i),
              destinations: [
                NavigationDestination(icon: const Icon(Icons.home_outlined), selectedIcon: const Icon(Icons.home), label: context.tr('portal_tab_home')),
                NavigationDestination(icon: const Icon(Icons.person_outline), selectedIcon: const Icon(Icons.person), label: context.tr('portal_tab_profile')),
                NavigationDestination(icon: const Icon(Icons.leaderboard_outlined), selectedIcon: const Icon(Icons.leaderboard), label: context.tr('portal_tab_community')),
                NavigationDestination(icon: const Icon(Icons.music_note_outlined), selectedIcon: const Icon(Icons.music_note), label: context.tr('portal_tab_charts')),
              ],
            ),
    );
  }
}
