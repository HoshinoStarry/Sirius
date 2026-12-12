import Flutter
import UIKit
import UniformTypeIdentifiers

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate, UIDocumentPickerDelegate {
    private var serverStarted = false
    private var pendingPickResult: FlutterResult?

    override func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        let dataDir = SodVpnManager.sharedDataDir()
        dataDir.withCString { ptr in
            _ = sod_init(ptr)
        }
        return super.application(application, didFinishLaunchingWithOptions: launchOptions)
    }

    func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
        GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)

        let messenger = engineBridge.applicationRegistrar.messenger()
        let vpnChannel = FlutterMethodChannel(
            name: "host.hoshino.sirius.mobileserver/vpn",
            binaryMessenger: messenger
        )
        vpnChannel.setMethodCallHandler { [weak self] call, result in
            switch call.method {
            case "startVpn":
                // Stop in-app server before PacketTunnel starts in NE process to avoid port conflict
                if self?.serverStarted == true {
                    _ = sod_stop_server()
                    self?.serverStarted = false
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                        SodVpnManager.shared.startVpn { ok in result(ok) }
                    }
                } else {
                    SodVpnManager.shared.startVpn { ok in result(ok) }
                }
            case "stopVpn":
                SodVpnManager.shared.stopVpn { ok in result(ok) }
            case "isVpnRunning":
                SodVpnManager.shared.isVpnRunning { active in result(active) }
            case "startServer":
                let rc = sod_start_server()
                self?.serverStarted = (rc == 0)
                result(rc == 0)
            case "stopServer":
                _ = sod_stop_server()
                self?.serverStarted = false
                result(true)
            case "getStatusJson":
                if let cstr = sod_get_status_json() {
                    let s = String(cString: cstr)
                    sod_free_string(cstr)
                    result(s)
                } else {
                    result("{}")
                }
            case "getLastVpnError":
                result(SodVpnManager.shared.lastError())
            case "pickFile":
                guard self?.pendingPickResult == nil,
                      let presenter = Self.activeRootViewController() else {
                    result(nil)
                    return
                }
                self?.pendingPickResult = result
                let picker: UIDocumentPickerViewController
                if #available(iOS 14.0, *) {
                    picker = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: true)
                } else {
                    picker = UIDocumentPickerViewController(documentTypes: ["public.item", "public.data"], in: .import)
                }
                picker.allowsMultipleSelection = false
                picker.delegate = self
                presenter.present(picker, animated: true)
            case "shareFile":
                guard let args = call.arguments as? [String: Any],
                      let path = args["path"] as? String,
                      FileManager.default.fileExists(atPath: path) else {
                    result(false)
                    return
                }
                let url = URL(fileURLWithPath: path)
                let vc = UIActivityViewController(activityItems: [url], applicationActivities: nil)
                if let presenter = Self.activeRootViewController() {
                    if let pop = vc.popoverPresentationController {
                        pop.sourceView = presenter.view
                        pop.sourceRect = CGRect(
                            x: presenter.view.bounds.midX,
                            y: presenter.view.bounds.midY,
                            width: 0,
                            height: 0
                        )
                        pop.permittedArrowDirections = []
                    }
                    presenter.present(vc, animated: true)
                    result(true)
                } else {
                    result(false)
                }
            default:
                result(FlutterMethodNotImplemented)
            }
        }

        let liveChannel = FlutterMethodChannel(
            name: "host.hoshino.sirius.mobileserver/live_activity",
            binaryMessenger: messenger
        )
        liveChannel.setMethodCallHandler { call, result in
            if #available(iOS 16.2, *) {
                switch call.method {
                case "updateLiveActivity":
                    if let args = call.arguments as? [String: Any] {
                        SodLiveActivityManager.shared.update(args: args)
                    }
                    result(true)
                case "endLiveActivity":
                    SodLiveActivityManager.shared.endAll()
                    result(true)
                default:
                    result(FlutterMethodNotImplemented)
                }
            } else {
                result(false)
            }
        }
    }

    private static func activeRootViewController() -> UIViewController? {
        for scene in UIApplication.shared.connectedScenes {
            guard let windowScene = scene as? UIWindowScene else { continue }
            if let keyWin = windowScene.windows.first(where: { $0.isKeyWindow }) ?? windowScene.windows.first {
                if let root = keyWin.rootViewController {
                    return root
                }
            }
        }
        return nil
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        let cb = pendingPickResult
        pendingPickResult = nil
        guard let url = urls.first else {
            cb?(nil)
            return
        }
        let access = url.startAccessingSecurityScopedResource()
        defer {
            if access { url.stopAccessingSecurityScopedResource() }
        }
        let safeName = url.lastPathComponent.replacingOccurrences(of: "/", with: "_")
        let dst = FileManager.default.temporaryDirectory
            .appendingPathComponent("picked_\(Int(Date().timeIntervalSince1970 * 1000))_\(safeName)")
        do {
            if FileManager.default.fileExists(atPath: dst.path) {
                try FileManager.default.removeItem(at: dst)
            }
            try FileManager.default.copyItem(at: url, to: dst)
            let attrs = try FileManager.default.attributesOfItem(atPath: dst.path)
            let size = (attrs[.size] as? NSNumber)?.int64Value ?? 0
            cb?([
                "name": url.lastPathComponent,
                "path": dst.path,
                "size": size,
            ])
        } catch {
            cb?(FlutterError(code: "PICK_READ_ERROR", message: error.localizedDescription, details: nil))
        }
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        let cb = pendingPickResult
        pendingPickResult = nil
        cb?(nil)
    }
}
