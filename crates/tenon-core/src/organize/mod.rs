//! 知识整理。只读取用户授权的范围；结果只写入应用数据目录。
//! 唯一改变工作区的是 `moves`：用户逐篇确认后，把一篇笔记移到已有的文件夹。

pub mod batch;
pub mod classify;
pub mod collection;
pub mod decide;
pub mod evaluate;
pub mod identity;
mod inbox;
pub mod index;
pub use inbox::{InboxRules, InboxSuggestion};
pub mod metrics;
pub mod moves;
pub mod plan;
pub mod policy;
pub mod proposal;
pub mod question;
pub mod recall;
pub mod records;
pub mod refine;
pub mod review;
pub mod rules;
pub mod scope;
pub mod store;

pub use batch::{BatchRecord, BatchRecovery, Settled};
pub use collection::{Collection, Filter};
pub use decide::{DecisionProvider, Inquiry, LocalRules, Refusal, Reply};
pub use index::{Found, Index, Note, Progress, Skipped, Touched};
pub use metrics::{Calibration, Metrics};
pub use moves::{Completed, MoveRecord, Recovery};
pub use plan::{Plan, Survey};
pub use policy::{Guidance, Policy};
pub use proposal::Proposal;
pub use question::{Question, Round};
pub use recall::{Coverage, Recall};
pub use records::{Decision, Example, Outcome, Records, SuspectedRename};
pub use review::{Change, Regression, Review};
pub use rules::{Evidence, Field, Judgment, Judgments, Rule, RuleSet};
pub use scope::{Scope, Source, Target};
pub use store::Store;

#[cfg(test)]
mod tests;
