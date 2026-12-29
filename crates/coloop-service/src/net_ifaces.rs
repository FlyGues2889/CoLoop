//! 枚举本机非回环 IPv4 地址与网卡名（供「指定网卡 IP」下拉与访问地址生成）。

use serde::Serialize;

/// 一块网卡上的一个 IPv4 地址。
#[derive(Debug, Clone, Serialize)]
pub struct IfaceIp {
    /// 网卡名（Windows 友好名 / Unix 接口名）。
    pub name: String,
    /// 非回环 IPv4 字符串。
    pub ip: String,
}

/// 列出本机全部非回环 IPv4 地址与所属网卡名；枚举失败时返回空表。
pub fn list_non_loopback_v4() -> Vec<IfaceIp> {
    imp::list()
}

#[cfg(windows)]
mod imp {
    use super::IfaceIp;
    use std::net::Ipv4Addr;
    use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_PREFIX, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    use windows::core::PWSTR;

    fn pwchar_to_string(p: PWSTR) -> String {
        if p.is_null() {
            return String::new();
        }
        unsafe {
            let mut len = 0;
            while *p.0.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(p.0, len);
            String::from_utf16_lossy(slice)
        }
    }

    pub fn list() -> Vec<IfaceIp> {
        let mut buf_len: u32 = 16 * 1024;
        let mut out = Vec::new();

        loop {
            let mut buf: Vec<u8> = vec![0u8; buf_len as usize];
            let status = unsafe {
                GetAdaptersAddresses(
                    AF_INET.0 as u32,
                    GAA_FLAG_INCLUDE_PREFIX,
                    None,
                    Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                    &mut buf_len,
                )
            };
            if status == ERROR_BUFFER_OVERFLOW.0 {
                continue;
            }
            if status != 0 {
                return Vec::new();
            }

            let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !cur.is_null() {
                let adapter = unsafe { &*cur };
                let name = pwchar_to_string(adapter.FriendlyName);
                let mut addr = adapter.FirstUnicastAddress;
                while !addr.is_null() {
                    let sockaddr = unsafe { (*addr).Address.lpSockaddr };
                    if !sockaddr.is_null() {
                        let sin = unsafe { &*(sockaddr as *const SOCKADDR_IN) };
                        if sin.sin_family == AF_INET {
                            let octets = unsafe { sin.sin_addr.S_un.S_addr.to_le_bytes() };
                            let ip = Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]);
                            if !ip.is_loopback() {
                                out.push(IfaceIp {
                                    name: name.clone(),
                                    ip: ip.to_string(),
                                });
                            }
                        }
                    }
                    addr = unsafe { (*addr).Next };
                }
                cur = adapter.Next;
            }
            return out;
        }
    }
}

#[cfg(unix)]
mod imp {
    use super::IfaceIp;
    use std::net::Ipv4Addr;
    use std::ptr;

    pub fn list() -> Vec<IfaceIp> {
        let mut ifaddrs: *mut libc::ifaddrs = ptr::null_mut();
        if unsafe { libc::getifaddrs(&mut ifaddrs) } != 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        unsafe {
            let mut cur = ifaddrs;
            while !cur.is_null() {
                let ifa = &*cur;
                if let Some(addr) = ifa.ifa_addr.as_ref() {
                    if addr.sa_family == libc::AF_INET as u16 {
                        let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                        let octets = sin.sin_addr.s_addr.to_ne_bytes();
                        let ip = Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]);
                        if !ip.is_loopback() {
                            let name = std::ffi::CStr::from_ptr(ifa.ifa_name)
                                .to_string_lossy()
                                .into_owned();
                            out.push(IfaceIp {
                                name,
                                ip: ip.to_string(),
                            });
                        }
                    }
                }
                cur = ifa.ifa_next;
            }
            libc::freeifaddrs(ifaddrs);
        }
        out
    }
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use super::IfaceIp;

    pub fn list() -> Vec<IfaceIp> {
        Vec::new()
    }
}
