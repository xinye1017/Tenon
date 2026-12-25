//! 与界面无关的工作区、文件系统与设置逻辑。除收件箱外，对工作区只读。

pub mod anchor;
pub mod capture;
pub mod check;
pub mod document;
pub mod error;
pub mod file_tree;
pub mod finder;
pub mod html;
pub mod inbox;
pub mod interactive;
pub mod jobs;
pub mod links;
pub mod markdown;
pub mod organize;
pub mod resources;
pub mod search;
pub mod settings;
pub mod theme;
pub mod watcher;
pub mod web;
pub mod workspace;

pub use error::{Error, Result};
