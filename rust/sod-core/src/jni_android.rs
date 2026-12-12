use crate::ffi::{
    sod_free_string, sod_get_status_json, sod_init, sod_last_error, sod_start_server,
    sod_stop_server, sod_sync_assets, sod_vpn_start_fd, sod_vpn_start_proxy, sod_vpn_stop,
};
use jni::objects::{JClass, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use std::ffi::{CStr, CString};

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeInit(
    mut env: JNIEnv,
    _class: JClass,
    data_dir: JString,
) -> jint {
    let Ok(dir) = env.get_string(&data_dir) else {
        return -1;
    };
    let Ok(cstr) = CString::new(dir.to_str().unwrap_or_default()) else {
        return -2;
    };
    sod_init(cstr.as_ptr())
}

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeStartServer(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    sod_start_server()
}

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeStopServer(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    sod_stop_server()
}

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeStartVpnFd(
    _env: JNIEnv,
    _class: JClass,
    tun_fd: jint,
) -> jint {
    sod_vpn_start_fd(tun_fd)
}

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeStartProxyVpn(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    sod_vpn_start_proxy()
}

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeStopVpn(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    sod_vpn_stop()
}

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeSyncAssets(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    sod_sync_assets()
}

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeGetStatusJson(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let ptr = sod_get_status_json();
    let txt = if ptr.is_null() {
        "{}".to_string()
    } else {
        let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().to_string();
        sod_free_string(ptr);
        s
    };
    env.new_string(txt)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_host_hoshino_sirius_mobileserver_SodNative_nativeLastError(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let ptr = sod_last_error();
    let txt = if ptr.is_null() {
        String::new()
    } else {
        let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().to_string();
        sod_free_string(ptr);
        s
    };
    env.new_string(txt)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
