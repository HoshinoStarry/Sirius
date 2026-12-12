use crate::engine::SodEngine;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Arc, OnceLock, RwLock};

static ENGINE: OnceLock<RwLock<Option<Arc<SodEngine>>>> = OnceLock::new();
static LAST_ERROR: OnceLock<RwLock<String>> = OnceLock::new();

fn slot() -> &'static RwLock<Option<Arc<SodEngine>>> {
    ENGINE.get_or_init(|| RwLock::new(None))
}

fn err_slot() -> &'static RwLock<String> {
    LAST_ERROR.get_or_init(|| RwLock::new(String::new()))
}

fn set_last_error(msg: impl Into<String>) {
    if let Ok(mut g) = err_slot().write() {
        *g = msg.into();
    }
}

#[derive(Clone, Copy)]
struct SendCallback {
    cb: extern "C" fn(*const u8, usize, *mut c_void),
    ctx: usize,
}

unsafe impl Send for SendCallback {}
unsafe impl Sync for SendCallback {}

#[no_mangle]
pub extern "C" fn sod_init(data_dir_ptr: *const c_char) -> i32 {
    if data_dir_ptr.is_null() {
        set_last_error("sod_init: data_dir is null");
        return -1;
    }
    let Ok(dir) = unsafe { CStr::from_ptr(data_dir_ptr) }.to_str() else {
        set_last_error("sod_init: invalid utf-8 path");
        return -2;
    };
    if slot().read().unwrap().is_some() {
        set_last_error("");
        return 0;
    }
    match SodEngine::init(dir) {
        Ok(eng) => {
            *slot().write().unwrap() = Some(eng);
            set_last_error("");
            0
        }
        Err(e) => {
            set_last_error(format!("sod_init({dir}): {e:#}"));
            -3
        }
    }
}

#[no_mangle]
pub extern "C" fn sod_start_server() -> i32 {
    let guard = slot().read().unwrap();
    let Some(ref eng) = *guard else {
        set_last_error("sod_start_server: engine not initialized");
        return -1;
    };
    match eng.start_server() {
        Ok(_) => {
            set_last_error("");
            0
        }
        Err(e) => {
            set_last_error(format!("sod_start_server: {e:#}"));
            -2
        }
    }
}

#[no_mangle]
pub extern "C" fn sod_stop_server() -> i32 {
    if let Some(ref eng) = *slot().read().unwrap() {
        eng.stop_server();
    }
    0
}

#[no_mangle]
pub extern "C" fn sod_vpn_start_fd(tun_fd: i32) -> i32 {
    let guard = slot().read().unwrap();
    let Some(ref eng) = *guard else {
        set_last_error("sod_vpn_start_fd: engine not initialized");
        return -1;
    };
    #[cfg(unix)]
    {
        match eng.start_vpn_fd(tun_fd) {
            Ok(_) => {
                set_last_error("");
                0
            }
            Err(e) => {
                set_last_error(format!("sod_vpn_start_fd: {e:#}"));
                -2
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tun_fd;
        -3
    }
}

#[no_mangle]
pub extern "C" fn sod_vpn_start_callback(
    write_cb: extern "C" fn(*const u8, usize, *mut c_void),
    ctx: *mut c_void,
) -> i32 {
    let guard = slot().read().unwrap();
    let Some(ref eng) = *guard else {
        set_last_error("sod_vpn_start_callback: engine not initialized");
        return -1;
    };
    let sc = SendCallback {
        cb: write_cb,
        ctx: ctx as usize,
    };
    match eng.start_vpn_with_writer(move |pkt| {
        (sc.cb)(pkt.as_ptr(), pkt.len(), sc.ctx as *mut c_void);
    }) {
        Ok(_) => {
            set_last_error("");
            0
        }
        Err(e) => {
            set_last_error(format!("sod_vpn_start_callback: {e:#}"));
            -2
        }
    }
}

#[no_mangle]
pub extern "C" fn sod_vpn_push_packet(data: *const u8, len: usize) -> i32 {
    if data.is_null() || len == 0 {
        return -1;
    }
    let slice = unsafe { std::slice::from_raw_parts(data, len) };
    if let Some(ref eng) = *slot().read().unwrap() {
        eng.push_vpn_packet(slice);
        0
    } else {
        -2
    }
}

#[no_mangle]
pub extern "C" fn sod_vpn_start_proxy() -> i32 {
    let guard = slot().read().unwrap();
    let Some(ref eng) = *guard else {
        set_last_error("sod_vpn_start_proxy: engine not initialized");
        return -1;
    };
    match eng.start_proxy_vpn() {
        Ok(_) => {
            set_last_error("");
            0
        }
        Err(e) => {
            set_last_error(format!("sod_vpn_start_proxy: {e:#}"));
            -2
        }
    }
}

#[no_mangle]
pub extern "C" fn sod_vpn_stop() -> i32 {
    if let Some(ref eng) = *slot().read().unwrap() {
        eng.stop_vpn();
    }
    0
}

#[no_mangle]
pub extern "C" fn sod_sync_assets() -> i32 {
    let guard = slot().read().unwrap();
    let Some(ref eng) = *guard else {
        return -1;
    };
    match eng.sync_assets_blocking() {
        Ok(n) => n as i32,
        Err(_) => -2,
    }
}

#[no_mangle]
pub extern "C" fn sod_get_status_json() -> *mut c_char {
    let txt = slot()
        .read()
        .unwrap()
        .as_ref()
        .map(|e| e.status_json())
        .unwrap_or_else(|| "{}".to_string());
    CString::new(txt).unwrap().into_raw()
}

#[no_mangle]
pub extern "C" fn sod_get_logs_json(since_id: u64) -> *mut c_char {
    let txt = slot()
        .read()
        .unwrap()
        .as_ref()
        .map(|e| e.logs_json(since_id))
        .unwrap_or_else(|| "{}".to_string());
    CString::new(txt).unwrap().into_raw()
}

#[no_mangle]
pub extern "C" fn sod_last_error() -> *mut c_char {
    let txt = err_slot().read().map(|g| g.clone()).unwrap_or_default();
    CString::new(txt).unwrap_or_default().into_raw()
}

#[no_mangle]
pub extern "C" fn sod_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}
