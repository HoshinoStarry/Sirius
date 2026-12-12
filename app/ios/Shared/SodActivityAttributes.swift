import ActivityKit
import Foundation

@available(iOS 16.2, *)
public struct SodActivityAttributes: ActivityAttributes {
    public struct ContentState: Codable, Hashable {
        public var vpnRunning: Bool
        public var serverRunning: Bool
        public var lanEnabled: Bool
        public var lanAddress: String
        public var currentAsset: String
        public var progress: Double
        public var sourceKind: String
        public var bytesPerSec: Int64
        public var apiRequests: Int64
        public var dnsIntercepted: Int64
        public var cacheHits: Int64

        public init(
            vpnRunning: Bool,
            serverRunning: Bool,
            lanEnabled: Bool,
            lanAddress: String,
            currentAsset: String,
            progress: Double,
            sourceKind: String,
            bytesPerSec: Int64,
            apiRequests: Int64,
            dnsIntercepted: Int64,
            cacheHits: Int64
        ) {
            self.vpnRunning = vpnRunning
            self.serverRunning = serverRunning
            self.lanEnabled = lanEnabled
            self.lanAddress = lanAddress
            self.currentAsset = currentAsset
            self.progress = progress
            self.sourceKind = sourceKind
            self.bytesPerSec = bytesPerSec
            self.apiRequests = apiRequests
            self.dnsIntercepted = dnsIntercepted
            self.cacheHits = cacheHits
        }
    }

    public var title: String

    public init(title: String = "Sirius") {
        self.title = title
    }
}
