//! 随机数与哈希工具：令牌 / 配对码 / 服务 id 生成，令牌哈希存储。

use rand::RngCore;
use sha2::{Digest, Sha256};

/// 生成 `n` 字节随机数对应的十六进制串（长度 `2n`）。
pub fn random_hex(n_bytes: usize) -> String {
    let mut buf = vec![0u8; n_bytes];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

/// 生成 32 hex 随机令牌（16 字节）。
pub fn random_token() -> String {
    random_hex(16)
}

/// 计算字符串的 SHA-256 十六进制摘要。
///
/// 设备令牌在服务端只存哈希，不存明文。
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

/// 生成 6 位数字配对码（字符串，前导零保留）。
pub fn pair_code() -> String {
    let mut buf = [0u8; 4];
    rand::rng().fill_bytes(&mut buf);
    let n = u32::from_le_bytes(buf) % 1_000_000;
    format!("{n:06}")
}
