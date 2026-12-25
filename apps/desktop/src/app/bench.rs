//! 性能测量驱动。`TENON_BENCH` 选择场景，结果以 JSON 写到标准输出，由 `scripts/bench.ps1` 汇总。

use std::{
    env,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use gpui_kit::*;
use tenon_ai::{
    AgentProvider, Event, Session,
    provider::{
        Availability, Capabilities, Command, Detection, EVENT_CAPACITY, INPUT_CAPACITY, Input,
        SessionConfig,
    },
};

use super::Tenon;

const OPENS: usize = 40;
const SCROLL_FRAMES: usize = 600;
const SCROLL_STEP: Pixels = px(60.);
const CYCLES: usize = 300;
const CYCLE_SAMPLE: usize = 50;
const STREAM_CHUNKS: usize = 300;
const STREAM_DELAY: Duration = Duration::from_millis(20);
const STREAM_CHUNK: &str = "流式**文本** token，";

/// 每个分块发送后的累计字节数与时间。
static SENT: Mutex<Vec<(usize, Instant)>> = Mutex::new(Vec::new());
/// 最近一帧开始的时间，早于该帧的布局与绘制。
static FRAME_START: Mutex<Option<Instant>> = Mutex::new(None);
static PAINTED: Mutex<Option<Instant>> = Mutex::new(None);

pub fn start(window: &mut Window, cx: &mut Context<Tenon>) {
    let Ok(scenario) = env::var("TENON_BENCH") else {
        return;
    };
    cx.spawn_in(window, async move |this, cx| {
        next_frame(cx).await?;
        println!("{{\"first_frame_ms\":{:.1}}}", since_process_start());
        let outcome = match scenario.as_str() {
            "open" => open(&this, cx).await,
            "scroll" => scroll(&this, cx).await,
            "scroll-stream" => {
                this.update_in(cx, |this, window, cx| {
                    this.assistant
                        .update(cx, |assistant, cx| assistant.ask("测量", window, cx));
                })?;
                scroll(&this, cx).await
            }
            "operate" => operate(&this, cx).await,
            "stream" => stream(&this, cx).await,
            "cycle" => cycle(&this, cx).await,
            _ => {
                if env::var_os("TENON_BENCH_DOCUMENT").is_some() {
                    show(&this, documents()?.remove(0), cx).await?;
                }
                // 等待脚本测量空闲状态后结束进程。
                return Ok(());
            }
        };
        if let Err(error) = &outcome {
            eprintln!("{error:#}");
        }
        cx.update(|_, cx| cx.quit())
    })
    .detach_and_log_err(cx);
}

/// 以分号分隔的文档路径。
fn documents() -> anyhow::Result<Vec<PathBuf>> {
    Ok(env::split_paths(&env::var("TENON_BENCH_DOCUMENT")?).collect())
}

async fn next_frame(cx: &mut AsyncWindowContext) -> anyhow::Result<()> {
    let (sender, receiver) = async_channel::bounded(1);
    cx.update(|window, _| {
        window.on_next_frame(move |_, _| {
            *FRAME_START.lock().unwrap() = Some(Instant::now());
            let _ = sender.try_send(());
        });
    })?;
    Ok(receiver.recv().await?)
}

/// 打开文档，返回首屏显示与全文显示的毫秒数。
async fn show(
    this: &WeakEntity<Tenon>,
    path: PathBuf,
    cx: &mut AsyncWindowContext,
) -> anyhow::Result<(f64, f64)> {
    let started = Instant::now();
    this.update_in(cx, |this, _, cx| this.navigate(path, None, cx))?;
    let mut first = None;
    let mut previous = (false, false);
    loop {
        // 回调早于本帧的绘制，因此上一次回调时已就绪的内容到这时才真正可见。
        next_frame(cx).await?;
        let elapsed = milliseconds(started.elapsed());
        let (visible, complete) = previous;
        if visible {
            first.get_or_insert(elapsed);
        }
        if let (true, Some(first)) = (complete, first) {
            return Ok((first, elapsed));
        }
        previous = this.update_in(cx, |this, _, cx| {
            this.reader().map_or((false, false), |reader| {
                let reader = reader.read(cx);
                (reader.has_content(cx), reader.is_ready(cx))
            })
        })?;
        anyhow::ensure!(started.elapsed() < Duration::from_secs(30), "文档没有显示");
    }
}

async fn open(this: &WeakEntity<Tenon>, cx: &mut AsyncWindowContext) -> anyhow::Result<()> {
    let documents = documents()?;
    let (mut first, mut complete) = (Vec::new(), Vec::new());
    for index in 0..OPENS {
        let times = show(this, documents[index % documents.len()].clone(), cx).await?;
        first.push(times.0);
        complete.push(times.1);
    }
    report("open_first_screen_ms", &mut first);
    report("open_complete_ms", &mut complete);
    Ok(())
}

async fn scroll(this: &WeakEntity<Tenon>, cx: &mut AsyncWindowContext) -> anyhow::Result<()> {
    show(this, documents()?.remove(0), cx).await?;
    measure_frames(this, cx, |_, this, _, cx| {
        this.with_reader(cx, |reader, cx| reader.scroll_by(SCROLL_STEP, cx));
    })
    .await
}

/// 每帧切换一次参数图解的样本，与按住方向键相同。文档须以参数图解开头。
async fn operate(this: &WeakEntity<Tenon>, cx: &mut AsyncWindowContext) -> anyhow::Result<()> {
    show(this, documents()?.remove(0), cx).await?;
    this.update_in(cx, |this, window, cx| {
        // 方向键作用于最近点击的组件。
        let position = point(px(this.settings.tree_width + 200.), px(170.));
        window.defer(cx, move |window, cx| {
            let down = MouseDownEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            let up = MouseUpEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
    })?;
    next_frame(cx).await?;
    next_frame(cx).await?;
    let focused = cx.update(|window, _| format!("{:?}", window.context_stack()))?;
    anyhow::ensure!(focused.contains("InteractiveBlock"), "没有点中组件");
    println!("{{\"before_private_mib\":{:.1}}}", private_mib());
    measure_frames(this, cx, |index, _, window, cx| {
        let key = if index % 4 < 2 { "right" } else { "left" };
        window.defer(cx, move |window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        });
    })
    .await?;
    println!("{{\"after_private_mib\":{:.1}}}", private_mib());
    Ok(())
}

async fn measure_frames(
    this: &WeakEntity<Tenon>,
    cx: &mut AsyncWindowContext,
    step: impl Fn(usize, &mut Tenon, &mut Window, &mut Context<Tenon>),
) -> anyhow::Result<()> {
    let mut intervals = Vec::new();
    let mut costs = Vec::new();
    next_frame(cx).await?;
    let mut last = Instant::now();
    for index in 0..SCROLL_FRAMES {
        this.update_in(cx, |this, window, cx| step(index, this, window, cx))?;
        // 布局与绘制在回调之后、下一次回调之前完成。
        next_frame(cx).await?;
        let now = Instant::now();
        intervals.push(milliseconds(now - last));
        let started = *FRAME_START.lock().unwrap();
        let painted = PAINTED.lock().unwrap().take();
        if let (Some(started), Some(painted)) = (started, painted) {
            costs.push(milliseconds(painted.saturating_duration_since(started)));
        }
        last = now;
    }
    report("frame_interval_ms", &mut intervals);
    report("frame_cpu_ms", &mut costs);
    Ok(())
}

async fn stream(this: &WeakEntity<Tenon>, cx: &mut AsyncWindowContext) -> anyhow::Result<()> {
    let assistant = this.update_in(cx, |this, window, cx| {
        this.assistant
            .update(cx, |assistant, cx| assistant.ask("测量", window, cx));
        this.assistant.clone()
    })?;
    let mut samples = Vec::new();
    let started = Instant::now();
    while samples.len() < STREAM_CHUNKS {
        let displayed =
            assistant.update_in(cx, |assistant, _, cx| assistant.displayed_reply_len(cx))?;
        next_frame(cx).await?;
        let now = Instant::now();
        for (length, sent) in &SENT.lock().unwrap()[samples.len()..] {
            if *length <= displayed {
                samples.push(milliseconds(now - *sent));
            }
        }
        anyhow::ensure!(started.elapsed() < Duration::from_secs(60), "回复没有显示");
    }
    report("stream_ms", &mut samples);
    Ok(())
}

async fn cycle(this: &WeakEntity<Tenon>, cx: &mut AsyncWindowContext) -> anyhow::Result<()> {
    let documents = documents()?;
    for index in 0..CYCLES {
        if index % CYCLE_SAMPLE == 0 {
            println!("{{\"cycle\":{index},\"private_mib\":{:.1}}}", private_mib());
        }
        this.update_in(cx, |this, _, cx| {
            let theme = ["paper", "light", "dark"][index % 3];
            this.themes
                .update(cx, |themes, cx| themes.select(theme.into(), cx));
            this.assistant
                .update(cx, |assistant, cx| assistant.new_conversation(cx));
        })?;
        show(this, documents[index % documents.len()].clone(), cx).await?;
    }
    println!(
        "{{\"cycle\":{CYCLES},\"private_mib\":{:.1}}}",
        private_mib()
    );
    Ok(())
}

/// 位于界面末尾，绘制到它时本帧的布局与绘制已经完成。
pub fn paint_probe() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, _, _| *PAINTED.lock().unwrap() = Some(Instant::now()),
    )
    .absolute()
    .size_0()
}

pub fn provider() -> Option<Arc<dyn AgentProvider>> {
    env::var_os("TENON_BENCH").map(|_| Arc::new(BenchProvider) as _)
}

/// 以固定间隔输出文字并记录时间；只测量界面，不代表真实 Agent。
struct BenchProvider;

impl AgentProvider for BenchProvider {
    fn id(&self) -> &'static str {
        "bench"
    }

    fn name(&self) -> &'static str {
        "Bench"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn detect(&self) -> Detection {
        Detection {
            availability: Availability::Ready,
            version: None,
            executable: None,
            connection: None,
        }
    }

    fn start_session(&self, _: SessionConfig) -> tenon_ai::provider::Result<Session> {
        let (input, inputs) = sync_channel(INPUT_CAPACITY);
        let (events, receiver) = async_channel::bounded(EVENT_CAPACITY);
        thread::spawn(move || emit(&inputs, &events));
        Ok(Session::new(input, receiver))
    }
}

fn emit(inputs: &Receiver<Input>, events: &async_channel::Sender<Event>) {
    let _ = events.send_blocking(Event::SessionReady);
    if !matches!(inputs.recv(), Ok(Input::Command(Command::Send(_)))) {
        return;
    }
    let mut length = 0;
    for index in 1..=STREAM_CHUNKS {
        // 每 10 个分块一段，接近真实回答的段落长度。
        let end = if index % 10 == 0 { "\n\n" } else { "" };
        let text = format!("{STREAM_CHUNK}{end}");
        // 段落间的空白只在后续正文到达后才计入显示。
        SENT.lock()
            .unwrap()
            .push((length + STREAM_CHUNK.len(), Instant::now()));
        length += text.len();
        if events.send_blocking(Event::TextDelta(text)).is_err() {
            return;
        }
        thread::sleep(STREAM_DELAY);
    }
    let _ = events.send_blocking(Event::TurnCompleted);
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

/// 使用最近秩百分位。
fn report(name: &str, samples: &mut [f64]) {
    samples.sort_by(f64::total_cmp);
    let percentile = |percent: usize| {
        let rank = (samples.len() * percent).div_ceil(100);
        samples.get(rank.saturating_sub(1)).copied().unwrap_or(0.)
    };
    println!(
        "{{\"{name}\":{{\"n\":{},\"p50\":{:.2},\"p95\":{:.2},\"max\":{:.2}}}}}",
        samples.len(),
        percentile(50),
        percentile(95),
        percentile(100),
    );
}

/// 从操作系统创建本进程到现在的毫秒数，包含加载可执行文件的开销。
#[cfg(windows)]
fn since_process_start() -> f64 {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            SystemInformation::GetSystemTimePreciseAsFileTime,
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };

    let mut created = FILETIME::default();
    let mut unused = [FILETIME::default(); 3];
    let mut now = FILETIME::default();
    let [exit, kernel, user] = &mut unused;
    // SAFETY: 所有指针都指向本栈帧内有效的 FILETIME；伪句柄无需关闭。
    unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut created, exit, kernel, user);
        GetSystemTimePreciseAsFileTime(&mut now);
    }
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    ticks(now).saturating_sub(ticks(created)) as f64 / 10_000.
}

#[cfg(windows)]
fn private_mib() -> f64 {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };

    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: 指针与 `cb` 描述同一个有效结构；伪句柄无需关闭。
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    counters.PagefileUsage as f64 / f64::from(1 << 20)
}

#[cfg(not(windows))]
fn since_process_start() -> f64 {
    f64::NAN
}

#[cfg(not(windows))]
fn private_mib() -> f64 {
    f64::NAN
}
