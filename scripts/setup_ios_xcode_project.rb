#!/usr/bin/env ruby
# Idempotently configure Runner, PacketTunnel, and SodLiveActivityWidget targets in Runner.xcodeproj.
require 'xcodeproj'

PROJ_PATH = File.expand_path('../app/ios/Runner.xcodeproj', __dir__)
proj = Xcodeproj::Project.open(PROJ_PATH)

def ensure_group(parent, name, path = nil)
  existing = parent.groups.find { |g| g.name == name || g.path == path || g.path == name }
  return existing if existing
  g = parent.new_group(name, path)
  g
end

def ensure_file_ref(group, file_path, last_known_file_type: nil)
  existing = group.files.find { |f| f.path == file_path || f.name == File.basename(file_path) }
  return existing if existing
  ref = group.new_file(file_path)
  ref.last_known_file_type = last_known_file_type if last_known_file_type
  ref
end

def ensure_source(target, file_ref)
  return if target.source_build_phase.files_references.include?(file_ref)
  target.source_build_phase.add_file_reference(file_ref)
end

def ensure_framework_link(proj, frameworks_group, target, path_or_name, sdk_system: false)
  ref = if sdk_system
          frameworks_group.files.find { |f| f.path == path_or_name } ||
            frameworks_group.new_file(path_or_name, :sdk_root)
        else
          frameworks_group.files.find { |f| f.path == path_or_name || File.basename(f.path.to_s) == File.basename(path_or_name) } ||
            frameworks_group.new_file(path_or_name)
        end
  unless target.frameworks_build_phase.files_references.include?(ref)
    target.frameworks_build_phase.add_file_reference(ref)
  end
  ref
end

def remove_from_embed_frameworks(target, file_ref)
  embed = target.copy_files_build_phases.find { |p| p.name == 'Embed Frameworks' }
  return unless embed
  embed.files.select { |bf| bf.file_ref == file_ref }.each(&:remove_from_project)
end

root_group = proj.main_group
runner_group = ensure_group(root_group, 'Runner', 'Runner')
shared_group = ensure_group(root_group, 'Shared', 'Shared')
tunnel_group = ensure_group(root_group, 'PacketTunnel', 'PacketTunnel')
widget_group = ensure_group(root_group, 'SodLiveActivityWidget', 'SodLiveActivityWidget')
frameworks_group = ensure_group(root_group, 'Frameworks')

runner_target = proj.targets.find { |t| t.name == 'Runner' } or raise 'Runner target missing'

# File references
vpn_mgr_ref = ensure_file_ref(runner_group, 'SodVpnManager.swift')
la_mgr_ref = ensure_file_ref(runner_group, 'SodLiveActivityManager.swift')
runner_ent_ref = ensure_file_ref(runner_group, 'Runner.entitlements')
_runner_hdr_ref = ensure_file_ref(runner_group, 'sod_core.h')

shared_attr_ref = ensure_file_ref(shared_group, 'SodActivityAttributes.swift')

tunnel_src_ref = ensure_file_ref(tunnel_group, 'PacketTunnelProvider.swift')
_tunnel_plist_ref = ensure_file_ref(tunnel_group, 'Info.plist')
_tunnel_ent_ref = ensure_file_ref(tunnel_group, 'PacketTunnel.entitlements')
_tunnel_bridge_ref = ensure_file_ref(tunnel_group, 'SodCore-Bridging-Header.h')

widget_src_ref = ensure_file_ref(widget_group, 'SodLiveActivityWidget.swift')
_widget_plist_ref = ensure_file_ref(widget_group, 'Info.plist')

xcfw_ref = ensure_framework_link(proj, frameworks_group, runner_target, 'Frameworks/SodCore.xcframework')
remove_from_embed_frameworks(runner_target, xcfw_ref)

# Runner sources & system frameworks
ensure_source(runner_target, vpn_mgr_ref)
ensure_source(runner_target, la_mgr_ref)
ensure_source(runner_target, shared_attr_ref)

%w[
  System/Library/Frameworks/NetworkExtension.framework
  System/Library/Frameworks/Security.framework
  System/Library/Frameworks/SystemConfiguration.framework
  usr/lib/libresolv.tbd
  usr/lib/libz.tbd
  usr/lib/libiconv.tbd
].each do |fw|
  ensure_framework_link(proj, frameworks_group, runner_target, fw, sdk_system: true)
end

runner_target.build_configurations.each do |cfg|
  bs = cfg.build_settings
  bs['IPHONEOS_DEPLOYMENT_TARGET'] = '16.2'
  bs['CODE_SIGN_ENTITLEMENTS'] = 'Runner/Runner.entitlements'
  bs['FRAMEWORK_SEARCH_PATHS'] = ['$(inherited)', '$(PROJECT_DIR)/Frameworks']
  bs['ALWAYS_EMBED_SWIFT_STANDARD_LIBRARIES'] = 'YES'
end

# Create or reuse PacketTunnel target
tunnel_target = proj.targets.find { |t| t.name == 'PacketTunnel' } ||
                proj.new_target(:app_extension, 'PacketTunnel', :ios, '16.2')
ensure_source(tunnel_target, tunnel_src_ref)
ensure_source(tunnel_target, shared_attr_ref)
ensure_framework_link(proj, frameworks_group, tunnel_target, 'Frameworks/SodCore.xcframework')
%w[
  System/Library/Frameworks/NetworkExtension.framework
  System/Library/Frameworks/Security.framework
  System/Library/Frameworks/SystemConfiguration.framework
  System/Library/Frameworks/ActivityKit.framework
  usr/lib/libresolv.tbd
  usr/lib/libz.tbd
  usr/lib/libiconv.tbd
].each do |fw|
  ensure_framework_link(proj, frameworks_group, tunnel_target, fw, sdk_system: true)
end

tunnel_target.build_configurations.each do |cfg|
  bs = cfg.build_settings
  bs['PRODUCT_BUNDLE_IDENTIFIER'] = 'host.hoshino.sirius.mobileserver.PacketTunnel'
  bs['PRODUCT_NAME'] = '$(TARGET_NAME)'
  bs['INFOPLIST_FILE'] = 'PacketTunnel/Info.plist'
  bs['CODE_SIGN_ENTITLEMENTS'] = 'PacketTunnel/PacketTunnel.entitlements'
  bs['SWIFT_OBJC_BRIDGING_HEADER'] = 'PacketTunnel/SodCore-Bridging-Header.h'
  bs['SWIFT_VERSION'] = '5.0'
  bs['IPHONEOS_DEPLOYMENT_TARGET'] = '16.2'
  bs['TARGETED_DEVICE_FAMILY'] = '1,2'
  bs['SKIP_INSTALL'] = 'YES'
  bs['APPLICATION_EXTENSION_API_ONLY'] = 'YES'
  bs['FLUTTER_BUILD_NAME'] = '1.0.0'
  bs['FLUTTER_BUILD_NUMBER'] = '1'
  bs['MARKETING_VERSION'] = '1.0.0'
  bs['CURRENT_PROJECT_VERSION'] = '1'
  bs['ENABLE_BITCODE'] = 'NO'
  bs['FRAMEWORK_SEARCH_PATHS'] = ['$(inherited)', '$(PROJECT_DIR)/Frameworks']
  bs['LD_RUNPATH_SEARCH_PATHS'] = ['$(inherited)', '@executable_path/Frameworks', '@executable_path/../../Frameworks']
  bs['CLANG_ENABLE_MODULES'] = 'YES'
  if cfg.name == 'Debug'
    bs['SWIFT_OPTIMIZATION_LEVEL'] = '-Onone'
    bs['SWIFT_ACTIVE_COMPILATION_CONDITIONS'] = 'DEBUG'
  else
    bs['SWIFT_OPTIMIZATION_LEVEL'] = '-O'
    bs['SWIFT_COMPILATION_MODE'] = 'wholemodule'
  end
end

# Create or reuse SodLiveActivityWidget target
widget_target = proj.targets.find { |t| t.name == 'SodLiveActivityWidget' } ||
                proj.new_target(:app_extension, 'SodLiveActivityWidget', :ios, '16.2')
ensure_source(widget_target, widget_src_ref)
ensure_source(widget_target, shared_attr_ref)
%w[
  System/Library/Frameworks/WidgetKit.framework
  System/Library/Frameworks/SwiftUI.framework
  System/Library/Frameworks/ActivityKit.framework
].each do |fw|
  ensure_framework_link(proj, frameworks_group, widget_target, fw, sdk_system: true)
end

widget_target.build_configurations.each do |cfg|
  bs = cfg.build_settings
  bs['PRODUCT_BUNDLE_IDENTIFIER'] = 'host.hoshino.sirius.mobileserver.LiveActivityWidget'
  bs['PRODUCT_NAME'] = '$(TARGET_NAME)'
  bs['INFOPLIST_FILE'] = 'SodLiveActivityWidget/Info.plist'
  bs['SWIFT_VERSION'] = '5.0'
  bs['IPHONEOS_DEPLOYMENT_TARGET'] = '16.2'
  bs['TARGETED_DEVICE_FAMILY'] = '1,2'
  bs['SKIP_INSTALL'] = 'YES'
  bs['APPLICATION_EXTENSION_API_ONLY'] = 'YES'
  bs['FLUTTER_BUILD_NAME'] = '1.0.0'
  bs['FLUTTER_BUILD_NUMBER'] = '1'
  bs['MARKETING_VERSION'] = '1.0.0'
  bs['CURRENT_PROJECT_VERSION'] = '1'
  bs['ENABLE_BITCODE'] = 'NO'
  bs['LD_RUNPATH_SEARCH_PATHS'] = ['$(inherited)', '@executable_path/Frameworks', '@executable_path/../../Frameworks']
  bs['CLANG_ENABLE_MODULES'] = 'YES'
  if cfg.name == 'Debug'
    bs['SWIFT_OPTIMIZATION_LEVEL'] = '-Onone'
    bs['SWIFT_ACTIVE_COMPILATION_CONDITIONS'] = 'DEBUG'
  else
    bs['SWIFT_OPTIMIZATION_LEVEL'] = '-O'
    bs['SWIFT_COMPILATION_MODE'] = 'wholemodule'
  end
end

# Dependencies & Embed Foundation Extensions (PlugIns) on Runner
[tunnel_target, widget_target].each do |ext|
  unless runner_target.dependencies.any? { |d| d.target == ext }
    runner_target.add_dependency(ext)
  end
end

embed_ext_phase = runner_target.copy_files_build_phases.find { |p| p.name == 'Embed Foundation Extensions' } ||
                  runner_target.new_copy_files_build_phase('Embed Foundation Extensions')
embed_ext_phase.dst_subfolder_spec = '13' # PlugIns
embed_ext_phase.dst_path = ''

[tunnel_target.product_reference, widget_target.product_reference].each do |prod_ref|
  next if embed_ext_phase.files_references.include?(prod_ref)
  bf = embed_ext_phase.add_file_reference(prod_ref)
  bf.settings = { 'ATTRIBUTES' => ['RemoveHeadersOnCopy'] }
end

# Place Embed Foundation Extensions BEFORE Thin Binary to avoid Xcode dependency cycle
thin_idx = runner_target.build_phases.index { |p| p.display_name == 'Thin Binary' }
ext_idx = runner_target.build_phases.index(embed_ext_phase)
if thin_idx && ext_idx && ext_idx > thin_idx
  runner_target.build_phases.delete_at(ext_idx)
  runner_target.build_phases.insert(thin_idx, embed_ext_phase)
end

proj.save
puts "Configured Runner.xcodeproj with PacketTunnel & SodLiveActivityWidget successfully."
