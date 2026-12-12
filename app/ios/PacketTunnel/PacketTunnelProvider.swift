import ActivityKit
import Foundation
import NetworkExtension
import os.log

private func sodPacketOutCallback(_ data: UnsafePointer<UInt8>?, _ len: Int, _ ctx: UnsafeMutableRawPointer?) {
    guard let data = data, let ctx = ctx, len > 0 else { return }
    let provider = Unmanaged<PacketTunnelProvider>.fromOpaque(ctx).takeUnretainedValue()
    let pkt = Data(bytes: data, count: len)
    provider.writePacketToTunnel(pkt)
}

class PacketTunnelProvider: NEPacketTunnelProvider {
    private static let logger = OSLog(subsystem: "host.hoshino.sirius.mobileserver.PacketTunnel", category: "PacketTunnel")
    private var telemetryTimer: DispatchSourceTimer?
    private var lastActivityStateData: Data?
    private var lastActivityPushAt: Date = .distantPast

    override func startTunnel(
        options: [String: NSObject]?,
        completionHandler: @escaping (Error?) -> Void
    ) {
        let dataDir = sharedDataDir()
        os_log("startTunnel split-tunnel TUN dataDir=%{public}@", log: Self.logger, type: .default, dataDir)

        let rcInit = dataDir.withCString { ptr in sod_init(ptr) }
        if rcInit != 0 {
            let errDetail = readRustLastError()
            let msg = "sod_init failed (\(rcInit)): \(errDetail)"
            os_log("%{public}@", log: Self.logger, type: .error, msg)
            recordError(msg)
            completionHandler(NSError(domain: "SodPacketTunnel", code: Int(rcInit), userInfo: [NSLocalizedDescriptionKey: msg]))
            return
        }
        os_log("sod_init ok", log: Self.logger, type: .default)

        let settings = NEPacketTunnelNetworkSettings(tunnelRemoteAddress: "10.8.0.1")
        let ipv4 = NEIPv4Settings(addresses: ["10.8.0.2"], subnetMasks: ["255.255.255.0"])
        ipv4.includedRoutes = [
            NEIPv4Route(destinationAddress: "10.8.0.1", subnetMask: "255.255.255.255"),
            NEIPv4Route(destinationAddress: "198.18.0.0", subnetMask: "255.255.0.0"),
        ]
        settings.ipv4Settings = ipv4

        let dns = NEDNSSettings(servers: ["10.8.0.1"])
        dns.matchDomains = ["wds-stellarium.com"]
        settings.dnsSettings = dns
        settings.mtu = 1500

        setTunnelNetworkSettings(settings) { [weak self] err in
            guard let self = self else { return }
            if let err = err {
                let msg = "setTunnelNetworkSettings: \(err.localizedDescription)"
                os_log("%{public}@", log: Self.logger, type: .error, msg)
                self.recordError(msg)
                completionHandler(err)
                return
            }

            os_log("setTunnelNetworkSettings ok, starting Rust TUN stack", log: Self.logger, type: .default)
            let ctxPtr = Unmanaged.passUnretained(self).toOpaque()
            let rcVpn = sod_vpn_start_callback(sodPacketOutCallback, ctxPtr)
            if rcVpn != 0 {
                let errDetail = self.readRustLastError()
                let msg = "sod_vpn_start_callback failed (\(rcVpn)): \(errDetail)"
                os_log("%{public}@", log: Self.logger, type: .error, msg)
                self.recordError(msg)
                _ = sod_stop_server()
                completionHandler(NSError(domain: "SodPacketTunnel", code: Int(rcVpn), userInfo: [NSLocalizedDescriptionKey: msg]))
                return
            }

            os_log("PacketTunnel connected (split-tunnel TUN 10.8.0.1 + 198.18.0.0/16)", log: Self.logger, type: .default)
            self.recordError("")
            self.readLoop()
            self.startTelemetryTimer()
            completionHandler(nil)
        }
    }

    func writePacketToTunnel(_ data: Data) {
        packetFlow.writePackets([data], withProtocols: [NSNumber(value: AF_INET)])
    }

    private func readLoop() {
        packetFlow.readPackets { [weak self] packets, _ in
            guard let self = self else { return }
            for pkt in packets {
                pkt.withUnsafeBytes { rawBuf in
                    if let base = rawBuf.bindMemory(to: UInt8.self).baseAddress {
                        _ = sod_vpn_push_packet(base, rawBuf.count)
                    }
                }
            }
            self.readLoop()
        }
    }

    override func stopTunnel(
        with reason: NEProviderStopReason,
        completionHandler: @escaping () -> Void
    ) {
        telemetryTimer?.cancel()
        telemetryTimer = nil
        _ = sod_vpn_stop()
        _ = sod_stop_server()
        completionHandler()
    }

    private func startTelemetryTimer() {
        let timer = DispatchSource.makeTimerSource(queue: DispatchQueue.global(qos: .utility))
        timer.schedule(deadline: .now() + 1.0, repeating: 1.5)
        timer.setEventHandler { [weak self] in
            self?.pushLiveActivityFromTelemetry()
        }
        timer.resume()
        telemetryTimer = timer
    }

    private func pushLiveActivityFromTelemetry() {
        guard #available(iOS 16.2, *),
              let cstr = sod_get_status_json()
        else { return }
        defer { sod_free_string(cstr) }

        let jsonStr = String(cString: cstr)
        guard let data = jsonStr.data(using: .utf8),
              let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              (root["live_notifications_enabled"] as? Bool ?? true) == true
        else { return }

        let tel = (root["telemetry"] as? [String: Any]) ?? [:]
        let lanIp = (tel["lan_ip"] as? String) ?? ""
        let lanPort = (tel["lan_dns_port"] as? Int) ?? 0
        let state = SodActivityAttributes.ContentState(
            vpnRunning: (root["vpn_running"] as? Bool) ?? true,
            serverRunning: (root["server_running"] as? Bool) ?? true,
            lanEnabled: (tel["lan_dns_running"] as? Bool) ?? false,
            lanAddress: lanIp.isEmpty ? "" : "\(lanIp):\(lanPort)",
            currentAsset: (tel["current_asset"] as? String) ?? "",
            progress: (tel["current_asset_progress"] as? Double) ?? 0.0,
            sourceKind: (tel["current_source_kind"] as? String) ?? "",
            bytesPerSec: (tel["bytes_per_sec"] as? Int64) ?? 0,
            apiRequests: (tel["api_requests"] as? Int64) ?? 0,
            dnsIntercepted: (tel["dns_intercepted"] as? Int64) ?? 0,
            cacheHits: (tel["cache_hits"] as? Int64) ?? 0
        )
        let encoded = try? JSONEncoder().encode(state)
        let now = Date()
        if encoded == lastActivityStateData && now.timeIntervalSince(lastActivityPushAt) < 15.0 {
            return
        }
        lastActivityStateData = encoded
        lastActivityPushAt = now
        Task {
            for act in Activity<SodActivityAttributes>.activities {
                await act.update(ActivityContent(state: state, staleDate: Date().addingTimeInterval(30)))
            }
        }
    }

    private func readRustLastError() -> String {
        guard let cstr = sod_last_error() else { return "" }
        let s = String(cString: cstr)
        sod_free_string(cstr)
        return s
    }

    private func recordError(_ msg: String) {
        let url = URL(fileURLWithPath: sharedDataDir()).appendingPathComponent("vpn_last_error.txt")
        try? msg.write(to: url, atomically: true, encoding: .utf8)
    }

    private func sharedDataDir() -> String {
        let fm = FileManager.default
        if let container = fm.containerURL(forSecurityApplicationGroupIdentifier: "group.host.hoshino.sirius.mobileserver") {
            let dir = container.appendingPathComponent("sod_data", isDirectory: true)
            try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
            return dir.path
        }

        let candidates: [Bundle?] = [
            Bundle.main,
            Bundle(url: Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent()),
        ]
        for b in candidates.compactMap({ $0 }) {
            guard let url = b.url(forResource: "embedded", withExtension: "mobileprovision"),
                  let data = try? Data(contentsOf: url),
                  let start = data.range(of: Data("<plist".utf8)),
                  let end = data.range(of: Data("</plist>".utf8), in: start.lowerBound..<data.endIndex),
                  let root = try? PropertyListSerialization.propertyList(
                      from: data[start.lowerBound..<end.upperBound],
                      options: [],
                      format: nil
                  ) as? [String: Any],
                  let ent = root["Entitlements"] as? [String: Any],
                  let groups = ent["com.apple.security.application-groups"] as? [String] else {
                continue
            }
            for group in groups.sorted() {
                if let container = fm.containerURL(forSecurityApplicationGroupIdentifier: group) {
                    let dir = container.appendingPathComponent("sod_data", isDirectory: true)
                    try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
                    return dir.path
                }
            }
        }

        let dir = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("sod_data", isDirectory: true)
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.path
    }
}
