//! 领域模型，移植自原项目 `backend/src/services/stock-analysis/types.ts`（1460 行）。
//!
//! serde 约定（与老 JSON 数据二进制兼容，是导入工具的前提）：
//! - 结构体字段：`rename_all = "camelCase"`（TS 侧字段名）
//! - 枚举值：`rename_all = "snake_case"` 字符串（如 `"strong_buy"`）
//! - TS 可选字段（`?:`）：`#[serde(default)] Option<T>`
//! - 老数据中文枚举（利好/利空等）：显式 `#[serde(rename = "…")]`

pub mod config;
pub mod expert;
pub mod facts;
pub mod market;
pub mod memory;
pub mod position;
pub mod signal;

pub use config::*;
pub use expert::*;
pub use facts::*;
pub use market::*;
pub use memory::*;
pub use position::*;
pub use signal::*;
