pub fn coded(code: &str, detail: impl std::fmt::Display) -> String {
    format!("[DM_ERR:{}] {}", code, detail)
}

pub fn from_io(err: std::io::Error, ctx: &str) -> String {
    let code = match err.kind() {
        std::io::ErrorKind::NotFound => "path_not_found",
        std::io::ErrorKind::PermissionDenied => "permission_denied",
        std::io::ErrorKind::AlreadyExists => "already_exists",
        _ if matches!(err.raw_os_error(), Some(112 | 28)) => "disk_full",
        _ => "io_error",
    };
    coded(code, format!("{}: {}", ctx, err))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn coded_and_from_io_format_expected_prefixes() {
        assert_eq!(coded("invalid_parameter", "bad input"), "[DM_ERR:invalid_parameter] bad input");
        assert!(from_io(Error::new(ErrorKind::NotFound, "missing"), "open")
            .starts_with("[DM_ERR:path_not_found] open: "));
        assert!(from_io(Error::new(ErrorKind::PermissionDenied, "denied"), "write")
            .starts_with("[DM_ERR:permission_denied] write: "));
        assert!(from_io(Error::new(ErrorKind::AlreadyExists, "exists"), "create")
            .starts_with("[DM_ERR:already_exists] create: "));
        assert!(from_io(Error::from_raw_os_error(112), "save")
            .starts_with("[DM_ERR:disk_full] save: "));
        assert!(from_io(Error::from_raw_os_error(28), "save")
            .starts_with("[DM_ERR:disk_full] save: "));
        assert!(from_io(Error::new(ErrorKind::Other, "boom"), "read")
            .starts_with("[DM_ERR:io_error] read: "));
    }
}
