//! hws-core：领域模型与纯业务逻辑。
//!
//! 本 crate 不做任何 IO（无网络、无磁盘、无数据库），
//! 所有函数对相同输入产生相同输出，可脱离 UI/引擎独立测试。
//!
//! M1 将移植原 TS 项目 `types.ts` 的领域模型到 [`types`] 模块。

pub mod calendar;
pub mod fusion;
pub mod indicators;
pub mod market;
pub mod memory;
pub mod scoring;
pub mod trading;
pub mod types;

/// 应用版本（M0 占位，供 UI 标题栏显示）。
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_wired_up() {
        assert!(!super::APP_VERSION.is_empty());
    }
}
