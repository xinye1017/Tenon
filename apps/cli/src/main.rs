use std::{
    env, fmt,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Args, Parser, Subcommand};
use serde::Serialize;
use tenon_ai::provider::Availability;
use tenon_core::{
    check::{Issue, Severity, check_document},
    document::read_document,
    interactive,
    organize::{
        RuleSet,
        evaluate::{Cases, Evaluation},
    },
    project::{self, MilestoneState, ProgressUpdate, ProjectMeta, ProjectStatus, ProjectSummary},
    resources::{SKILLS, skill, skill_directory},
    settings::{Settings, data_directory},
    theme::Theme,
    workspace::Workspace,
};

/// Tenon 文档与诊断工具。退出码：0 通过，1 发现问题，2 参数错误或无法读取。
#[derive(Parser)]
#[command(name = "tenon", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 检查安装资源、设置与 Agent
    Doctor(Output),
    /// 本机 Agent
    #[command(subcommand)]
    Agents(Agents),
    /// Markdown 文档
    #[command(subcommand)]
    Markdown(Markdown),
    /// 主题文件
    #[command(subcommand)]
    Theme(ThemeCommand),
    /// `tenon-ui` 交互组件
    #[command(subcommand)]
    Ui(Ui),
    /// 整理规则
    #[command(subcommand)]
    Rules(Rules),
    /// 项目空间与多 Agent 进度同步
    #[command(subcommand)]
    Project(ProjectCmd),
    /// 随程序分发的 Skill
    #[command(subcommand)]
    Skills(Skills),
}

#[derive(Subcommand)]
enum Agents {
    /// 列出支持的 Agent 及其状态
    List(Output),
}

#[derive(Subcommand)]
enum Markdown {
    /// 输出带组件初始状态的文本预览
    Preview { file: PathBuf },
    /// 离线导入；默认输出到终端，--output 只新建 Markdown
    Import {
        file: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// 检查链接、图片与不支持的语法
    Check {
        file: PathBuf,
        /// 链接可以指向的范围；默认为包含该文件的当前目录，否则为文件所在目录
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[command(flatten)]
        output: Output,
    },
}

#[derive(Subcommand)]
enum ThemeCommand {
    /// 校验主题
    Validate {
        file: PathBuf,
        #[command(flatten)]
        output: Output,
    },
}

#[derive(Subcommand)]
enum Ui {
    /// 从 1 开始选择组件。状态为从 0 开始的下标、对照开关或面板位掩码
    Interact {
        file: PathBuf,
        #[arg(long, default_value_t = 1)]
        block: usize,
        #[arg(long)]
        state: usize,
    },
    /// 列出本版本支持的组件与大小限制
    Capabilities(Output),
}

#[derive(Subcommand)]
enum Skills {
    /// 注册到指定 Agent，默认只预览目标
    Install {
        #[arg(value_parser=["codex","claude"])]
        agent: String,
        #[arg(long)]
        confirm: bool,
    },
    /// 输出 Skill 目录
    Path {
        #[arg(default_value = SKILLS[0], value_parser = clap::builder::PossibleValuesParser::new(SKILLS))]
        name: String,
    },
}

#[derive(Subcommand)]
enum Rules {
    /// 检查规则的格式
    Validate {
        file: PathBuf,
        #[command(flatten)]
        output: Output,
    },
    /// 用离线用例评估规则；不读取工作区，不启用规则
    Evaluate {
        file: PathBuf,
        /// 用例文件，须包含示例与独立留出的用例
        #[arg(long)]
        cases: PathBuf,
        #[command(flatten)]
        output: Output,
    },
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// 列出已注册的项目空间
    List(Output),
    /// 初始化目录为项目空间（创建 .tenon/project.json 与 PROGRESS.md）
    Init {
        dir: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "")]
        goal: String,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[command(flatten)]
        output: Output,
    },
    /// 将已有 .tenon/project.json 的目录加入全局注册表
    Register {
        dir: PathBuf,
        #[command(flatten)]
        output: Output,
    },
    /// 查看项目目标、里程碑与最近进度日志
    Status {
        dir: PathBuf,
        #[command(flatten)]
        output: Output,
    },
    /// 追加一条 Agent 进度日志并同步更新 PROGRESS.md
    Update {
        dir: PathBuf,
        #[arg(long, default_value = "agent")]
        agent: String,
        #[arg(long)]
        summary: String,
        #[arg(long)]
        next: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        goal: Option<String>,
        #[arg(long = "tag")]
        tags: Option<Vec<String>>,
        #[command(flatten)]
        output: Output,
    },
    /// 新增或更新项目里程碑并同步更新 PROGRESS.md
    Milestone {
        dir: PathBuf,
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value = "")]
        title: String,
        #[arg(long)]
        state: String,
        #[arg(long)]
        note: Option<String>,
        #[command(flatten)]
        output: Output,
    },
}

#[derive(Serialize)]
struct ProjectListReport {
    projects: Vec<ProjectSummary>,
}

impl fmt::Display for ProjectListReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.projects.is_empty() {
            return write!(formatter, "尚未注册任何项目空间。");
        }
        for (i, item) in self.projects.iter().enumerate() {
            if i > 0 {
                writeln!(formatter)?;
            }
            if let Some(meta) = &item.meta {
                write!(
                    formatter,
                    "{} [{}] — {}",
                    meta.name,
                    meta.status.label(),
                    item.root.display()
                )?;
                if !meta.goal.is_empty() {
                    write!(formatter, "（{}）", meta.goal)?;
                }
            } else {
                write!(
                    formatter,
                    "{} — {}",
                    item.root.display(),
                    item.error.as_deref().unwrap_or("无法读取")
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct ProjectMetaReport {
    root: PathBuf,
    #[serde(flatten)]
    meta: ProjectMeta,
}

impl fmt::Display for ProjectMetaReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}",
            project::render_progress_md(&self.meta).trim_end()
        )
    }
}

#[derive(Args)]
struct Output {
    /// 输出 JSON
    #[arg(long)]
    json: bool,
}

impl Output {
    fn print(&self, report: &(impl Serialize + fmt::Display)) -> Result<(), String> {
        if self.json {
            let json = serde_json::to_string_pretty(report).map_err(|error| error.to_string())?;
            println!("{json}");
        } else {
            println!("{report}");
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct MarkdownReport {
    file: PathBuf,
    valid: bool,
    issues: Vec<Issue>,
}

impl fmt::Display for MarkdownReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = self.file.display();
        for issue in &self.issues {
            let severity = match issue.severity {
                Severity::Error => "错误",
                Severity::Warning => "提醒",
            };
            writeln!(
                formatter,
                "{file}:{}:{}: {severity} [{}] {}",
                issue.line, issue.column, issue.code, issue.message
            )?;
        }
        write!(
            formatter,
            "{file}：{}",
            if self.valid { "通过" } else { "未通过" }
        )
    }
}

#[derive(Serialize)]
struct CapabilitiesReport {
    version: &'static str,
    language: &'static str,
    limits: Limits,
    components: Vec<ComponentReport>,
}

#[derive(Serialize)]
struct Limits {
    block_bytes: usize,
    blocks_per_document: usize,
    total_bytes_per_document: usize,
}

#[derive(Serialize)]
struct ComponentReport {
    #[serde(rename = "type")]
    name: &'static str,
    version: u64,
    purpose: &'static str,
    /// 安装不完整时为 `None`。
    example: Option<PathBuf>,
}

fn capabilities() -> CapabilitiesReport {
    let examples = skill_directory().map(|skill| skill.join("examples"));
    CapabilitiesReport {
        version: env!("CARGO_PKG_VERSION"),
        language: interactive::LANGUAGE,
        limits: Limits {
            block_bytes: interactive::MAX_BYTES,
            blocks_per_document: interactive::MAX_BLOCKS,
            total_bytes_per_document: interactive::MAX_TOTAL_BYTES,
        },
        components: interactive::SUPPORTED
            .iter()
            .map(|kind| ComponentReport {
                name: kind.name,
                version: kind.version,
                purpose: kind.purpose,
                example: examples
                    .as_ref()
                    .map(|directory| directory.join(format!("{}.md", kind.name)))
                    .filter(|example| example.is_file()),
            })
            .collect(),
    }
}

impl fmt::Display for CapabilitiesReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for component in &self.components {
            let ComponentReport {
                name,
                version,
                purpose,
                ..
            } = component;
            writeln!(formatter, "{name} / {version}：{purpose}")?;
        }
        write!(
            formatter,
            "每块最多 {} 字节；每篇最多 {} 块、合计 {} 字节",
            self.limits.block_bytes,
            self.limits.blocks_per_document,
            self.limits.total_bytes_per_document
        )
    }
}

#[derive(Serialize)]
struct ThemeReport {
    file: PathBuf,
    valid: bool,
    name: Option<String>,
    error: Option<String>,
}

impl fmt::Display for ThemeReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = self.file.display();
        match &self.error {
            Some(error) => write!(formatter, "{file}：未通过\n{error}"),
            None => write!(formatter, "{file}：通过"),
        }
    }
}

#[derive(Serialize)]
struct RulesReport {
    file: PathBuf,
    valid: bool,
    rules: usize,
    error: Option<String>,
}

impl fmt::Display for RulesReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = self.file.display();
        match &self.error {
            Some(error) => write!(formatter, "{file}：未通过\n{error}"),
            None => write!(formatter, "{file}：通过，{} 条规则", self.rules),
        }
    }
}

#[derive(Serialize)]
struct EvaluationReport {
    passed: bool,
    #[serde(flatten)]
    evaluation: Evaluation,
}

impl fmt::Display for EvaluationReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, score) in [
            ("留出", &self.evaluation.holdout),
            ("示例", &self.evaluation.examples),
        ] {
            let precision = score
                .precision
                .map_or("无数据".into(), |value| format!("{:.0}%", value * 100.0));
            writeln!(
                formatter,
                "{name}：建议 {}/{}，正确 {}，误分 {}，待判断 {}（遗漏 {}，冲突 {}），建议正确率 {precision}",
                score.suggested,
                score.total,
                score.correct,
                score.wrong,
                score.pending,
                score.missed,
                score.conflicts
            )?;
            for case in score.cases.iter().filter(|case| case.result == "wrong") {
                writeln!(formatter, "  误分：{}", case.id)?;
            }
        }
        let recall = &self.evaluation.metrics.recall;
        if recall.total == 0 {
            writeln!(formatter, "候选召回：无带正确类别的样本")?;
        } else if recall.categories > recall.limit {
            writeln!(
                formatter,
                "候选召回（留出）：{}/{}，{} 个类别中平均给出 {:.1} 个候选",
                recall.found,
                recall.total,
                recall.categories,
                recall.offered as f64 / recall.total.max(1) as f64
            )?;
        } else {
            writeln!(
                formatter,
                "候选召回：只有 {} 个类别，没有筛选",
                recall.categories
            )?;
        }
        let metrics = &self.evaluation.metrics;
        let rate = |value: Option<f64>| {
            value.map_or("无".into(), |value| format!("{:.0}%", value * 100.0))
        };
        writeln!(
            formatter,
            "指标（留出 {} 个）：准确率 {}，覆盖率 {}，弃权率 {}，误归率 {}，需人工判断 {}，平均 {:.0} µs，费用 0",
            metrics.total,
            rate(metrics.accuracy),
            rate(metrics.coverage),
            rate(metrics.abstention),
            rate(metrics.misfiled),
            metrics.asked,
            metrics.latency_us.unwrap_or_default()
        )?;
        writeln!(
            formatter,
            "服务 {}，规则 {}，环境 {}。仅本地处理文件名、标题和标签，不外发。没有可靠概率，因此没有高置信正确率。",
            metrics.provider, metrics.rules, metrics.environment
        )?;
        write!(formatter, "{}", if self.passed { "通过" } else { "未通过" })
    }
}

#[derive(Serialize)]
struct Agent {
    id: &'static str,
    name: &'static str,
    status: &'static str,
    detail: Option<String>,
    version: Option<String>,
    executable: Option<PathBuf>,
    connection: Option<String>,
}

#[derive(Serialize)]
struct AgentsReport {
    agents: Vec<Agent>,
}

impl fmt::Display for AgentsReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, agent) in self.agents.iter().enumerate() {
            if index > 0 {
                writeln!(formatter)?;
            }
            write!(formatter, "{}：{}", agent.name, agent.status)?;
            if let Some(version) = &agent.version {
                write!(formatter, "，版本 {version}")?;
            }
            if let Some(connection) = &agent.connection {
                write!(formatter, "，{connection}")?;
            }
            if let Some(detail) = &agent.detail {
                write!(formatter, "（{detail}）")?;
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct DoctorReport {
    version: &'static str,
    /// 只反映 Tenon 自身；未安装 Agent 不影响本地阅读。
    healthy: bool,
    data_directory: PathBuf,
    settings_error: Option<String>,
    skill: Option<PathBuf>,
    #[serde(flatten)]
    agents: AgentsReport,
}

impl fmt::Display for DoctorReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "Tenon {}", self.version)?;
        writeln!(formatter, "应用数据：{}", self.data_directory.display())?;
        match &self.settings_error {
            Some(error) => writeln!(formatter, "设置：{error}")?,
            None => writeln!(formatter, "设置：正常")?,
        }
        match &self.skill {
            Some(path) => writeln!(formatter, "Skill：{}", path.display())?,
            None => writeln!(formatter, "Skill：缺失，请重新安装")?,
        }
        write!(formatter, "{}", self.agents)
    }
}

fn main() -> ExitCode {
    // 参数有误时 `Output` 还没有解析出来。
    let json = env::args_os()
        .take_while(|argument| argument != "--")
        .any(|argument| argument == "--json");
    let command = match Cli::try_parse() {
        Ok(cli) => cli.command,
        Err(error) if json && error.use_stderr() => {
            return fail(error.render().to_string().trim_end(), json);
        }
        Err(error) => error.exit(),
    };
    match run(command) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => fail(&message, json),
    }
}

fn fail(message: &str, json: bool) -> ExitCode {
    const CODE: u8 = 2;
    if json {
        let error = serde_json::json!({ "error": message, "code": CODE });
        println!("{error:#}");
    } else {
        eprintln!("{message}");
    }
    ExitCode::from(CODE)
}

fn run(command: Command) -> Result<bool, String> {
    match command {
        Command::Markdown(Markdown::Preview { file }) => {
            let source = read_document(&file).map_err(|e| e.to_string())?;
            let doc =
                tenon_core::markdown::Document::prepare(source, |_| Err("文本预览不读取图片"));
            println!(
                "{}",
                interactive::visible_text(&doc, 0..doc.source.len(), |_| None)
            );
            Ok(true)
        }
        Command::Markdown(Markdown::Import { file, output }) => {
            let text =
                tenon_core::exchange::import(&read_document(&file).map_err(|e| e.to_string())?)?;
            if let Some(path) = output {
                let dest = tenon_core::editor::Target::new_file(
                    std::path::absolute(path).map_err(|e| e.to_string())?,
                )?;
                dest.save(&text, &data_directory())?;
                println!("{}", dest.path().display());
            } else {
                print!("{text}");
            }
            Ok(true)
        }
        Command::Ui(Ui::Interact { file, block, state }) => {
            let text = read_document(&file).map_err(|e| e.to_string())?;
            let blocks = interactive::fences(&text);
            let item = block
                .checked_sub(1)
                .and_then(|i| blocks.get(i))
                .ok_or("没有该组件")?;
            if !interactive::is_closed(&text[item.range.clone()])
                || item.range.start >= interactive::display_limit(&text)
            {
                return Err("组件未闭合或超出显示限制".into());
            }
            let component = interactive::parse(&item.code).map_err(|e| e.to_string())?;
            println!("{}", interactive::simulate(&component, state)?);
            Ok(true)
        }
        Command::Skills(Skills::Install { agent, confirm }) => {
            let root = env::home_dir()
                .ok_or("找不到用户目录")?
                .join(if agent == "codex" {
                    ".agents"
                } else {
                    ".claude"
                })
                .join("skills");
            if confirm {
                println!(
                    "已安装到 {}",
                    tenon_core::resources::register_markdown(&root)?.display()
                )
            } else {
                println!(
                    "拟安装到 {}。使用 --confirm 确认，不覆盖已有目录。",
                    root.join("tenon-markdown").display()
                )
            }
            Ok(true)
        }
        Command::Doctor(output) => {
            let report = doctor();
            output.print(&report)?;
            Ok(report.healthy)
        }
        Command::Ui(Ui::Capabilities(output)) => {
            output.print(&capabilities())?;
            Ok(true)
        }
        Command::Agents(Agents::List(output)) => {
            let settings = Settings::load(&data_directory()).map_err(|error| error.to_string())?;
            output.print(&agents(&settings))?;
            Ok(true)
        }
        Command::Markdown(Markdown::Check {
            file,
            workspace,
            output,
        }) => {
            let report = check(&file, workspace).map_err(|error| error.to_string())?;
            output.print(&report)?;
            Ok(report.valid)
        }
        Command::Theme(ThemeCommand::Validate { file, output }) => {
            let source = read_document(&file).map_err(|error| error.to_string())?;
            let (name, error) = match Theme::parse(&source) {
                Ok(theme) => (Some(theme.name), None),
                Err(error) => (None, Some(error)),
            };
            let report = ThemeReport {
                valid: error.is_none(),
                file,
                name,
                error,
            };
            output.print(&report)?;
            Ok(report.valid)
        }
        Command::Rules(Rules::Validate { file, output }) => {
            let source = read_document(&file).map_err(|error| error.to_string())?;
            let (rules, error) = match RuleSet::parse(&source) {
                Ok(rules) => (rules.rules.len(), None),
                Err(error) => (0, Some(error)),
            };
            let report = RulesReport {
                valid: error.is_none(),
                file,
                rules,
                error,
            };
            output.print(&report)?;
            Ok(report.valid)
        }
        Command::Rules(Rules::Evaluate {
            file,
            cases,
            output,
        }) => {
            let read = |path: &Path| read_document(path).map_err(|error| error.to_string());
            let within = |path: &Path, message: String| format!("{}：{message}", path.display());
            let rules = RuleSet::parse(&read(&file)?).map_err(|message| within(&file, message))?;
            let evaluation = Cases::parse(&read(&cases)?)
                .map_err(|message| within(&cases, message))?
                .evaluate(&rules)
                .map_err(|message| within(&file, message))?;
            let report = EvaluationReport {
                passed: evaluation.is_passed(),
                evaluation,
            };
            output.print(&report)?;
            Ok(report.passed)
        }
        Command::Project(ProjectCmd::List(output)) => {
            let report = ProjectListReport {
                projects: project::list(&data_directory()),
            };
            output.print(&report)?;
            Ok(true)
        }
        Command::Project(ProjectCmd::Init {
            dir,
            name,
            goal,
            tags,
            output,
        }) => {
            let abs = std::path::absolute(&dir).map_err(|e| e.to_string())?;
            let meta = project::init(
                &data_directory(),
                &abs,
                name.as_deref().unwrap_or(""),
                &goal,
                tags,
            )?;
            let report = ProjectMetaReport { root: abs, meta };
            output.print(&report)?;
            Ok(true)
        }
        Command::Project(ProjectCmd::Register { dir, output }) => {
            let abs = project::register(&data_directory(), &dir)?;
            let report = ProjectMetaReport {
                meta: project::load(&abs)?,
                root: abs,
            };
            output.print(&report)?;
            Ok(true)
        }
        Command::Project(ProjectCmd::Status { dir, output }) => {
            let abs = std::path::absolute(&dir).map_err(|e| e.to_string())?;
            let meta = project::load(&abs)?;
            let report = ProjectMetaReport { root: abs, meta };
            output.print(&report)?;
            Ok(true)
        }
        Command::Project(ProjectCmd::Update {
            dir,
            agent,
            summary,
            next,
            status,
            goal,
            tags,
            output,
        }) => {
            let abs = std::path::absolute(&dir).map_err(|e| e.to_string())?;
            let parsed_status = status
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(ProjectStatus::parse)
                .transpose()?;
            let meta = project::update_progress(
                &abs,
                ProgressUpdate {
                    agent,
                    summary,
                    next_step: next,
                    status: parsed_status,
                    goal,
                    tags,
                },
            )?;
            let report = ProjectMetaReport { root: abs, meta };
            output.print(&report)?;
            Ok(true)
        }
        Command::Project(ProjectCmd::Milestone {
            dir,
            id,
            title,
            state,
            note,
            output,
        }) => {
            let abs = std::path::absolute(&dir).map_err(|e| e.to_string())?;
            let parsed = MilestoneState::parse(&state)?;
            let meta = project::set_milestone(&abs, id.as_deref(), &title, parsed, note)?;
            let report = ProjectMetaReport { root: abs, meta };
            output.print(&report)?;
            Ok(true)
        }
        Command::Skills(Skills::Path { name }) => {
            let path = skill(&name).ok_or("找不到随程序分发的 Skill，请重新安装")?;
            println!("{}", path.display());
            Ok(true)
        }
    }
}

fn check(file: &Path, workspace: Option<PathBuf>) -> tenon_core::Result<MarkdownReport> {
    let absolute = std::path::absolute(file).map_err(|source| tenon_core::Error::Read {
        path: file.to_owned(),
        source,
    })?;
    let root = workspace
        .or_else(|| {
            env::current_dir()
                .ok()
                .filter(|directory| absolute.starts_with(directory))
        })
        .or_else(|| absolute.parent().map(Path::to_owned))
        .unwrap_or_default();
    let issues = check_document(&Workspace::open(&root, Vec::new())?, &absolute)?;
    Ok(MarkdownReport {
        file: file.to_owned(),
        valid: issues.iter().all(|issue| issue.severity != Severity::Error),
        issues,
    })
}

fn agents(settings: &Settings) -> AgentsReport {
    let agents = tenon_ai::providers::all(&settings.executables)
        .into_iter()
        .map(|provider| {
            let detection = provider.detect();
            let (status, detail) = match detection.availability {
                Availability::Ready => ("ready", None),
                Availability::NotInstalled { hint } => ("not-installed", Some(hint)),
                Availability::Unauthenticated { hint } => ("unauthenticated", Some(hint)),
                Availability::Incompatible { reason } => ("incompatible", Some(reason)),
                Availability::Misconfigured { reason } => ("misconfigured", Some(reason)),
                Availability::Unknown => ("unknown", None),
            };
            Agent {
                id: provider.id(),
                name: provider.name(),
                status,
                detail,
                version: detection.version,
                executable: detection.executable,
                connection: detection.connection,
            }
        })
        .collect();
    AgentsReport { agents }
}

fn doctor() -> DoctorReport {
    let data_directory = data_directory();
    let (settings, settings_error) = match Settings::load(&data_directory) {
        Ok(settings) => (settings, None),
        Err(error) => (Settings::default(), Some(error.to_string())),
    };
    let skill = skill_directory();
    DoctorReport {
        version: env!("CARGO_PKG_VERSION"),
        healthy: settings_error.is_none() && skill.is_some(),
        data_directory,
        settings_error,
        skill,
        agents: agents(&settings),
    }
}
