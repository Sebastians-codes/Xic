//! Password check through PAM, the `xiq-lock` service (its file includes
//! the login stack, so a boot lock also unlocks gnome-keyring). libpam is
//! loaded at run time (`dlopen`): no build dependency.

use std::ffi::{c_char, c_int, c_void, CStr, CString};

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

type ConvFn = unsafe extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int;

#[repr(C)]
struct PamConv {
    conv: ConvFn,
    appdata_ptr: *mut c_void,
}

type StartFn = unsafe extern "C" fn(*const c_char, *const c_char, *const PamConv, *mut *mut c_void) -> c_int;
type AuthFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type EndFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

/// The PAM service (`/etc/pam.d/xiq-lock`).
pub const SERVICE: &str = "xiq-lock";

/// Its PAM file is installed (fedup does it). Without it PAM falls back to
/// the "other" service, which refuses every password: never lock then.
pub fn installed() -> bool {
    std::path::Path::new("/etc/pam.d").join(SERVICE).is_file()
}

/// Answers PAM's password prompts with the typed password.
unsafe extern "C" fn conv(n: c_int, msgs: *mut *const PamMessage, out: *mut *mut PamResponse, data: *mut c_void) -> c_int {
    if n <= 0 || msgs.is_null() || out.is_null() {
        return 19; // PAM_CONV_ERR
    }
    // PAM frees the responses (and each string) with free(): calloc / strdup.
    let resp = unsafe { libc::calloc(n as usize, std::mem::size_of::<PamResponse>()) } as *mut PamResponse;
    if resp.is_null() {
        return 5; // PAM_BUF_ERR
    }
    let password = data as *const c_char;
    for i in 0..n as usize {
        let m = unsafe { &**msgs.add(i) };
        if m.msg_style == PAM_PROMPT_ECHO_OFF || m.msg_style == PAM_PROMPT_ECHO_ON {
            unsafe { (*resp.add(i)).resp = libc::strdup(password) };
        }
    }
    unsafe { *out = resp };
    PAM_SUCCESS
}

/// The user's login name.
fn user() -> Option<CString> {
    if let Some(u) = std::env::var_os("USER").filter(|u| !u.is_empty()) {
        return CString::new(u.into_encoded_bytes()).ok();
    }
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() {
            return None;
        }
        Some(CStr::from_ptr((*pw).pw_name).to_owned())
    }
}

/// Check `password` for the current user. Blocks (PAM may wait a moment
/// after a wrong one): run it off the drawing thread.
pub fn authenticate(password: &str) -> Result<(), String> {
    unsafe {
        let h = libc::dlopen(c"libpam.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        if h.is_null() {
            return Err("libpam not found".into());
        }
        let sym = |n: &CStr| libc::dlsym(h, n.as_ptr());
        let (s, a, e) = (sym(c"pam_start"), sym(c"pam_authenticate"), sym(c"pam_end"));
        if s.is_null() || a.is_null() || e.is_null() {
            return Err("libpam is missing calls".into());
        }
        let start: StartFn = std::mem::transmute(s);
        let auth: AuthFn = std::mem::transmute(a);
        let end: EndFn = std::mem::transmute(e);
        let user = user().ok_or("no user")?;
        let service = CString::new(SERVICE).unwrap();
        let mut pw = CString::new(password).map_err(|_| "bad password")?.into_bytes_with_nul();
        let conv_s = PamConv { conv, appdata_ptr: pw.as_mut_ptr() as *mut c_void };
        let mut pamh: *mut c_void = std::ptr::null_mut();
        let mut r = start(service.as_ptr(), user.as_ptr(), &conv_s, &mut pamh);
        if r == PAM_SUCCESS {
            r = auth(pamh, 0);
        }
        if !pamh.is_null() {
            end(pamh, r);
        }
        // (Best effort: don't leave the password lying in our memory.)
        for b in pw.iter_mut() {
            std::ptr::write_volatile(b, 0);
        }
        if r == PAM_SUCCESS { Ok(()) } else { Err(format!("PAM error {r}")) }
    }
}
