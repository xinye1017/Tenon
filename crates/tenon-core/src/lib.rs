//! 与界面无关的工作区、文件系统与设置逻辑。工作区写入须经授权。

pub mod anchor;
pub mod capture;
pub mod check;
pub mod document;
pub mod editor;
pub mod error;
pub mod exchange;
pub mod file_tree;
pub mod finder;
pub mod fulltext;
pub mod html;
pub mod inbox;
pub mod interactive;
pub mod jobs;
pub mod links;
pub mod markdown;
pub mod markdown_model;
pub mod organize;
pub mod project;
pub mod resources;
pub mod search;
pub mod settings;
pub mod theme;
pub mod watcher;
pub mod web;
pub mod workspace;

pub use error::{Error, Result};
