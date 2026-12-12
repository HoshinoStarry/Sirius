import ActivityKit
import Foundation

@available(iOS 16.2, *)
final class SodLiveActivityManager {
    static let shared = SodLiveActivityManager()
    private var currentActivity: Activity<SodActivityAttributes>?
    private var lastState: SodActivityAttributes.ContentState?
    private var lastPushAt: Date = .distantPast

    private init() {}

    func update(args: [String: Any]) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }

        let state = SodActivityAttributes.ContentState(
            vpnRunning: args["vpnRunning"] as? Bool ?? false,
            serverRunning: args["serverRunning"] as? Bool ?? false,
            lanEnabled: args["lanEnabled"] as? Bool ?? false,
            lanAddress: args["lanAddress"] as? String ?? "",
            currentAsset: args["currentAsset"] as? String ?? "",
            progress: (args["progress"] as? NSNumber)?.doubleValue ?? 0.0,
            sourceKind: args["sourceKind"] as? String ?? "",
            bytesPerSec: (args["bytesPerSec"] as? NSNumber)?.int64Value ?? 0,
            apiRequests: (args["apiRequests"] as? NSNumber)?.int64Value ?? 0,
            dnsIntercepted: (args["dnsIntercepted"] as? NSNumber)?.int64Value ?? 0,
            cacheHits: (args["cacheHits"] as? NSNumber)?.int64Value ?? 0
        )

        if !state.vpnRunning && !state.serverRunning {
            endAll()
            return
        }

        let now = Date()
        if state == lastState && now.timeIntervalSince(lastPushAt) < 15.0 {
            return
        }
        lastState = state
        lastPushAt = now

        Task {
            if let act = currentActivity ?? Activity<SodActivityAttributes>.activities.first {
                currentActivity = act
                await act.update(ActivityContent(state: state, staleDate: Date().addingTimeInterval(30)))
            } else {
                let attrs = SodActivityAttributes(title: "Sirius")
                do {
                    currentActivity = try Activity<SodActivityAttributes>.request(
                        attributes: attrs,
                        content: ActivityContent(state: state, staleDate: Date().addingTimeInterval(30)),
                        pushType: nil
                    )
                } catch {
                    NSLog("Live Activity start failed: \(error)")
                }
            }
        }
    }

    func endAll() {
        lastState = nil
        lastPushAt = .distantPast
        Task {
            for act in Activity<SodActivityAttributes>.activities {
                await act.end(nil, dismissalPolicy: .immediate)
            }
            currentActivity = nil
        }
    }
}
