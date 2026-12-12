import 'package:flutter/material.dart';
import '../l10n/app_l10n.dart';
import '../services/player_api.dart';
import '../ui/app_widgets.dart';

class PortalShopScreen extends StatefulWidget {
  final PlayerApi api;
  final VoidCallback? onOpenLogin;
  const PortalShopScreen({super.key, required this.api, this.onOpenLogin});

  @override
  State<PortalShopScreen> createState() => _PortalShopScreenState();
}

class _PortalShopScreenState extends State<PortalShopScreen> {
  final _cdkeyCtrl = TextEditingController();
  List<Map<String, dynamic>> _offers = [];
  bool _loading = false;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    widget.api.addListener(_onApiChanged);
    _load();
  }

  @override
  void dispose() {
    widget.api.removeListener(_onApiChanged);
    _cdkeyCtrl.dispose();
    super.dispose();
  }

  void _onApiChanged() {
    if (mounted) _load();
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  Future<void> _load() async {
    if (!widget.api.isLoggedIn || widget.api.activeGameUserId == null) {
      if (mounted) setState(() => _offers = []);
      return;
    }
    setState(() => _loading = true);
    final res = await widget.api.fetchWebShopOffers();
    if (!mounted) return;
    setState(() {
      _offers = (res['offers'] as List<dynamic>? ?? []).cast<Map<String, dynamic>>();
      _loading = false;
    });
  }

  Future<void> _redeem() async {
    final code = _cdkeyCtrl.text.trim();
    if (code.isEmpty) return;
    setState(() => _busy = true);
    final res = await widget.api.redeemCdkey(code);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      _cdkeyCtrl.clear();
      _snack(context.trFmt('portal_cdkey_ok', {'title': res['title'] ?? code}));
    } else {
      _snack((res['error'] ?? context.tr('portal_cdkey_fail')).toString());
    }
  }

  Future<void> _claimOffer(int id, String title) async {
    setState(() => _busy = true);
    final res = await widget.api.claimWebShopOffer(id);
    if (!mounted) return;
    setState(() => _busy = false);
    if (res['ok'] == true) {
      _snack(context.trFmt('portal_claimed_ok', {'title': title}));
      await _load();
    } else {
      _snack((res['error'] ?? context.tr('portal_claim_fail')).toString());
    }
  }

  @override
  Widget build(BuildContext context) {
    final cs = Theme.of(context).colorScheme;
    if (!widget.api.isLoggedIn || widget.api.activeGameUserId == null) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 420),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                EmptyStateBox(
                  message: context.tr('portal_need_login_shop'),
                  icon: Icons.storefront_outlined,
                ),
                if (widget.onOpenLogin != null) ...[
                  const SizedBox(height: 16),
                  FilledButton.tonalIcon(
                    onPressed: widget.onOpenLogin,
                    icon: const Icon(Icons.login_rounded, size: 18),
                    label: Text(context.tr('portal_login_btn')),
                  ),
                ],
              ],
            ),
          ),
        ),
      );
    }

    return RefreshIndicator(
      onRefresh: _load,
      child: ResponsiveBody(
        children: [
          ExpressiveHeroCard(
            color: cs.primaryContainer.withValues(alpha: 0.35),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(Icons.redeem, size: 20, color: cs.onPrimaryContainer),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        context.tr('portal_cdkey_title'),
                        style: Theme.of(context).textTheme.titleMedium?.copyWith(
                              fontWeight: FontWeight.w700,
                              color: cs.onPrimaryContainer,
                            ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                LayoutBuilder(
                  builder: (context, constraints) {
                    final field = TextField(
                      controller: _cdkeyCtrl,
                      decoration: InputDecoration(hintText: context.tr('portal_cdkey_hint')),
                      onSubmitted: (_) => _redeem(),
                    );
                    final button = FilledButton.icon(
                      onPressed: _busy ? null : _redeem,
                      icon: const Icon(Icons.redeem, size: 18),
                      label: Text(context.tr('portal_cdkey_btn')),
                    );
                    if (constraints.maxWidth < 440) {
                      return Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          field,
                          const SizedBox(height: 10),
                          button,
                        ],
                      );
                    }
                    return Row(
                      children: [
                        Expanded(child: field),
                        const SizedBox(width: 10),
                        button,
                      ],
                    );
                  },
                ),
              ],
            ),
          ),
          const SizedBox(height: 18),
          SectionHeader(
            title: context.tr('portal_webshop_title'),
            badge: _offers.isNotEmpty ? '${_offers.length}' : null,
          ),
          const SizedBox(height: 10),
          if (_loading)
            const Center(child: Padding(padding: EdgeInsets.all(24), child: CircularProgressIndicator()))
          else if (_offers.isEmpty)
            EmptyStateBox(
              message: context.tr('portal_webshop_empty'),
              icon: Icons.shopping_bag_outlined,
            )
          else
            ExpressiveListGroup(
              children: _offers.map((o) {
                final id = (o['id'] as num?)?.toInt() ?? 0;
                final title = (o['title'] ?? 'Offer #$id').toString();
                final desc = (o['description'] ?? '').toString();
                final claimed = (o['claimed_count'] as num?)?.toInt() ?? 0;
                final maxClaims = (o['max_claims'] as num?)?.toInt() ?? 1;
                final canClaim = o['can_claim'] != false && claimed < maxClaims;
                return Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
                  child: LayoutBuilder(
                    builder: (context, constraints) {
                      final isNarrow = constraints.maxWidth < 480;
                      final claimBtn = FilledButton(
                        onPressed: (_busy || !canClaim) ? null : () => _claimOffer(id, title),
                        child: Text(canClaim ? context.tr('portal_claim') : context.tr('portal_claimed_done')),
                      );
                      final infoCol = Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Row(
                            children: [
                              Expanded(
                                child: Text(
                                  title,
                                  style: Theme.of(context).textTheme.titleSmall?.copyWith(fontWeight: FontWeight.w700),
                                ),
                              ),
                              const SizedBox(width: 8),
                              InlineBadge(
                                label: '$claimed / $maxClaims',
                                backgroundColor: canClaim ? cs.secondaryContainer : cs.surfaceContainerHigh,
                                foregroundColor: canClaim ? cs.onSecondaryContainer : cs.onSurfaceVariant,
                              ),
                            ],
                          ),
                          if (desc.isNotEmpty) ...[
                            const SizedBox(height: 4),
                            Text(
                              desc,
                              style: Theme.of(context).textTheme.bodySmall?.copyWith(color: cs.onSurfaceVariant),
                            ),
                          ],
                        ],
                      );
                      if (isNarrow) {
                        return Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            infoCol,
                            const SizedBox(height: 10),
                            Align(
                              alignment: Alignment.centerRight,
                              child: claimBtn,
                            ),
                          ],
                        );
                      }
                      return Row(
                        children: [
                          Expanded(child: infoCol),
                          const SizedBox(width: 14),
                          claimBtn,
                        ],
                      );
                    },
                  ),
                );
              }).toList(),
            ),
        ],
      ),
    );
  }
}
