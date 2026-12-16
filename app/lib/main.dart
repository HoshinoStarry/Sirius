import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'l10n/app_l10n.dart';
import 'player/player_portal_shell.dart';
import 'screens/assets_screen.dart';
import 'screens/community_monitor_screen.dart';
import 'screens/content_studio_screen.dart';
import 'screens/dashboard_screen.dart';
import 'screens/logs_screen.dart';
import 'screens/settings_screen.dart';
import 'screens/users_screen.dart';
import 'services/player_storage_stub.dart'
    if (dart.library.js_interop) 'services/player_storage_web.dart' as storage;
import 'services/sod_bridge.dart';
import 'ui/app_theme.dart';
import 'ui/app_widgets.dart';
import 'ui/credits_page.dart';

void main() {
  runApp(const SodMobileApp());
}

class SodMobileApp extends StatefulWidget {
  final bool? initialIsAdmin;
  final int? initialPortalTab;
  final bool openShopOnLaunch;
  final bool openDownloadOnLaunch;
  final AppLang? initialLang;
  final String? initialEmailLoginToken;

  const SodMobileApp({
    super.key,
    this.initialIsAdmin,
    this.initialPortalTab,
    this.openShopOnLaunch = false,
    this.openDownloadOnLaunch = false,
    this.initialLang,
    this.initialEmailLoginToken,
  });

  @override
  State<SodMobileApp> createState() => _SodMobileAppState();
}

class _SodMobileAppState extends State<SodMobileApp> {
  late bool _isAdmin;
  late int _portalInitialTab;
  late bool _openShopOnLaunch;
  late bool _openDownloadOnLaunch;
  String? _initialEmailLoginToken;
  int? _adminInitialTab;
  int? _adminContentTab;
  late final AppLocaleController _localeCtrl;
  late final AppThemeController _themeCtrl;

  @override
  void initState() {
    super.initState();
    _localeCtrl = AppLocaleController(initialLang: widget.initialLang);
    _themeCtrl = AppThemeController();
    final explicitEmailTok = widget.initialEmailLoginToken?.trim();
    if (explicitEmailTok != null && explicitEmailTok.isNotEmpty) {
      _initialEmailLoginToken = explicitEmailTok;
    } else if (kIsWeb) {
      final qTok = Uri.base.queryParameters['email_login']?.trim();
      if (qTok != null && qTok.isNotEmpty) {
        _initialEmailLoginToken = qTok;
      }
    }
    if (widget.initialIsAdmin != null) {
      _isAdmin = widget.initialIsAdmin!;
      _portalInitialTab = widget.initialPortalTab ?? 0;
      _openShopOnLaunch = widget.openShopOnLaunch;
      _openDownloadOnLaunch = widget.openDownloadOnLaunch;
    } else if (kIsWeb) {
      final path = Uri.base.path;
      _isAdmin = path.startsWith('/admin');
      _openShopOnLaunch = widget.openShopOnLaunch || path.startsWith('/web-shop');
      _openDownloadOnLaunch = widget.openDownloadOnLaunch ||
          path.startsWith('/download') ||
          path.startsWith('/clients');
      _portalInitialTab = widget.initialPortalTab ?? 0;
    } else {
      _isAdmin = true;
      _portalInitialTab = widget.initialPortalTab ?? 0;
      _openShopOnLaunch = widget.openShopOnLaunch;
      _openDownloadOnLaunch = widget.openDownloadOnLaunch;
    }
  }

  @override
  void dispose() {
    _localeCtrl.dispose();
    _themeCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AppL10nScope(
      controller: _localeCtrl,
      child: AppThemeScope(
        controller: _themeCtrl,
        child: AnimatedBuilder(
          animation: Listenable.merge([_localeCtrl, _themeCtrl]),
          builder: (context, _) {
            return MaterialApp(
              title: 'Sirius',
              debugShowCheckedModeBanner: false,
              locale: _localeCtrl.flutterLocale,
              localizationsDelegates: GlobalMaterialLocalizations.delegates,
              supportedLocales: const [
                Locale('zh'),
                Locale('en'),
                Locale('ja'),
              ],
              themeMode: _themeCtrl.themeMode,
              theme: buildAppTheme(
                Brightness.light,
                seedColor: _themeCtrl.seedColor,
                variant: _themeCtrl.variant,
              ),
              darkTheme: buildAppTheme(
                Brightness.dark,
                seedColor: _themeCtrl.seedColor,
                variant: _themeCtrl.variant,
              ),
              builder: (context, child) => TopSnackBarMessenger(
                child: child ?? const SizedBox.shrink(),
              ),
              home: _isAdmin
                  ? HomeShell(
                      initialTab: _adminInitialTab ?? 0,
                      initialContentTab: _adminContentTab,
                      onOpenPortal: () {
                        setState(() {
                          _isAdmin = false;
                          _portalInitialTab = 0;
                        });
                      },
                    )
                  : PlayerPortalShell(
                      initialTab: _portalInitialTab,
                      openShopOnLaunch: _openShopOnLaunch,
                      openDownloadOnLaunch: _openDownloadOnLaunch,
                      initialEmailLoginToken: _initialEmailLoginToken,
                      onOpenAdmin: ({int? adminTab, int? contentTab}) {
                        setState(() {
                          _isAdmin = true;
                          _adminInitialTab = adminTab;
                          _adminContentTab = contentTab;
                        });
                      },
                    ),
            );
          },
        ),
      ),
    );
  }
}

class HomeShell extends StatefulWidget {
  final VoidCallback? onOpenPortal;
  final bool? forceWebAdminLayout;
  final int initialTab;
  final int? initialContentTab;

  const HomeShell({
    super.key,
    this.onOpenPortal,
    this.forceWebAdminLayout,
    this.initialTab = 0,
    this.initialContentTab,
  });

  @override
  State<HomeShell> createState() => _HomeShellState();
}

class _HomeShellState extends State<HomeShell> {
  final SodBridge _bridge = SodBridge();
  int _index = 0;
  int _rebuildSeed = 0;
  bool _authChecking = kIsWeb;
  bool _authRequired = false;
  int? _authStatus;
  String? _deniedUsername;
  String? _adminUsername;
  String? _adminDisplayName;
  String _siteLogoUrl = '';

  @override
  void initState() {
    super.initState();
    _index = widget.initialTab;
    WidgetsBinding.instance.addPostFrameCallback((_) => _bootstrapOnLaunch());
  }

  @override
  void didUpdateWidget(covariant HomeShell oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.initialTab != oldWidget.initialTab) {
      _index = widget.initialTab;
    }
  }

  Future<void> _checkWebAdminAuth() async {
    if (!kIsWeb) return;
    if (mounted) {
      setState(() => _authChecking = true);
    }
    final res = await _bridge.checkAdminAuth();
    if (!mounted) return;
    final unauthorized = res != null &&
        res['ok'] != true &&
        (res['status'] == 401 || res['status'] == 403);
    final webUser = (!unauthorized && res != null && res['ok'] == true)
        ? (res['web_user'] as Map<String, dynamic>?)
        : null;
    setState(() {
      _authChecking = false;
      _authRequired = unauthorized;
      _authStatus = unauthorized ? (res['status'] as int?) : null;
      _deniedUsername = unauthorized ? res['username']?.toString() : null;
      _adminUsername = webUser?['username']?.toString().trim();
      _adminDisplayName = webUser?['display_name']?.toString().trim();
      if (!unauthorized) {
        _rebuildSeed++;
      }
    });
    if (!unauthorized) {
      await _refreshBrand();
    }
  }

  Future<void> _refreshBrand() async {
    final cfg = await _bridge.fetchConfig();
    if (!mounted || cfg == null) return;
    final portal = (cfg['player_portal'] as Map<String, dynamic>?) ?? {};
    final logoUrl = (portal['site_logo_url'] ?? '').toString().trim();
    final siteTitle = (portal['site_title'] ?? 'Sirius').toString().trim();
    if (logoUrl != _siteLogoUrl) {
      setState(() => _siteLogoUrl = logoUrl);
    }
    if (kIsWeb) {
      storage.updateBrowserBrand(
        title: siteTitle.isEmpty ? 'Sirius' : siteTitle,
        faviconUrl: logoUrl,
      );
    }
  }

  Future<void> _bootstrapOnLaunch() async {
    if (kIsWeb) {
      await _checkWebAdminAuth();
      return;
    }
    if ((_bridge.customBaseUrl ?? '').trim().isNotEmpty) return;

    final vpnRunning = await _bridge.isVpnRunning();
    if (vpnRunning) {
      return;
    }

    final started = await _bridge.startLocalServer();
    if (!started || !mounted) {
      return;
    }

    final cfg = await _bridge.fetchConfig();
    if (!mounted) {
      return;
    }
    if (cfg?['auto_start_vpn'] == true) {
      await _bridge.startVpn();
      await Future.delayed(const Duration(milliseconds: 600));
    }
    if (mounted) {
      setState(() => _rebuildSeed++);
    }
  }

  Future<void> _showConnectionDialog() async {
    final result = await Navigator.of(context).push<({String baseUrl, String token})>(
      MaterialPageRoute(
        builder: (_) => _ConnectionSettingsPage(
          initialUrl: _bridge.baseUrl,
          initialToken: _bridge.adminToken,
        ),
      ),
    );
    if (result != null && mounted) {
      setState(() {
        final u = result.baseUrl.trim();
        _bridge.customBaseUrl = u.isEmpty ? null : u;
        _bridge.adminToken = result.token.trim();
        _rebuildSeed++;
      });
      if (kIsWeb) {
        await _checkWebAdminAuth();
      }
    }
  }

  void _openPortal() {
    if (kIsWeb) {
      storage.replaceBrowserPath('/');
    }
    widget.onOpenPortal?.call();
  }

  void _openLogsScreen() {
    Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => Scaffold(
          appBar: AppBar(title: Text(context.tr('nav_logs_title'))),
          body: LogsScreen(bridge: _bridge),
        ),
      ),
    );
  }

  void _openCommunityScreen() {
    Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => Scaffold(
          appBar: AppBar(title: Text(context.tr('nav_community'))),
          body: CommunityMonitorScreen(bridge: _bridge),
        ),
      ),
    );
  }

  void _showAdminLanguageSheet() {
    final current = AppL10nScope.maybeOf(context)?.lang ?? AppLang.zh;
    showResponsiveSheet<void>(
      context: context,
      title: context.tr('common_language'),
      builder: (ctx) {
        final ccs = Theme.of(ctx).colorScheme;
        return ExpressiveListGroup(
          children: AppLang.values.map((lang) {
            return ListTile(
              title: Text(lang.nativeName),
              trailing: current == lang ? Icon(Icons.check, color: ccs.primary) : null,
              onTap: () {
                AppL10nScope.maybeOf(ctx)?.setLang(lang);
                Navigator.of(ctx).pop();
              },
            );
          }).toList(),
        );
      },
    );
  }

  void _openAdminMenuSheet({
    required bool showWebOps,
    required bool isWide,
    required bool hasAuthStored,
  }) {
    final themeCtrl = AppThemeScope.maybeOf(context);
    final currentLang = AppL10nScope.maybeOf(context)?.lang ?? AppLang.zh;
    final rawDisplay = (_adminDisplayName ?? '').trim();
    final rawUser = (_adminUsername ?? '').trim();
    final adminNick = rawDisplay.isNotEmpty
        ? rawDisplay
        : (rawUser.isNotEmpty ? rawUser : context.tr('nav_admin_title'));
    showResponsiveSheet<void>(
      context: context,
      title: adminNick,
      builder: (ctx) {
        final cs = Theme.of(ctx).colorScheme;
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ExpressiveListGroup(
              children: [
                if (showWebOps)
                  ListTile(
                    leading: const Icon(Icons.public, size: 20),
                    title: Text(ctx.tr('nav_portal_link')),
                    trailing: const Icon(Icons.chevron_right, size: 20),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      _openPortal();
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
                ListTile(
                  leading: const Icon(Icons.translate, size: 20),
                  title: Text(ctx.tr('common_language')),
                  trailing: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        currentLang.nativeName,
                        style: Theme.of(ctx).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                      ),
                      const SizedBox(width: 4),
                      const Icon(Icons.chevron_right, size: 20),
                    ],
                  ),
                  onTap: () {
                    Navigator.of(ctx).pop();
                    _showAdminLanguageSheet();
                  },
                ),
                if (!isWide)
                  ListTile(
                    leading: const Icon(Icons.terminal, size: 20),
                    title: Text(ctx.tr('nav_logs')),
                    trailing: const Icon(Icons.chevron_right, size: 20),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      _openLogsScreen();
                    },
                  ),
                if (!kIsWeb)
                  ListTile(
                    leading: const Icon(Icons.vpn_key_outlined, size: 20),
                    title: Text(ctx.tr('nav_conn_auth')),
                    trailing: const Icon(Icons.chevron_right, size: 20),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      _showConnectionDialog();
                    },
                  ),
                ListTile(
                  leading: const Icon(Icons.info_outline, size: 20),
                  title: Text(ctx.tr('credits_title')),
                  trailing: const Icon(Icons.chevron_right, size: 20),
                  onTap: () {
                    Navigator.of(ctx).pop();
                    Navigator.of(context).push<void>(
                      MaterialPageRoute(builder: (_) => const CreditsPage()),
                    );
                  },
                ),
              ],
            ),
            if (hasAuthStored) ...[
              const SizedBox(height: 12),
              ExpressiveListGroup(
                children: [
                  ListTile(
                    leading: Icon(Icons.logout, size: 20, color: cs.error),
                    title: Text(ctx.tr('admin_logout'), style: TextStyle(color: cs.error)),
                    onTap: () async {
                      Navigator.of(ctx).pop();
                      final ok = await confirmLogoutDialog(context);
                      if (ok && mounted) {
                        _bridge.clearAdminAuth();
                        _checkWebAdminAuth();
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
    final showWebOps = widget.forceWebAdminLayout ?? kIsWeb;
    final isWide = MediaQuery.sizeOf(context).width >= kWideBreakpoint;
    final hasAuthStored = kIsWeb && (_bridge.adminToken.isNotEmpty || _bridge.hasStoredWebJwt);

    final pages = [
      DashboardScreen(key: ValueKey('dash_$_rebuildSeed'), bridge: _bridge),
      UsersScreen(key: ValueKey('users_$_rebuildSeed'), bridge: _bridge),
      ContentStudioScreen(
        key: ValueKey('content_$_rebuildSeed'),
        bridge: _bridge,
        initialTab: widget.initialContentTab,
      ),
      AssetsScreen(key: ValueKey('assets_$_rebuildSeed'), bridge: _bridge),
      if (showWebOps)
        CommunityMonitorScreen(key: ValueKey('comm_$_rebuildSeed'), bridge: _bridge),
      SettingsScreen(
        key: ValueKey('settings_$_rebuildSeed'),
        bridge: _bridge,
        onBrandChanged: (title, logoUrl) {
          if (mounted) {
            setState(() => _siteLogoUrl = logoUrl.trim());
          }
        },
      ),
      LogsScreen(key: ValueKey('logs_$_rebuildSeed'), bridge: _bridge),
    ];

    final settingsPageIdx = showWebOps ? 5 : 4;
    final currentIndex = isWide
        ? _index.clamp(0, pages.length - 1)
        : ((_index >= 0 && _index <= 3) ? _index : settingsPageIdx);
    final mobileNavIndex = currentIndex == settingsPageIdx ? 4 : currentIndex;

    if (kIsWeb && _authChecking) {
      return const Scaffold(
        body: Center(child: CircularProgressIndicator()),
      );
    }

    if (kIsWeb && _authRequired) {
      return Scaffold(
        body: SafeArea(
          child: Column(
            children: [
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
                child: Row(
                  children: [
                    TextButton.icon(
                      onPressed: _openPortal,
                      icon: const Icon(Icons.arrow_back, size: 18),
                      label: Text(context.tr('nav_portal_link')),
                    ),
                    const Spacer(),
                    IconButton(
                      tooltip: context.tr('theme_monet_title'),
                      icon: const Icon(Icons.palette_outlined, size: 22),
                      onPressed: () => showMonetThemeSheet(context),
                    ),
                    const LanguageSwitcherButton(),
                  ],
                ),
              ),
              Expanded(
                child: _AdminLoginGate(
                  bridge: _bridge,
                  authStatus: _authStatus,
                  deniedUsername: _deniedUsername,
                  onAuthenticated: _checkWebAdminAuth,
                  onOpenPortal: _openPortal,
                ),
              ),
            ],
          ),
        ),
      );
    }

    return Scaffold(
      appBar: AppBar(
        titleSpacing: 16,
        title: Row(
          children: [
            SiteLogoWidget(logoUrl: _siteLogoUrl, size: 26, borderRadius: 7),
            const SizedBox(width: 10),
            Expanded(
              child: Text(
                showWebOps ? context.tr('nav_admin_title') : context.tr('nav_app_title'),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: Theme.of(context).textTheme.titleMedium?.copyWith(
                      fontWeight: FontWeight.w600,
                    ),
              ),
            ),
          ],
        ),
        actions: isWide
            ? [
                TextButton.icon(
                  style: TextButton.styleFrom(
                    minimumSize: const Size(0, 36),
                    padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 0),
                  ),
                  onPressed: () => _openAdminMenuSheet(
                    showWebOps: showWebOps,
                    isWide: true,
                    hasAuthStored: hasAuthStored,
                  ),
                  icon: const Icon(Icons.admin_panel_settings_outlined, size: 20),
                  label: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 240),
                    child: Text(
                      (_adminDisplayName?.trim().isNotEmpty == true)
                          ? _adminDisplayName!.trim()
                          : ((_adminUsername?.trim().isNotEmpty == true)
                              ? _adminUsername!.trim()
                              : context.tr('nav_admin_title')),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context).textTheme.labelLarge?.copyWith(fontWeight: FontWeight.w600),
                    ),
                  ),
                ),
                const SizedBox(width: 8),
              ]
            : [
                const LanguageSwitcherButton(),
                if (!showWebOps) ...[
                  IconButton(
                    tooltip: context.tr('theme_monet_title'),
                    icon: const Icon(Icons.palette_outlined, size: 22),
                    onPressed: () => showMonetThemeSheet(context),
                  ),
                  IconButton(
                    tooltip: context.tr('nav_logs'),
                    icon: const Icon(Icons.terminal, size: 22),
                    onPressed: _openLogsScreen,
                  ),
                  if (!kIsWeb)
                    IconButton(
                      tooltip: context.tr('nav_conn_auth'),
                      icon: const Icon(Icons.vpn_key_outlined, size: 22),
                      onPressed: _showConnectionDialog,
                    ),
                ] else ...[
                  IconButton(
                    tooltip: context.tr('nav_community'),
                    icon: const Icon(Icons.hub_outlined, size: 22),
                    onPressed: _openCommunityScreen,
                  ),
                  IconButton(
                    tooltip: context.tr('common_more'),
                    icon: const Icon(Icons.more_vert, size: 22),
                    onPressed: () => _openAdminMenuSheet(
                      showWebOps: true,
                      isWide: false,
                      hasAuthStored: hasAuthStored,
                    ),
                  ),
                ],
              ],
      ),
      body: isWide
          ? Row(
              children: [
                NavigationRail(
                  selectedIndex: currentIndex,
                  labelType: NavigationRailLabelType.all,
                  onDestinationSelected: (i) => setState(() => _index = i),
                  destinations: [
                    NavigationRailDestination(icon: const Icon(Icons.dashboard_outlined), selectedIcon: const Icon(Icons.dashboard), label: Text(context.tr('nav_overview'))),
                    NavigationRailDestination(icon: const Icon(Icons.people_outline), selectedIcon: const Icon(Icons.people), label: Text(context.tr('nav_users'))),
                    NavigationRailDestination(icon: const Icon(Icons.library_music_outlined), selectedIcon: const Icon(Icons.library_music), label: Text(context.tr('nav_content'))),
                    NavigationRailDestination(icon: const Icon(Icons.cloud_download_outlined), selectedIcon: const Icon(Icons.cloud_download), label: Text(context.tr('nav_assets'))),
                    if (showWebOps)
                      NavigationRailDestination(icon: const Icon(Icons.hub_outlined), selectedIcon: const Icon(Icons.hub), label: Text(context.tr('nav_community'))),
                    NavigationRailDestination(icon: const Icon(Icons.tune_outlined), selectedIcon: const Icon(Icons.tune), label: Text(context.tr('nav_settings'))),
                    NavigationRailDestination(icon: const Icon(Icons.terminal_outlined), selectedIcon: const Icon(Icons.terminal), label: Text(context.tr('nav_logs'))),
                  ],
                ),
                const VerticalDivider(thickness: 1, width: 1),
                Expanded(child: pages[currentIndex]),
              ],
            )
          : pages[currentIndex],
      bottomNavigationBar: isWide
          ? null
          : NavigationBar(
              selectedIndex: mobileNavIndex,
              onDestinationSelected: (i) => setState(() => _index = i == 4 ? settingsPageIdx : i),
              destinations: [
                NavigationDestination(icon: const Icon(Icons.dashboard_outlined), selectedIcon: const Icon(Icons.dashboard), label: context.tr('nav_overview')),
                NavigationDestination(icon: const Icon(Icons.people_outline), selectedIcon: const Icon(Icons.people), label: context.tr('nav_users')),
                NavigationDestination(icon: const Icon(Icons.library_music_outlined), selectedIcon: const Icon(Icons.library_music), label: context.tr('nav_content')),
                NavigationDestination(icon: const Icon(Icons.cloud_download_outlined), selectedIcon: const Icon(Icons.cloud_download), label: context.tr('nav_assets')),
                NavigationDestination(icon: const Icon(Icons.tune_outlined), selectedIcon: const Icon(Icons.tune), label: context.tr('nav_settings')),
              ],
            ),
    );
  }
}

class _ConnectionSettingsPage extends StatefulWidget {
  final String initialUrl;
  final String initialToken;
  const _ConnectionSettingsPage({
    required this.initialUrl,
    required this.initialToken,
  });

  @override
  State<_ConnectionSettingsPage> createState() => _ConnectionSettingsPageState();
}

class _ConnectionSettingsPageState extends State<_ConnectionSettingsPage> {
  late final TextEditingController _urlCtrl;
  late final TextEditingController _tokCtrl;

  @override
  void initState() {
    super.initState();
    _urlCtrl = TextEditingController(text: widget.initialUrl);
    _tokCtrl = TextEditingController(text: widget.initialToken);
  }

  @override
  void dispose() {
    _urlCtrl.dispose();
    _tokCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: Text(context.tr('nav_conn_settings'))),
      body: ResponsiveBody(
        maxWidth: 520,
        children: [
          ExpressiveHeroCard(
            radius: 28,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                TextField(
                  controller: _urlCtrl,
                  decoration: InputDecoration(labelText: context.tr('nav_server_url')),
                ),
                const SizedBox(height: 12),
                TextField(
                  controller: _tokCtrl,
                  obscureText: true,
                  decoration: InputDecoration(labelText: context.tr('nav_admin_token')),
                ),
                const SizedBox(height: 20),
                FilledButton(
                  onPressed: () {
                    Navigator.of(context).pop((
                      baseUrl: _urlCtrl.text,
                      token: _tokCtrl.text,
                    ));
                  },
                  child: Text(context.tr('common_apply')),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _AdminLoginGate extends StatefulWidget {
  final SodBridge bridge;
  final int? authStatus;
  final String? deniedUsername;
  final Future<void> Function() onAuthenticated;
  final VoidCallback? onOpenPortal;

  const _AdminLoginGate({
    required this.bridge,
    this.authStatus,
    this.deniedUsername,
    required this.onAuthenticated,
    this.onOpenPortal,
  });

  @override
  State<_AdminLoginGate> createState() => _AdminLoginGateState();
}

class _AdminLoginGateState extends State<_AdminLoginGate> {
  final _userCtrl = TextEditingController();
  final _pwCtrl = TextEditingController();
  bool _busy = false;
  String? _error;

  @override
  void dispose() {
    _userCtrl.dispose();
    _pwCtrl.dispose();
    super.dispose();
  }

  Future<void> _submitWebLogin() async {
    final u = _userCtrl.text.trim();
    final p = _pwCtrl.text;
    if (u.isEmpty || p.isEmpty) return;
    final notAdminMsg = context.tr('admin_login_not_admin');
    setState(() {
      _busy = true;
      _error = null;
    });
    final res = await widget.bridge.loginWebAdmin(u, p);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      await widget.onAuthenticated();
    } else if (res['not_admin'] == true) {
      setState(() => _error = notAdminMsg);
    } else {
      setState(() {
        _error = context.trFmt('admin_login_failed', {'err': res['error'] ?? ''});
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    return Center(
      child: SingleChildScrollView(
        child: ResponsiveBody(
          maxWidth: 460,
          padding: const EdgeInsets.all(24),
          child: ExpressiveHeroCard(
            radius: 28,
            color: cs.surfaceContainerLow,
            padding: const EdgeInsets.all(24),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Icon(Icons.admin_panel_settings, color: cs.primary, size: 28),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        context.tr('admin_login_title'),
                        style: Theme.of(context).textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 16),
                if (widget.authStatus == 403) ...[
                  Container(
                    padding: const EdgeInsets.all(12),
                    decoration: BoxDecoration(
                      color: cs.errorContainer,
                      borderRadius: BorderRadius.circular(14),
                    ),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          context.tr('admin_forbidden_title'),
                          style: TextStyle(
                            color: cs.onErrorContainer,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                        const SizedBox(height: 4),
                        Text(
                          context.trFmt('admin_forbidden_desc', {
                            'user': widget.deniedUsername ?? '-',
                          }),
                          style: TextStyle(
                            color: cs.onErrorContainer,
                            fontSize: 13,
                          ),
                        ),
                        const SizedBox(height: 8),
                        Wrap(
                          spacing: 8,
                          children: [
                            OutlinedButton(
                              onPressed: () {
                                widget.bridge.clearAdminAuth();
                                widget.onAuthenticated();
                              },
                              child: Text(context.tr('admin_switch_account')),
                            ),
                            if (widget.onOpenPortal != null)
                              TextButton(
                                onPressed: widget.onOpenPortal,
                                child: Text(context.tr('nav_portal_link')),
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 16),
                ],
                TextField(
                  controller: _userCtrl,
                  decoration: InputDecoration(labelText: context.tr('portal_web_username')),
                ),
                const SizedBox(height: 10),
                TextField(
                  controller: _pwCtrl,
                  obscureText: true,
                  onSubmitted: (_) => _busy ? null : _submitWebLogin(),
                  decoration: InputDecoration(labelText: context.tr('portal_password')),
                ),
                const SizedBox(height: 14),
                FilledButton(
                  onPressed: _busy ? null : _submitWebLogin,
                  child: _busy
                      ? const SizedBox(width: 18, height: 18, child: CircularProgressIndicator(strokeWidth: 2))
                      : Text(context.tr('admin_login_btn')),
                ),
                if (_error != null) ...[
                  const SizedBox(height: 12),
                  Text(
                    _error!,
                    style: TextStyle(color: cs.error, fontSize: 13),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}
