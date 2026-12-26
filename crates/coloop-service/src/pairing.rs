//! 配对码状态机与 `/v1/pair` 限流。
//!
//! 规则（对应方案 5.4）：
//! - 配对码 6 位数字，5 分钟过期，一次性使用；
//! - 连续输错 5 次配对码作废；
//! - 限流：每 IP 每分钟 10 次；全局连续失败 5 次锁定 5 分钟。

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use chrono::Utc;

use crate::crypto::pair_code;

/// 配对码有效期（默认 5 分钟）。
pub const CODE_TTL: Duration = Duration::from_secs(5 * 60);
/// 单个配对码最多允许的连续失败次数。
pub const MAX_CODE_FAILS: u32 = 5;
/// 每 IP 每分钟允许的请求次数。
pub const MAX_PER_IP_PER_MINUTE: usize = 10;
/// 全局连续失败多少次后锁定。
pub const GLOBAL_MAX_FAILS: u32 = 5;
/// 全局锁定时长。
pub const GLOBAL_LOCK: Duration = Duration::from_secs(5 * 60);

/// 配对失败原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairFailReason {
    /// 当前没有生效的配对码。
    NoActiveCode,
    /// 配对码已过期。
    Expired,
    /// 配对码已被使用。
    Used,
    /// 配对码错误（附带剩余可试次数）。
    WrongCode(u32),
    /// 连续错误过多，配对码已作废。
    Invalidated,
}

impl PairFailReason {
    /// 可读中文说明。
    pub fn message(&self) -> String {
        match self {
            PairFailReason::NoActiveCode => "当前没有生效的配对码，请先在本机生成".to_string(),
            PairFailReason::Expired => "配对码已过期，请重新生成".to_string(),
            PairFailReason::Used => "配对码已被使用，请重新生成".to_string(),
            PairFailReason::WrongCode(left) => format!("配对码错误，还可尝试 {left} 次"),
            PairFailReason::Invalidated => "连续错误次数过多，配对码已作废，请重新生成".to_string(),
        }
    }
}

#[derive(Debug)]
struct ActivePair {
    code: String,
    expires_at: Instant,
    used: bool,
    fails: u32,
}

/// 配对码管理器（同一时刻只保留一个生效配对码）。
#[derive(Debug, Default)]
pub struct PairManager {
    active: Option<ActivePair>,
    ttl: Duration,
}

impl PairManager {
    /// 用默认有效期构造。
    pub fn new() -> Self {
        Self {
            active: None,
            ttl: CODE_TTL,
        }
    }

    /// 指定有效期构造（测试用）。
    #[allow(dead_code)]
    pub fn with_ttl(ttl: Duration) -> Self {
        Self { active: None, ttl }
    }

    /// 生成新的配对码，替换旧的。返回 `(code, expires_at_rfc3339)`。
    pub fn start(&mut self) -> (String, String) {
        let code = pair_code();
        let expires_at = Instant::now() + self.ttl;
        let expires_at_rfc = Utc::now() + chrono::Duration::from_std(self.ttl).unwrap_or_default();
        self.active = Some(ActivePair {
            code: code.clone(),
            expires_at,
            used: false,
            fails: 0,
        });
        (code, expires_at_rfc.to_rfc3339())
    }

    /// 尝试使用配对码。
    ///
    /// 成功返回 `Ok(())`；失败返回原因。失败计数由本方法维护。
    pub fn attempt(&mut self, code: &str) -> Result<(), PairFailReason> {
        let Some(pair) = self.active.as_mut() else {
            return Err(PairFailReason::NoActiveCode);
        };
        if pair.used {
            return Err(PairFailReason::Used);
        }
        if Instant::now() >= pair.expires_at {
            self.active = None;
            return Err(PairFailReason::Expired);
        }
        if pair.code != code {
            pair.fails += 1;
            if pair.fails >= MAX_CODE_FAILS {
                self.active = None;
                return Err(PairFailReason::Invalidated);
            }
            return Err(PairFailReason::WrongCode(MAX_CODE_FAILS - pair.fails));
        }
        pair.used = true;
        Ok(())
    }
}

/// 限流失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitReason {
    /// 单 IP 频率超限。
    PerIpRateLimited,
    /// 全局锁定中（附带剩余锁定秒数）。
    GlobalLocked(u64),
}

impl LimitReason {
    /// 可读中文说明。
    pub fn message(&self) -> String {
        match self {
            LimitReason::PerIpRateLimited => "配对请求过于频繁，请稍后再试".to_string(),
            LimitReason::GlobalLocked(secs) => {
                format!("失败次数过多，已锁定 {secs} 秒，请稍后再试")
            }
        }
    }
}

/// 配对端点限流器：每 IP 滑动窗口 + 全局连续失败锁定。
#[derive(Debug, Default)]
pub struct PairLimiter {
    per_ip: HashMap<IpAddr, Vec<Instant>>,
    global_fails: u32,
    global_locked_until: Option<Instant>,
}

impl PairLimiter {
    /// 放行前检查；不通过返回限流原因。
    pub fn check(&mut self, ip: IpAddr) -> Result<(), LimitReason> {
        if let Some(locked_until) = self.global_locked_until {
            let remaining = locked_until.saturating_duration_since(Instant::now());
            if !remaining.is_zero() {
                return Err(LimitReason::GlobalLocked(remaining.as_secs()));
            }
            self.global_locked_until = None;
        }

        let now = Instant::now();
        let window = Duration::from_secs(60);
        let entries = self.per_ip.entry(ip).or_default();
        entries.retain(|t| now.saturating_duration_since(*t) < window);
        if entries.len() >= MAX_PER_IP_PER_MINUTE {
            return Err(LimitReason::PerIpRateLimited);
        }
        entries.push(now);
        Ok(())
    }

    /// 记录一次成功：清零全局连续失败。
    pub fn record_success(&mut self) {
        self.global_fails = 0;
        self.global_locked_until = None;
    }

    /// 记录一次失败：计入全局连续失败，达到阈值则锁定。
    pub fn record_failure(&mut self, ip: IpAddr) {
        self.global_fails += 1;
        let now = Instant::now();
        let entries = self.per_ip.entry(ip).or_default();
        entries.push(now);
        if self.global_fails >= GLOBAL_MAX_FAILS {
            self.global_locked_until = Some(now + GLOBAL_LOCK);
            self.global_fails = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn pair_code_is_one_time_and_invalidates_after_five_fails() {
        let mut mgr = PairManager::new();
        let (code, _) = mgr.start();

        for _ in 0..4 {
            assert!(mgr.attempt("000000").is_err());
        }
        // 第 5 次仍为错误，配对码作废。
        match mgr.attempt("000000") {
            Err(PairFailReason::Invalidated) => {}
            other => panic!("应为作废，实际：{other:?}"),
        }
        // 作废后正确码也不再可用。
        assert!(mgr.attempt(&code).is_err());
    }

    #[test]
    fn pair_code_expires_after_ttl() {
        let mut mgr = PairManager::with_ttl(Duration::from_millis(20));
        let (code, _) = mgr.start();
        std::thread::sleep(Duration::from_millis(40));
        match mgr.attempt(&code) {
            Err(PairFailReason::Expired) => {}
            other => panic!("应为过期，实际：{other:?}"),
        }
    }

    #[test]
    fn limiter_allows_ten_per_ip_then_blocks() {
        let mut limiter = PairLimiter::default();
        let ip = std::net::IpAddr::V4(Ipv4Addr::LOCALHOST);
        for _ in 0..MAX_PER_IP_PER_MINUTE {
            assert!(limiter.check(ip).is_ok());
        }
        assert!(limiter.check(ip).is_err());
    }

    #[test]
    fn global_lock_after_five_consecutive_failures() {
        let mut limiter = PairLimiter::default();
        let ip = std::net::IpAddr::V4(Ipv4Addr::LOCALHOST);
        for _ in 0..GLOBAL_MAX_FAILS {
            limiter.record_failure(ip);
        }
        match limiter.check(ip) {
            Err(LimitReason::GlobalLocked(_)) => {}
            other => panic!("应为全局锁定，实际：{other:?}"),
        }
    }
}
