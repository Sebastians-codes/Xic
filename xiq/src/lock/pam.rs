//! Password check through PAM, the `xiq-lock` service (its file includes
//! the login stack, so a boot lock also unlocks gnome-keyring). libpam is
//! loaded at run time (`dlopen`): no build dependency.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

use super::secret::Secret;

const PAM_SUCCESS: c_int = 0;
/// The account is good, and its password is to be changed at the next login.
const PAM_NEW_AUTHTOK_REQD: c_int = 12;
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
type StartInFn = unsafe extern "C" fn(*const c_char, *const c_char, *const PamConv, *const c_char, *mut *mut c_void) -> c_int;
/// `pam_authenticate`, `pam_acct_mgmt` and `pam_end`.
type AskFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

/// Where PAM looks for its services.
const FOLDERS: [&str; 2] = ["/etc/pam.d", "/usr/lib/pam.d"];
/// The services that can unlock: ours, which only includes the login's, and
/// the login's itself.
const SERVICES: [&str; 2] = ["xiq-lock", "login"];

/// A PAM service there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Service {
    name: &'static str,
    /// It says who may have an account here. Asked of one that does not, PAM
    /// goes to its "other" service, which refuses everybody.
    account: bool,
}

/// Whether a service's file has rules for accounts.
fn rules_accounts(file: &str) -> bool {
    file.lines().any(|line| {
        let mut words = line.split_whitespace();
        match words.next() {
            Some(kind) if kind.trim_start_matches('-').eq_ignore_ascii_case("account") => true,
            // Debian's way to include one kind of rule.
            Some("@include") => words.next().is_some_and(|w| w.contains("account")),
            _ => false,
        }
    })
}

/// The first service with rules for accounts, else the first there is: the
/// file fedup installed before asked for a password only.
fn find(folders: &[&Path]) -> Option<Service> {
    let there: Vec<Service> = SERVICES
        .into_iter()
        .filter_map(|name| {
            let file = folders.iter().find_map(|f| std::fs::read_to_string(f.join(name)).ok())?;
            Some(Service { name, account: rules_accounts(&file) })
        })
        .collect();
    there.iter().find(|s| s.account).or(there.first()).copied()
}

fn service() -> Option<Service> {
    find(&FOLDERS.map(Path::new))
}

/// There is a service that can unlock. Without one PAM falls back to
/// "other", which refuses every password: never lock then.
pub fn installed() -> bool {
    service().is_some()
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

/// The login name of who runs this. Never `$USER`, which anybody can set.
fn user() -> Option<CString> {
    // SAFETY: getpwuid gives a record or null; its name is copied at once,
    // before another call could change it.
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() {
            return None;
        }
        Some(CStr::from_ptr((*pw).pw_name).to_owned())
    }
}

/// Check `password` for the current user, and that the account is still
/// good. Blocks (PAM may wait a moment after a wrong one): run it off the
/// drawing thread.
pub fn authenticate(password: &Secret) -> Result<(), String> {
    let service = service().ok_or("no PAM service can unlock")?;
    check(service, None, password)
}

/// As [`authenticate`], through `service`; from `folder`, if given, instead of
/// where PAM looks.
fn check(service: Service, folder: Option<&Path>, password: &Secret) -> Result<(), String> {
    let user = user().ok_or("no user")?;
    let name = CString::new(service.name).map_err(|_| "bad service")?;
    let folder = folder.map(|f| CString::new(f.as_os_str().as_encoded_bytes())).transpose().map_err(|_| "bad folder")?;
    // SAFETY: the signatures are libpam's. The handle is used between start
    // and end only; `conv_s` and `password` outlive it, and `conv` only
    // reads the password.
    unsafe {
        let h = libc::dlopen(c"libpam.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        if h.is_null() {
            return Err("libpam not found".into());
        }
        let sym = |n: &CStr| {
            let found = libc::dlsym(h, n.as_ptr());
            if found.is_null() { Err("libpam is missing calls".to_string()) } else { Ok(found) }
        };
        let auth: AskFn = std::mem::transmute(sym(c"pam_authenticate")?);
        let account: AskFn = std::mem::transmute(sym(c"pam_acct_mgmt")?);
        let end: AskFn = std::mem::transmute(sym(c"pam_end")?);
        let conv_s = PamConv { conv, appdata_ptr: password.as_ptr() as *mut c_void };
        let mut pamh: *mut c_void = std::ptr::null_mut();
        let mut r = match &folder {
            None => {
                let start: StartFn = std::mem::transmute(sym(c"pam_start")?);
                start(name.as_ptr(), user.as_ptr(), &conv_s, &mut pamh)
            }
            Some(folder) => {
                let start: StartInFn = std::mem::transmute(sym(c"pam_start_confdir")?);
                start(name.as_ptr(), user.as_ptr(), &conv_s, folder.as_ptr(), &mut pamh)
            }
        };
        let mut asked = "PAM";
        if r == PAM_SUCCESS {
            (asked, r) = ("the password", auth(pamh, 0));
        }
        if r == PAM_SUCCESS && service.account {
            (asked, r) = ("the account", account(pamh, 0));
            // Here it cannot be changed, and refusing would shut the user
            // out of a session that is theirs.
            if r == PAM_NEW_AUTHTOK_REQD {
                r = PAM_SUCCESS;
            }
        }
        if !pamh.is_null() {
            end(pamh, r);
        }
        if r == PAM_SUCCESS { Ok(()) } else { Err(format!("{asked} was refused: PAM error {r}")) }
    }
}

#[cfg(test)]
mod tests;
