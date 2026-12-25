//! 知识整理。只读取用户授权的范围；结果只写入应用数据目录，从不修改工作区。

pub mod classify;
pub mod collection;
pub mod evaluate;
pub mod identity;
pub mod index;
pub mod plan;
pub mod policy;
pub mod proposal;
pub mod question;
pub mod records;
pub mod refine;
pub mod review;
pub mod rules;
pub mod scope;
pub mod store;

pub use collection::{Collection, Filter};
pub use index::{Found, Index, Note, Progress, Skipped, Touched};
pub use plan::{Plan, Survey};
pub use policy::{Guidance, Policy};
pub use proposal::Proposal;
pub use question::{Question, Round};
pub use records::{Decision, Example, Outcome, Records, SuspectedRename};
pub use review::{Change, Regression, Review};
pub use rules::{Evidence, Field, Judgment, Judgments, Rule, RuleSet};
pub use scope::{Scope, Source, Target};
pub use store::Store;

#[cfg(test)]
mod tests;
