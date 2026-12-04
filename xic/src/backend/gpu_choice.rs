//! Which DRM node to render on: the one `XIC_GPU` names, else the one the
//! host compositor says it renders with.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;

use super::drm_node::DrmNode;
use super::nested::{host_socket, probe};

/// `None` when nothing names a GPU. `named` is `XIC_GPU`; the others locate
/// the host, which is only asked without it.
pub fn wanted(
    named: Option<&str>,
    display: Option<&str>,
    runtime: Option<&str>,
) -> io::Result<Option<DrmNode>> {
    if let Some(path) = named.filter(|n| !n.is_empty()) {
        let found = DrmNode::of(Path::new(path));
        return found
            .map(Some)
            .map_err(|e| io::Error::other(format!("XIC_GPU={path}: {e}")));
    }
    if display.is_none_or(str::is_empty) {
        return Ok(None);
    }
    let socket = UnixStream::connect(host_socket(display, runtime)?)?;
    probe::main_device(socket)
}

/// `wanted` from the environment.
pub fn from_environment() -> io::Result<Option<DrmNode>> {
    let variable = |name| std::env::var(name).ok();
    wanted(
        variable(crate::config::GPU_VARIABLE).as_deref(),
        variable("WAYLAND_DISPLAY").as_deref(),
        variable("XDG_RUNTIME_DIR").as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_named_device_without_asking_any_host() {
        let found = wanted(Some("/dev/null"), Some("/no/such/socket"), None).unwrap();
        assert_eq!(found, Some(DrmNode { major: 1, minor: 3 }));
    }

    #[test]
    fn rejects_a_name_that_is_no_device_and_names_nothing_without_a_host() {
        assert!(wanted(Some("/proc/self/exe"), None, None).is_err());
        assert_eq!(wanted(None, None, None).unwrap(), None);
        assert_eq!(wanted(Some(""), Some(""), None).unwrap(), None);
    }
}
