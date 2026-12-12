import Foundation
import NetworkExtension
import os.log

final class SodVpnManager {
    static let shared = SodVpnManager()
    private static let logger = OSLog(subsystem: "host.hoshino.sirius.mobileserver", category: "VPNManager")

    static var tunnelBundleId: String {
        let base = Bundle.main.bundleIdentifier ?? "host.hoshino.sirius.mobileserver"
        return "\(base).PacketTunnel"
    }

    private init() {}

    static func resolveSharedDataDir() -> String {
        let fm = FileManager.default
        if let container = fm.containerURL(forSecurityApplicationGroupIdentifier: "group.host.hoshino.sirius.mobileserver") {
            let dir = container.appendingPathComponent("sod_data", isDirectory: true)
            try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
            return dir.path
        }

        // Detect re-signed App Group IDs dynamically from embedded.mobileprovision (e.g. ZXSign / AltStore / SideStore)
        for group in provisionAppGroups() {
            if let container = fm.containerURL(forSecurityApplicationGroupIdentifier: group) {
                let dir = container.appendingPathComponent("sod_data", isDirectory: true)
                try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
                os_log("Resolved dynamic AppGroup %{public}@", log: logger, type: .info, group)
                return dir.path
            }
        }

        let docs = fm.urls(for: .documentDirectory, in: .userDomainMask).first!
        let dir = docs.appendingPathComponent("sod_data", isDirectory: true)
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.path
    }

    private static func provisionAppGroups() -> [String] {
        let candidates: [Bundle?] = [
            Bundle.main,
            Bundle(url: Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent()),
        ]
        for b in candidates.compactMap({ $0 }) {
            guard let url = b.url(forResource: "embedded", withExtension: "mobileprovision"),
                  let data = try? Data(contentsOf: url),
                  let start = data.range(of: Data("<plist".utf8)),
                  let end = data.range(of: Data("</plist>".utf8), in: start.lowerBound..<data.endIndex) else {
                continue
            }
            let plistData = data[start.lowerBound..<end.upperBound]
            guard let root = try? PropertyListSerialization.propertyList(from: plistData, options: [], format: nil) as? [String: Any],
                  let ent = root["Entitlements"] as? [String: Any],
                  let groups = ent["com.apple.security.application-groups"] as? [String],
                  !groups.isEmpty else {
                continue
            }
            return groups.sorted()
        }
        return []
    }

    static func sharedDataDir() -> String {
        resolveSharedDataDir()
    }

    func recordError(_ msg: String) {
        let url = URL(fileURLWithPath: Self.sharedDataDir()).appendingPathComponent("vpn_last_error.txt")
        try? msg.write(to: url, atomically: true, encoding: .utf8)
    }

    func lastError() -> String {
        let url = URL(fileURLWithPath: Self.sharedDataDir()).appendingPathComponent("vpn_last_error.txt")
        return (try? String(contentsOf: url, encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    }

    func startVpn(completion: @escaping (Bool) -> Void) {
        recordError("")
        NETunnelProviderManager.loadAllFromPreferences { managers, error in
            if let error = error {
                let msg = "loadAllFromPreferences: \(error.localizedDescription)"
                os_log("%{public}@", log: Self.logger, type: .error, msg)
                self.recordError(msg)
                completion(false)
                return
            }

            let manager = managers?.first(where: {
                ($0.protocolConfiguration as? NETunnelProviderProtocol)?.providerBundleIdentifier == Self.tunnelBundleId
            }) ?? NETunnelProviderManager()

            let proto = (manager.protocolConfiguration as? NETunnelProviderProtocol) ?? NETunnelProviderProtocol()
            proto.providerBundleIdentifier = Self.tunnelBundleId
            proto.serverAddress = "10.8.0.1"
            manager.protocolConfiguration = proto
            manager.localizedDescription = "Sirius Local VPN"
            manager.isEnabled = true

            manager.saveToPreferences { saveErr in
                if let saveErr = saveErr {
                    let msg = "saveToPreferences: \(saveErr.localizedDescription)"
                    os_log("%{public}@", log: Self.logger, type: .error, msg)
                    self.recordError(msg)
                    completion(false)
                    return
                }
                manager.loadFromPreferences { loadErr in
                    if let loadErr = loadErr {
                        let msg = "loadFromPreferences: \(loadErr.localizedDescription)"
                        os_log("%{public}@", log: Self.logger, type: .error, msg)
                        self.recordError(msg)
                        completion(false)
                        return
                    }
                    do {
                        try (manager.connection as? NETunnelProviderSession)?.startTunnel()
                        os_log("startTunnel requested for %{public}@", log: Self.logger, type: .default, Self.tunnelBundleId)
                        completion(true)
                    } catch {
                        let msg = "startTunnel: \(error.localizedDescription)"
                        os_log("%{public}@", log: Self.logger, type: .error, msg)
                        self.recordError(msg)
                        completion(false)
                    }
                }
            }
        }
    }

    func stopVpn(completion: @escaping (Bool) -> Void) {
        NETunnelProviderManager.loadAllFromPreferences { managers, _ in
            managers?.forEach { $0.connection.stopVPNTunnel() }
            completion(true)
        }
    }

    func isVpnRunning(completion: @escaping (Bool) -> Void) {
        NETunnelProviderManager.loadAllFromPreferences { managers, _ in
            let active = managers?.contains(where: {
                $0.connection.status == .connected || $0.connection.status == .connecting
            }) ?? false
            completion(active)
        }
    }
}
