// Archived from src/helper_ipc.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 65, target: expression_statement) =====
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o666));
    }
// ===== removed (original line 75, target: expression_statement) =====
                #[cfg(unix)]
                {
                    if let Ok(peer_cred) = peer_cred(&stream) {
                        let real_uid = real_user_uid();
                        if real_uid != 0 && peer_cred != real_uid {
                            let resp = HelperResponse {
                                success: false,
                                message: format!(
                                    "rejected: peer uid {peer_cred} != expected {real_uid}"
                                ),
                                status: None,
                            };
                            let _ = write_response(&stream, &resp);
                            continue;
                        }
                    }
                }
// ===== removed (original line 132, target: function_item) =====
/// Get the peer UID of a Unix domain socket connection.
#[cfg(unix)]
fn peer_cred(stream: &UnixStream) -> Result<u32> {
    // macOS uses LOCAL_PEERCRED, Linux uses SO_PEERCRED.
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::io::AsRawFd;
        let fd = stream.as_raw_fd();
        let mut cred: libc::xucred = unsafe { std::mem::zeroed() };
        let mut cred_len = std::mem::size_of::<libc::xucred>() as libc::socklen_t;
        let ret = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_LOCAL,
                libc::LOCAL_PEERCRED,
                &mut cred as *mut _ as *mut _,
                &mut cred_len,
            )
        };
        if ret != 0 {
            anyhow::bail!("getsockopt LOCAL_PEERCRED failed");
        }
        Ok(cred.cr_uid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        use std::os::unix::io::AsRawFd;
        let fd = stream.as_raw_fd();
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut cred_len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let ret = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut cred as *mut _ as *mut _,
                &mut cred_len,
            )
        };
        if ret != 0 {
            anyhow::bail!("getsockopt SO_PEERCRED failed");
        }
        Ok(cred.uid)
    }
}
