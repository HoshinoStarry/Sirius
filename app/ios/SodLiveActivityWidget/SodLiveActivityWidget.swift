import ActivityKit
import SwiftUI
import WidgetKit

@available(iOS 16.2, *)
struct SodLiveActivityWidget: Widget {
    private let accentIndigo = Color(red: 0.45, green: 0.44, blue: 0.98)
    private let accentGreen = Color(red: 0.24, green: 0.84, blue: 0.56)

    var body: some WidgetConfiguration {
        ActivityConfiguration(for: SodActivityAttributes.self) { context in
            let s = context.state
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Circle()
                        .fill(statusColor(s))
                        .frame(width: 7, height: 7)
                    Text(context.attributes.title)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.white)
                    if s.lanEnabled && !s.lanAddress.isEmpty {
                        Text("LAN \(s.lanAddress)")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(.white.opacity(0.55))
                            .lineLimit(1)
                    }
                    Spacer()
                    Text(isStreaming(s) ? "\(progressPercent(s))% · \(formatSpeed(s.bytesPerSec))" : compactLabel(s))
                        .font(.caption.monospacedDigit().weight(.semibold))
                        .foregroundStyle(isStreaming(s) ? accentIndigo : statusColor(s))
                }

                if isStreaming(s) {
                    Text(shortAssetName(s.currentAsset))
                        .font(.caption)
                        .foregroundStyle(.white.opacity(0.82))
                        .lineLimit(1)
                    thinProgressBar(progress: clampedProgress(s))
                } else {
                    HStack(spacing: 14) {
                        statItem("API", formatCount(s.apiRequests))
                        statItem("DNS", formatCount(s.dnsIntercepted))
                        statItem("命中", formatCount(s.cacheHits))
                        Spacer()
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .activityBackgroundTint(.black.opacity(0.78))
            .activitySystemActionForegroundColor(.white)
        } dynamicIsland: { context in
            let s = context.state
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(statusColor(s))
                            .frame(width: 7, height: 7)
                        Text(context.attributes.title)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(.white)
                    }
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Text(isStreaming(s) ? "\(progressPercent(s))%" : compactLabel(s))
                        .font(.subheadline.monospacedDigit().weight(.semibold))
                        .foregroundStyle(isStreaming(s) ? accentIndigo : statusColor(s))
                }
                DynamicIslandExpandedRegion(.bottom) {
                    if isStreaming(s) {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack(spacing: 8) {
                                Text(shortAssetName(s.currentAsset))
                                    .font(.caption2)
                                    .foregroundStyle(.white.opacity(0.85))
                                    .lineLimit(1)
                                Spacer()
                                Text(formatSpeed(s.bytesPerSec))
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(.white.opacity(0.65))
                            }
                            thinProgressBar(progress: clampedProgress(s))
                        }
                        .padding(.top, 2)
                    } else {
                        HStack(spacing: 12) {
                            statItem("API", formatCount(s.apiRequests))
                            statItem("DNS", formatCount(s.dnsIntercepted))
                            statItem("命中", formatCount(s.cacheHits))
                            Spacer()
                            if s.lanEnabled && !s.lanAddress.isEmpty {
                                Text(s.lanAddress)
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(.white.opacity(0.6))
                            }
                        }
                        .padding(.top, 2)
                    }
                }
            } compactLeading: {
                if isStreaming(s) {
                    miniProgressRing(progress: clampedProgress(s))
                } else {
                    Image(systemName: s.vpnRunning ? "shield.lefthalf.filled" : "bolt.fill")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(statusColor(s))
                }
            } compactTrailing: {
                Text(isStreaming(s) ? "\(progressPercent(s))%" : compactLabel(s))
                    .font(.caption2.monospacedDigit().weight(.semibold))
                    .foregroundStyle(isStreaming(s) ? accentIndigo : .white)
            } minimal: {
                if isStreaming(s) {
                    miniProgressRing(progress: clampedProgress(s))
                } else {
                    Image(systemName: s.vpnRunning ? "shield.lefthalf.filled" : "bolt.fill")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(statusColor(s))
                }
            }
        }
    }

    @ViewBuilder
    private func statItem(_ label: String, _ value: String) -> some View {
        HStack(spacing: 4) {
            Text(label)
                .font(.caption2)
                .foregroundStyle(.white.opacity(0.5))
            Text(value)
                .font(.caption.monospacedDigit().weight(.semibold))
                .foregroundStyle(.white.opacity(0.92))
        }
    }

    @ViewBuilder
    private func thinProgressBar(progress: Double) -> some View {
        GeometryReader { geo in
            let w = max(0.0, min(1.0, progress)) * geo.size.width
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(Color.white.opacity(0.16))
                Capsule()
                    .fill(accentIndigo)
                    .frame(width: max(3, w))
            }
        }
        .frame(height: 3)
    }

    @ViewBuilder
    private func miniProgressRing(progress: Double) -> some View {
        ZStack {
            Circle()
                .stroke(Color.white.opacity(0.22), lineWidth: 2)
            Circle()
                .trim(from: 0, to: max(0.06, min(1.0, progress)))
                .stroke(accentIndigo, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                .rotationEffect(.degrees(-90))
        }
        .frame(width: 14, height: 14)
    }

    private func isStreaming(_ s: SodActivityAttributes.ContentState) -> Bool {
        !s.currentAsset.isEmpty
    }

    private func clampedProgress(_ s: SodActivityAttributes.ContentState) -> Double {
        min(max(s.progress, 0.0), 1.0)
    }

    private func progressPercent(_ s: SodActivityAttributes.ContentState) -> Int {
        Int((clampedProgress(s) * 100.0).rounded())
    }

    private func statusColor(_ s: SodActivityAttributes.ContentState) -> Color {
        if s.vpnRunning { return accentGreen }
        if s.serverRunning { return accentIndigo }
        return .gray
    }

    private func compactLabel(_ s: SodActivityAttributes.ContentState) -> String {
        if s.vpnRunning && s.lanEnabled { return "LAN" }
        if s.vpnRunning { return "VPN" }
        if s.serverRunning { return "SRV" }
        return "OFF"
    }

    private func shortAssetName(_ raw: String) -> String {
        raw.split(separator: "/").last.map(String.init) ?? raw
    }

    private func formatSpeed(_ bps: Int64) -> String {
        if bps < 1024 { return "\(bps) B/s" }
        if bps < 1024 * 1024 { return String(format: "%.1f KB/s", Double(bps) / 1024.0) }
        return String(format: "%.2f MB/s", Double(bps) / 1048576.0)
    }

    private func formatCount(_ n: Int64) -> String {
        if n >= 100_000 { return String(format: "%.1fw", Double(n) / 10000.0) }
        if n >= 1000 { return String(format: "%.1fk", Double(n) / 1000.0) }
        return "\(n)"
    }
}
