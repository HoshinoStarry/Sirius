package host.hoshino.sirius.mobileserver

object SodNative {
    init {
        System.loadLibrary("sod_core")
    }

    external fun nativeInit(dataDir: String): Int
    external fun nativeStartServer(): Int
    external fun nativeStopServer(): Int
    external fun nativeStartVpnFd(tunFd: Int): Int
    external fun nativeStartProxyVpn(): Int
    external fun nativeStopVpn(): Int
    external fun nativeSyncAssets(): Int
    external fun nativeGetStatusJson(): String
    external fun nativeLastError(): String
}
